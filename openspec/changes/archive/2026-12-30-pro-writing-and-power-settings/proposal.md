# Change Proposal: `pro-writing-and-power-settings` — Professional Persian & English Typography Engine & Power-User Suite (`v1.1.0`)

## Why

With real-time streaming performance and zero-stall live typing now achieved, users need publication-grade Persian and English writing output alongside rich, practical controls for daily workflows. Currently `PersianPostProcessor` covers basic ZWNJ prefixes/suffixes and 7 voice commands, while English lacks sentence capitalization, contraction repair, technical vocabulary casing, filler/stutter cleanup, and smart end-of-sentence punctuation. Power users also need writing style profiles (`Standard`, `Formal`, `Casual`, `Code`), a live formatting tester, OS login autostart management, decoding speed/accuracy profiles, custom replacement starter packs with JSON import/export, and raw/formatted workbench controls.

## What Changes

- **Complete Persian & English Typography Engine (`streaming-stt`):**
  - Add **Writing Style Profiles** (`standard`, `formal`, `casual`, `code`) that coordinate formatting defaults while letting users fine-tune individual switches.
  - Complete Persian orthography: tatweel/invisible-char cleanup, smart Persian compounds (`به‌طور`, `به‌صورت`, `هیچ‌کس`, `بی‌دلیل`, `برنامه‌نویسی`, `نرم‌افزار`, `پیش‌فرض`, etc.), context-aware Persian punctuation localization (`,;?` → `،؛؟`), proper bracket/guillemet (`«»()[]`) spacing, and extended ZWNJ/enclitic rules.
  - Complete English writing rules: sentence-start & post-newline capitalization (preserving URLs/camelCase/CLI flags), standalone `"I"` & unambiguous contraction repair (`dont` → `don't`), technical vocabulary canonical casing (`GitHub`, `TypeScript`, `WebGL2`, `API`, etc.), optional smart end-of-sentence punctuation with Persian/English question detection (`؟`/`?`), and optional filler/stutter cleanup preserving legitimate Persian reduplications (`کم کم`, `رفته رفته`, `تک تک`).
  - Expand bilingual voice commands to 20+ commands (semicolon, ellipsis, em-dash, slash, hashtag, at-sign, parentheses, guillemets, quotes, brackets, bullet points, tab) with streaming holdback guards.
- **Power-User Settings, Live Sandbox & Desktop Integration (`desktop-ui`, `architecture`):**
  - Add `preview_postproc`, `get_autostart_enabled`, `set_autostart_enabled` Tauri commands and `stt.decodeProfile` (`fastest` | `balanced` | `highest_accuracy`) + full `PostProcConfig` toggles persisted in `config.json` (backwards-compatible schema defaults).
  - Add Studio **Audio & Text** writing profile switcher, grouped Persian & English rule switches, expanded voice-command reference table, live Rust-backed formatting sandbox, custom dictionary starter packs + JSON import/export.
  - Add **Live Studio** quick writing-style cycler, live WPM/char/word metrics, and one-click re-format action; add **General** Launch-at-Login toggle, decoding profile selector, and JSON config backup/restore; add **System Tray** Writing Style submenu.
  - Prepare **`v1.1.0`** release across `Cargo.toml`, `package.json`, `tauri.conf.json`, `README.md`, and `.github/workflows/release.yml`, publish GitHub release, and upgrade the locally installed Fedora RPM + binaries.

## Impact

- **Crates & Modules:** `crates/voice-core`, `crates/voice-ffi`, `apps/desktop/src-tauri`, `apps/desktop/src/{shared,studio}`, packaging & GitHub release workflow.
- **Budgets:** Post-processor remains single-pass `O(n)` (`< 150 µs`/utterance, zero regexes), `overlay.html` remains strictly `< 40 KB` gz, `index.html` strictly `< 180 KB` gz, zero clippy warnings, 100% deterministic Rust & TypeScript tests passing.
