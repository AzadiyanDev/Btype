## ADDED Requirements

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
