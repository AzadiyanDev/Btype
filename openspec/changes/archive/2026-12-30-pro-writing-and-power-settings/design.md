# Technical Design: `pro-writing-and-power-settings`

## 1. Unified `PostProcConfig` & `WritingStyle` Contract

All new fields in `voice_core::PostProcConfig` and `config.rs::SttSettings` carry `#[serde(default = "...")]` so existing `v2` `config.json` files load seamlessly without breaking user settings:

```rust
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum WritingStyle {
    #[default]
    Standard,
    Formal,
    Casual,
    Code,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecodeProfile {
    #[default]
    Fastest,         // beam = 1 (greedy, minimum latency)
    Balanced,        // beam = 2
    HighestAccuracy, // beam = 4
}
```

Extended `PostProcConfig` fields (all idempotent and streaming-safe):
- `writing_style: WritingStyle` (`Standard` default)
- `zwnj_enabled: bool` (`true`)
- `zwnj_ast_after_he: bool` (`true`)
- `persian_compounds_enabled: bool` (`true` — Academy compounds `به‌طور`, `به‌صورت`, `هیچ‌کس`, `بی‌دلیل`, `برنامه‌نویسی`, `نرم‌افزار`, `سخت‌افزار`, `پیش‌فرض`, `به‌روزرسانی`, etc.)
- `persian_punctuation_enabled: bool` (`true` — localizes `, ; ?` to `، ؛ ؟` in Persian context, disabled automatically in `WritingStyle::Code`)
- `digit_policy: DigitPolicy` (`PreserveModel`; overridden to `AsciiDigits` in `WritingStyle::Code`)
- `auto_capitalize_enabled: bool` (`true` — capitalizes English sentence starts, post-newline starts, and standalone `"I"`, while preserving camelCase/URLs/flags)
- `english_contractions_enabled: bool` (`true` — repairs unambiguous un-apostrophized contractions like `dont`→`don't`, `cant`→`can't`, `im`→`I'm`)
- `tech_vocabulary_enabled: bool` (`true` — canonical casing for `GitHub`, `TypeScript`, `JavaScript`, `WebGL2`, `SQLite`, `PostgreSQL`, `API`, `JSON`, `Rust`, `Linux`, etc.)
- `auto_end_punctuation: bool` (`false` in Standard/Casual/Code; active in Formal or when toggled — appends `.`, `؟`, or `?` at finalized utterance end using Persian/English interrogative heuristics; NEVER runs during `streaming == true`!)
- `remove_filler_words: bool` (`false` in Standard/Casual/Code; active in Formal or when toggled — strips `um`/`uh`/`umm`/`اممم`/`آممم` and collapses accidental duplicate stutters while preserving legitimate Persian reduplications `کم کم`, `رفته رفته`, `تک تک`, `آرام آرام`, etc.)
- `voice_commands_enabled: bool` (`true`)
- `custom_replacements: Vec<CustomReplacement>`

### Style Profile Effective Policy
To prevent confusing UX where changing a profile silently surprises users, selecting a `WritingStyle` in the UI applies its recommended preset flags immediately via `updateConfig` AND stores `writingStyle`, while individual toggles remain directly controllable (and `Code` style additionally ensures ASCII punctuation & digits).

## 2. Single-Pass `O(n)` Post-Processor Pipeline (`crates/voice-core/src/postproc/mod.rs`)

Order of operations inside `process_internal(raw, streaming)`:
1. **`canonicalize_chars`:** `ي/ى → ی`, `ك → ک`, strip tatweel `ـ` (`U+0640`), strip stray `\u{200B}`/`\u{FEFF}`, normalize `\u{00A0}` → `' '`, normalize digits per effective `DigitPolicy`, collapse repeated ZWNJ, drop orphan ZWNJ.
2. **Tokenize & bilingual boundary split** (preserving URLs, emails, paths, identifiers, and numeric times like `10:30` / decimals `3.14` / `1,000`).
3. **Filler & stutter cleanup** (when `effective_remove_fillers`, skipping the final streaming token so incomplete words aren't prematurely dropped).
4. **Expanded reversible voice commands** (20+ Persian & English 1-word and 2-word commands + `"کلمه "` / `"literal "` escape; suppresses final token during streaming; full `HOLDBACK_PREFIXES` synchronization with `LivePrefixLock`).
5. **Persian ZWNJ & Academy compound rules** (`می‌`/`نمی‌`, `بی‌` productive prefix, curated `به‌*` / `هیچ‌*` / `این‌*` / `همین‌*` / tech compounds like `برنامه‌نویسی`, `نرم‌افزار`, `سخت‌افزار`, `وب‌سایت`, `پیش‌فرض`, `هم‌زمان`, plural/degree suffixes, silent-ه enclitics & `است` guard).
6. **English contractions & technical vocabulary casing** (unambiguous contractions + canonical tech terms; preserves mixed Persian/English tokens cleanly).
7. **Context-aware Persian punctuation localization** (when `effective_persian_punct` and adjacent/dominant script is Persian, map `,` → `،`, `;` → `؛`, `?` → `؟` while leaving English clauses untouched).
8. **Sentence-start & `"I"` capitalization** (when `effective_auto_cap`, tracks `sentence_start` across utterance start, `.`/`!`/`?`/`؟`/`…`, and `\n`/`\n\n`; skips camelCase/URLs/flags).
9. **Bracket, guillemet & punctuation spacing assembly** (clean spacing around `«»`, `()`, `[]`, `""`, `\n`, `\n• `, `\t`, closing punctuation).
10. **Auto end-of-sentence punctuation** (ONLY when `!streaming && effective_auto_end_punct`, appending `؟` for Persian questions, `?` for English questions, or `.` otherwise if the sentence has >= 2 words and doesn't already end in punctuation/newline).
11. **Pre-compiled custom replacements** (`CompiledReplacement`, exact word-boundary case-insensitive matching).

All stages remain strictly idempotent (`process_utterance(process_utterance(x)) == process_utterance(x)`) and zero-regex!

## 3. New Backend Capabilities (`apps/desktop/src-tauri/src/`)

- **`preview_postproc(text: String, override_config: Option<PostProcConfig>) -> PostProcPreviewDto`:** Runs the real Rust `PersianPostProcessor` synchronously/fast on user sample or edited Studio text and returns `{ raw, formatted, appliedCommands }`.
- **`get_autostart_enabled() -> bool` / `set_autostart_enabled(enabled: bool) -> Result<bool, AppError>`:**
  - Linux: manages `$XDG_CONFIG_HOME/autostart/btype.desktop` (detecting installed `/usr/bin/btype` or current executable path + `--background`).
  - Windows: manages `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Btype` via `reg` / Win32 API cleanly without admin privileges.
- **`DecodeProfile` wiring:** `SessionConfig::beam_width` receives `cfg.stt.decode_profile.beam_width()` (`Fastest -> 1`, `Balanced -> 2`, `HighestAccuracy -> 4`).
- **System Tray Writing Style Submenu:** Adds `Standard`, `Formal`, `Casual`, `Code` check menu items synced via `TraySnapshot`.

## 4. Release `v1.1.0` & Local Upgrade Plan

- Bump version from `1.0.0` → `1.1.0` in `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/package.json`, `apps/desktop/src-tauri/tauri.conf.json`.
- Update `.github/workflows/release.yml` release notes and `README.md` with v1.1.0 real-time performance + pro writing features.
- Commit all changes cleanly, push `main`, create and push annotated tag `v1.1.0` (triggering GitHub Actions release build for Linux & Windows), and create/update the GitHub Release notes cleanly.
- Build local Fedora `btype-1.1.0-1.x86_64.rpm` (`CARGO_TARGET_DIR=/home/azadiyan/.cache/btype-opt-target`) and install it onto the user's system alongside `~/.local/bin/{btype,vtot}`.
