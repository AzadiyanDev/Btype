# Implementation Tasks: `pro-writing-and-power-settings`

## Phase 1: Core Pro Persian & English Typography Engine (`voice-core` + `voice-ffi`)
- [x] 1.1 Extend `crates/voice-core/src/types.rs` with `WritingStyle`, `DecodeProfile`, and new backwards-compatible `PostProcConfig` flags (`writing_style`, `persian_compounds_enabled`, `persian_punctuation_enabled`, `auto_capitalize_enabled`, `english_contractions_enabled`, `tech_vocabulary_enabled`, `auto_end_punctuation`, `remove_filler_words`).
- [x] 1.2 Upgrade `crates/voice-core/src/postproc/mod.rs` with complete idempotent Persian orthography (compounds, `بی‌`/`به‌*` safe fusion, tatweel/invisible cleanup, context-aware `،؛؟`, `«»()[]` spacing), English writing rules (sentence/newline/`"I"` capitalization, unambiguous contractions, tech vocabulary casing, smart `?`/`؟`/`.` auto end-punctuation, filler/stutter cleanup preserving Persian reduplications), and 20+ bilingual voice commands with synchronized holdback prefixes.
- [x] 1.3 Update `crates/voice-core/src/stt/stabilizer.rs` and `crates/voice-ffi/src/lib.rs` to stay in sync with new holdback tokens, bullet/tab formatting, and `PostProcConfig::default()`.
- [x] 1.4 Add thorough unit tests in `crates/voice-core/src/lib.rs` verifying every Persian & English rule, idempotency, writing style presets, voice commands, reduplication preservation, and `< 150 µs` hot-path speed.

## Phase 2: Tauri Backend Settings, Live Preview, Autostart & Tray (`src-tauri`)
- [x] 2.1 Extend `apps/desktop/src-tauri/src/config.rs` with `writing_style`, `decode_profile`, and all new `SttSettings` / `SttSettingsPatch` fields with full backwards-compatible defaults, sanitization, and config tests.
- [x] 2.2 Wire `decode_profile.beam_width()` in `lib.rs::start_dictation`, add `preview_postproc`, `get_autostart_enabled`, `set_autostart_enabled` Tauri commands in `commands.rs` + `lib.rs`, and add the **Writing Style** submenu in `tray.rs`.

## Phase 3: Studio Power-User Settings, Live Sandbox & Bilingual i18n (`apps/desktop/src`)
- [x] 3.1 Update `src/shared/types.ts`, `src/shared/ipc.ts`, `src/shared/browserPreview.ts`, and `src/shared/i18n.ts` (complete English LTR + Persian RTL strings for every new feature and setting).
- [x] 3.2 Upgrade `AudioVoiceView.tsx` with Writing Style Profile selector, grouped Persian & English typography toggles, expanded 20+ voice-command reference table, live Rust-backed formatting sandbox, and Custom Replacements starter packs + JSON export/import.
- [x] 3.3 Upgrade `LiveStudioView.tsx` (quick writing-style cycler, word/char/WPM stats, one-click Re-format action) and `GeneralSettingsView.tsx` (Launch at Login autostart toggle, Decoding Speed/Accuracy profile, Config JSON Export/Import).

## Phase 4: Verification, v1.1.0 Release, GitHub Push & System Upgrade
- [x] 4.1 Run Principal Code Reviewer verification + `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `pnpm typecheck && pnpm build` (verifying `overlay.html < 40 KB` gz and `index.html < 180 KB` gz).
- [x] 4.2 Bump version to `1.1.0`, update `README.md` & `.github/workflows/release.yml`, archive OpenSpec change, commit & push `main` + tag `v1.1.0` to GitHub, verify GitHub Release, build & install `btype-1.1.0-1.x86_64.rpm` + `~/.local/bin/{btype,vtot}`, and store learnings in RuFlo memory.
