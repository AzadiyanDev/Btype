# Specification: Streaming STT Engine, Stabilizer & Persian/English Post-Processor

## Purpose

This specification defines Thread 3 of `crates/voice-core`: the pluggable `SttEngine` / `SttSession` abstraction, the primary `TinyAsrEngine` adapter for the verified 35.8 MB `fa.tzf.gz` (`TZF7` INT4 Zapformer) model, the deterministic `MockSttEngine` for Phase 1 testing, the dual-mode streaming stabilizer (`LivePrefixLock` + `SlidingWindowStabilizer`), and the microsecond-level Persian/English post-processor.

---

## Requirements

### Requirement: Pluggable `SttEngine` & `SttSession` Trait Contract
`crates/voice-core` SHALL decouple speech inference from the audio and UI layers via a zero-`unsafe`, lifetime-safe trait pair supporting both native streaming engines and chunked engines.

```rust
pub trait SttEngine: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> EngineCapabilities;
    fn create_session<'a>(
        &'a self,
        config: &SessionConfig,
    ) -> Result<Box<dyn SttSession + 'a>, SttError>;
}

pub trait SttSession: Send {
    fn push_audio(&mut self, samples_16khz: &[f32]) -> Result<Vec<RawSttEvent>, SttError>;
    fn finish(&mut self) -> Result<Vec<RawSttEvent>, SttError>;
}
```

`RawSttEvent` SHALL represent:
- `Partial { open: Vec<SttWord>, tail: Vec<SttWord> }` — live tentative text (`open` = full-context re-decoded prefix; `tail` = newest streaming hypothesis).
- `Commit(Vec<SttWord>)` — immutable finalized words for a completed segment/utterance.
- `Replace(Vec<SttWord>)` — full-context session-end formatting revision (updates Studio & History only; NEVER edits an external OS cursor).
- `LanguageDetected(String)` — dynamic language switch notification (`"fa"`, `"en"`, etc.).
- `EndOfUtterance { at_ms: u32, probability: f32 }` — EOU signal driving the `Processing` state and commit flush.

#### Scenario: Zero-`unsafe` Borrowed Session Scope
- **GIVEN** Thread 3 owns `Arc<dyn SttEngine>` (such as `TinyAsrEngine` wrapping `tinyasr::Models`)
- **WHEN** a recording session begins
- **THEN** Thread 3 SHALL construct `let mut session = engine.create_session(&cfg)?;` in a scoped loop, feeding 16 kHz chunks until stop/cancel and invoking `session.finish()` before dropping `session` — requiring zero `unsafe` self-referential structs.

---

### Requirement: Verified `TinyAsrEngine` Adapter (`fa.tzf.gz` — `TZF7` Zapformer)
`voice-core` SHALL provide a `TinyAsrEngine` implementation behind the `tinyasr-engine` Cargo feature for Telegram `TinyASR` `.tzf` / `.tzf.gz` INT4 quantized model packs.

#### Verified Model Profile (`fa.tzf.gz`)
- **Format:** Gzip-compressed `TZF7` binary (35,815,690 bytes compressed; 570 INT4 tensors; ~46 MB loaded RAM).
- **Architecture:** `zapformer` (`n_stacks = 4`, encoder dims `256/384/512/384`, layers `3/4/12/4`, downsampling `1/2/4/2`, `chunk = 16`, `context = 6`, `left_context = 128`, `output_downsampling_factor = 2`, `dec_conv2_k = 4`).
- **Vocabulary (`lang.0 = "fa"`):** Full Persian script, Persian digits (`۰-۹`), Persian punctuation (`،؛؟`), native ZWNJ (`\u200C`), and ASCII Latin (`a-zA-Z0-9`) for inline bilingual terms.
- **Companion VAD:** Requires `silero_vad.onnx` passed via `tinyasr::Files { asr, vad }`.

#### Adapter Rules
1. **Transparent `.tzf.gz` Decompression & Cache:** Detect gzip magic `[0x1F, 0x8B]`, decompress via `flate2::read::GzDecoder`, verify inner magic `b"TZF7"`, and cache uncompressed `.tzf` + SHA-256 manifest in `$APP_CACHE/models/` so subsequent launches load in `< 150 ms`.
2. **Thread Cap:** Configure `models.set_threads((physical_cores / 2).clamp(1, 4))` so inference never starves audio capture or 60 fps UI rendering.
3. **Multi-Pack Support:** Support hot-swapping between `fa.tzf.gz`, optional `en.tzf.gz` / multilingual packs (e.g., `en-ru-uk.tzf.gz`), and language hints (`&["fa"]`, `&["en"]`, or multi-pack auto).
4. **1:1 Event Mapping:** Map `tinyasr::Event::{Partial, Commit, Replace, Language, Eou}` directly to `RawSttEvent`.

#### Scenario: Corrupted or Missing Companion VAD File
- **GIVEN** the user selects `fa.tzf.gz` without a valid `silero_vad.onnx` present in the model directory
- **WHEN** `TinyAsrEngine::load` is invoked
- **THEN** it SHALL fail gracefully with a structured `SttError::MissingVadModel` error (never panic) and surface an actionable recovery prompt in the Model & Audio UI.

---

### Requirement: Deterministic `MockSttEngine` (Phase 1 Validation)
`voice-core` SHALL ship a built-in `MockSttEngine` requiring zero model files, emitting deterministic Persian (`fa`), English (`en`), and mixed bilingual `Partial { open, tail }`, `Commit`, `Replace`, and `EndOfUtterance` events synchronized to ingested 16 kHz sample counts.

#### Scenario: Headless CI Pipeline Verification
- **GIVEN** `MockSttEngine` loaded in a unit/integration test without microphone hardware or `.tzf` weights
- **WHEN** 3 seconds of synthetic 16 kHz PCM audio are pushed through Thread 2 and Thread 3
- **THEN** the pipeline SHALL emit predictable `Draft` (`open` + `tail`) updates within `< 300 ms` simulated time followed by `Committed` text passing through the Persian post-processor.

---

### Requirement: Dual-Mode Streaming Stabilizer & Append-Only OS Cursor Invariant
The stabilizer SHALL transform raw STT events into `TranscriptDeltaDto` updates while guaranteeing that **external OS cursor injection is strictly append-only** (never issuing destructive synthetic Backspaces to external apps by default).

#### Stabilization Modes (`injection.commitGranularity`: `"auto" | "live_prefix_lock" | "utterance_commit"`)
When set to `"auto"` (default), `auto_type` resolves to `live_prefix_lock` and `clipboard_safe` resolves to `utterance_commit`.

1. **`LivePrefixLock` (`"live_prefix_lock"` — Native Streaming Accelerator, Default for `Auto-Type`):**
   - Tracks `injected_words: Vec<String>`, `prev_open: Vec<String>`, and `stability_counts: Vec<u8>` per utterance.
   - Never injects `Partial.tail` (displayed strictly as translucent draft).
   - Locks words from post-processed `Partial.open` up to `limit = open.len().saturating_sub(1)` (`lag_words = 1`) once byte-identical across `min_agreement = 2` consecutive `Partial` events.
   - **Persian & Command Holdback Guard:** If the candidate word at `limit - 1` is `"می"`, `"نمی"`, or the leading token of a multi-word voice command (`"خط"`, `"سر"`, `"پاراگراف"`, `"علامت"`, `"دو"`, `"new"`, `"full"`, `"question"`, `"exclamation"`), decrement `limit` by 1 so the prefix waits for its following word (`"می‌روم"`, `"\n"`) before injection.
   - On `Commit(words)`: compute LCP against `injected_words` and inject ONLY the remaining tail delta; if a rare earlier revision diverges from already-injected text, DO NOT send Backspaces — inject only new trailing words, update Studio/History with the exact clean `Commit`, and emit `divergence_info`.
   - On `Replace(words)`: update Studio/History transcript only (`is_replace = true`), NEVER inject into the OS cursor.
2. **`UtteranceCommit` (Default for `Clipboard-Safe`):**
   - Streams `Partial { open, tail }` immediately to Overlay/Studio at full speed and emits `committed_delta` strictly on `Commit` / `finish()`, minimizing clipboard swaps and guaranteeing zero divergence.
3. **`SlidingWindowStabilizer` (Generic Wrapper for Non-Streaming Engines):**
   - For future backends with `capabilities.native_streaming == false` (e.g., ONNX/GGML Whisper), runs overlapping sliding windows with **Local Agreement-2** to synthesize identical `Partial { open, tail }` and `Commit` events.

#### Scenario: Persian Prefix Holdback Guard Prevents Broken Half-Space Injection
- **GIVEN** `LivePrefixLock` is active and two consecutive `Partial.open` frames end with `["من", "می", "خو..."]` where `limit - 1` points to `"می"`
- **WHEN** the stabilizer evaluates lockable words
- **THEN** it SHALL inject `"من"` and HOLD BACK `"می"` until the following verb stabilizes, then inject `"می‌خواهم"` atomically with its ZWNJ intact.

---

### Requirement: Microsecond-Level Persian & English Post-Processor
The post-processor SHALL run in `O(n)` single-pass time (`< 100 µs` per utterance, zero backtracking regexes) over UTF-8 token slices, preserving idempotency on text that already contains native `fa.tzf.gz` ZWNJs.

#### Normalization Rules
1. **Character Canonicalization:**
   - Unconditional Arabic → Persian: `ي` (`U+064A`) & `ى` (`U+0649`) → `ی` (`U+06CC`); `ك` (`U+0643`) → `ک` (`U+06A9`); Arabic-Indic digits `٠-٩` → Persian `۰-۹`.
   - Digit policy (`preserve_model` [default] | `persian_digits` | `ascii_digits`).
   - Collapse repeated `\u200C{2,}` → `\u200C`; trim orphan `\u200C` adjacent to whitespace/punctuation.
2. **Idempotent Persian ZWNJ (`\u200C`) Rules (Toggleable via `zwnj_enabled`, default `true`):**
   - Existing `\u200C` inside any token SHALL be preserved untouched.
   - **Verbal prefixes:** `("می" | "نمی") + SPACE + W` → `{prefix}\u200C{W}` when `W` starts with a Persian letter and is not a stopword (`و`, `یا`, `که`, `در`, `به`, `از`, `با`, `را`, `تا`, `هم`).
   - **Plural & comparative suffixes:** `W + SPACE + S` (`ها`, `های`, `هایی`, `هایم`, `هایت`, `هایش`, `هایمان`, `هایتان`, `هایشان`, `تر`, `ترین`) → `{W}\u200C{S}` when `W` ends in a Persian letter and is not a standalone conjunction/preposition.
   - **Enclitics after silent-he (`ه`):** `W + SPACE + ("ام" | "ای" | "ایم" | "اید" | "اند" | "اش" | "ات" | "اشان")` → `{W}\u200C{S}` ONLY when `W` ends in `ه` (`رفته ام` → `رفته‌ام`).
   - **`است` safety guard:** `W + SPACE + "است"` → `{W}\u200Cاست` ONLY when `W` ends in `ه` AND `zwnj_ast_after_he == true` (`این کتاب است` MUST remain `این کتاب است`).
3. **Punctuation & Bilingual Spacing:**
   - Remove spaces before terminal punctuation (`،` `؛` `؟` `.` `,` `;` `?` `!` `:`); ensure single space after (unless before closing bracket/quote or end of utterance).
   - Ensure clean spacing at Persian ↔ ASCII alphanumeric boundaries (`نسخه2` → `نسخه 2`) while preserving URLs/emails/identifiers.
4. **Reversible Voice Commands (Toggleable via `voice_commands_enabled`, default `true`):**
   - Persian: `نقطه` → `.`, `ویرگول` → `،`, `علامت سوال`/`علامت سؤال` → `؟`, `علامت تعجب` → `!`, `دو نقطه` → `:`, `خط جدید`/`سر خط` → `\n`, `پاراگراف جدید` → `\n\n`.
   - English: `period`/`full stop` → `.`, `comma` → `,`, `question mark` → `?`, `exclamation mark` → `!`, `new line` → `\n`, `new paragraph` → `\n\n`.
   - **Literal escape:** Prefixing `"کلمه "` (Persian) or `"literal "` (English) emits the spoken word literally without executing the command.

#### Scenario: Idempotent ZWNJ & Safe `است` Handling
- **GIVEN** raw input `"این کتاب است و من می روم و رفته ام و برنامه‌نویسی ها"`
- **WHEN** passed through `PersianPostProcessor::process_utterance`
- **THEN** the output SHALL be `"این کتاب است و من می‌روم و رفته‌ام و برنامه‌نویسی‌ها"`
- **AND** running the post-processor a second time on its own output SHALL yield byte-identical text.

### Requirement: Frontier-Anchored Zero-Stall Live Prefix Streaming
`StreamingStabilizer` SHALL align `injected_words` against normalized `Partial.open` tokens using frontier-anchor matching and trailing-attachment detection so retroactive punctuation, spelling edits, or ZWNJ suffix fusions never stall incremental word injection, and SHALL promote unrevised open words via dwell time (`poll_dwell_commit`) and `LAG_WORDS = 0` when `Partial.tail` is non-empty.

#### Scenario: Retroactive Earlier Word Revision Does Not Stall Live Streaming
- **GIVEN** `LivePrefixLock` has already injected `["سلام", "به", "همه"]` during an active utterance
- **WHEN** a subsequent full-context `Partial.open` revises word 0 to `"سلام،"` and extends the utterance with `["دوستان", "عزیز", "من"]`
- **THEN** the stabilizer SHALL re-anchor the frontier at `"همه"`, flag `divergence_detected = true` for Studio/History, and continue injecting `" دوستان عزیز"` incrementally without waiting for utterance end.

#### Scenario: Trailing Punctuation or Persian Suffix Attachment Emits Exact Suffix Delta
- **GIVEN** `LivePrefixLock` has already injected `"کتاب"` at the frontier
- **WHEN** subsequent `Partial.open` frames fuse the suffix into `"کتاب‌های"` (or `"دنیا"` into `"دنیا."`)
- **THEN** the stabilizer SHALL emit only the newly attached suffix (`"\u200Cهای"` or `"."`) without retyping `"کتاب"` or stalling subsequent words.

#### Scenario: Dwell Promotion Breaks Engine Display Deduplication
- **GIVEN** a streaming engine suppresses duplicate `Partial` events when `(open, tail)` is unchanged during a pause
- **WHEN** a candidate word in `Partial.open` remains unrevised for `>= 240 ms` (or `>= 350 ms` silence with empty `tail`)
- **THEN** `poll_dwell_commit()` SHALL promote and inject the stable word incrementally without waiting for key release.

### Requirement: Bounded Low-Latency Live `TinyASR` Execution
`TinyAsrEngine` SHALL default live streaming sessions to fast greedy decoding (`beam = 1`) unless explicitly overridden, report `emits_eou` truthfully from model headers, pre-warm the worker pool on load, and support proactive silence-pause segment rollover (`>= 8 s` speech + pause) for models without an EOU head so full-context re-decode time remains bounded.

#### Scenario: Long Continuous Dictation on No-EOU Model Stays Bounded
- **GIVEN** `fa.tzf.gz` (`has_eou == false`) is actively streaming a long dictation with natural pauses
- **WHEN** accumulated open audio reaches `>= 8 s` followed by a natural pause (`>= 360 ms` quiet)
- **THEN** Thread 3 SHALL commit the current segment and seamlessly open a fresh `SttSession` while preserving session transcript continuity.

### Requirement: Zero-Allocation Hot-Path Post-Processing & Consonant-He Coverage
`PersianPostProcessor` SHALL pre-compile custom replacement rules on construction/update, avoid per-character heap allocations during boundary scanning, preserve `\n` as distinct token boundaries during streaming, and exclude productive consonant-`ه` endings (`*گاه`, `*شاه`, `*خواه`, `*نگاه`, `گروه`, etc.) from `است` ZWNJ fusion.

#### Scenario: Productive Consonant-He Compounds Avoid Spurious ZWNJ Before `است`
- **GIVEN** Persian input `"این دانشگاه است و آن فروشگاه است"`
- **WHEN** processed by `PersianPostProcessor::process_utterance`
- **THEN** the output SHALL preserve `"این دانشگاه است و آن فروشگاه است"` without inserting ZWNJ before `"است"` while still normalizing `"رفته‌است"`.

### Requirement: Complete Persian & English Editorial Typography & Writing Profiles
`PersianPostProcessor` SHALL support `WritingStyle` presets (`standard`, `formal`, `casual`, `code`) and idempotent `O(n)` toggles for Persian compounds, context-aware `،؛؟` punctuation, English capitalization, contractions, technical vocabulary casing, smart end-punctuation, filler/stutter cleanup, and 20+ bilingual voice commands.

#### Scenario: Mixed Persian and English Sentence Applies Full Bilingual Rules Idempotently
- **GIVEN** `PostProcConfig` with default `Standard` typography rules enabled
- **WHEN** `PersianPostProcessor::process_utterance` processes `"به طور کلی من می خواهم روی github با typescript یک نرم افزار بی نظیر بنویسم , dont you think ?"`
- **THEN** the output SHALL produce `"به‌طور کلی من می‌خواهم روی GitHub با TypeScript یک نرم‌افزار بی‌نظیر بنویسم، don't you think?"` (preserving Persian `،` in Persian context and English `don't` + `?` in English context)
- **AND** re-running `process_utterance` on its own output SHALL yield byte-identical text.

#### Scenario: Filler Cleanup Collapses Stutters While Preserving Persian Reduplications
- **GIVEN** `remove_filler_words = true`
- **WHEN** `process_utterance` processes `"اممم من من کم کم و رفته رفته کد را تمام کردم"`
- **THEN** it SHALL remove `"اممم"` and collapse `"من من"` to `"من"` while preserving `"کم کم"` and `"رفته رفته"`.

#### Scenario: Expanded Bilingual Voice Commands Format Lists and Quotes
- **GIVEN** `voice_commands_enabled = true`
- **WHEN** `process_utterance` processes `"گیومه باز سلام گیومه بسته خط جدید مورد جدید تست اول"`
- **THEN** it SHALL emit `"«سلام»\n• تست اول"` with clean guillemet and bullet spacing.

### Requirement: User-Selectable Decoding Accuracy & Speed Profile
`TinyAsrEngine` sessions SHALL honor user-selected `DecodeProfile` (`fastest` = beam 1, `balanced` = beam 2, `highest_accuracy` = beam 4) passed through `SessionConfig::beam_width`.

#### Scenario: Switching Decoding Profile Configures Session Beam Width
- **GIVEN** the user selects `balanced` (`beam = 2`) or `highest_accuracy` (`beam = 4`) in General settings
- **WHEN** a new dictation session starts
- **THEN** `SessionConfig::beam_width` SHALL pass the corresponding beam width to `TinyAsrEngine::create_session`.
