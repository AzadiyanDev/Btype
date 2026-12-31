# Implementation Tasks: `fix-shortcuts-and-windows-trust`

## Phase 1: Backend Shortcut Engine & Config Schema
- [x] 1.1 Extend `ShortcutsSettings` & `ShortcutsSettingsPatch` in `apps/desktop/src-tauri/src/config.rs` with `setup_completed: bool` (default `false`) and `verified_at_ms: Option<i64>` (default `None`), preserving backwards compatibility with v1/v2 `config.json`.
- [x] 1.2 Implement `ParsedShortcut` parser, `ShortcutStatusDto`, `ShortcutTestEventDto`, pause/test runtime state, generalized Linux `evdev` monitor (Toggle + Push-to-Talk, combos + standalone keys), X11 hybrid handling, and Windows `RegisterHotKey` + `GetAsyncKeyState` engine in `apps/desktop/src-tauri/src/hotkeys.rs`.
- [x] 1.3 Wire `get_shortcut_status`, `retry_shortcut_registration`, `set_shortcut_capture_paused`, `start_shortcut_test`, `stop_shortcut_test` commands and `btype://shortcut-status` / `btype://shortcut-test-event` events in `apps/desktop/src-tauri/src/commands.rs` and `apps/desktop/src-tauri/src/lib.rs`, stopping silent error swallowing on `update_config`.
- [x] 1.4 Add comprehensive Rust unit tests covering shortcut parsing, normalization, Linux evdev / Windows VK mapping, toggle/PTT/standalone-tap state machines, post-reset release guard, and config migration.

## Phase 2: First-Launch Shortcut Setup & Live Verification UI
- [x] 2.1 Mirror `ShortcutStatus`, `ShortcutTestEvent`, `setupCompleted`, `verifiedAtMs`, IPC helpers, and BrowserPreview parity in `apps/desktop/src/shared/types.ts`, `ipc.ts`, `shortcutKeys.ts`, and `browserPreview.ts`.
- [x] 2.2 Add complete English (LTR) and Persian (RTL) strings for the Shortcut Setup & Verification Dialog, shortcut status diagnostics, and remediation guidance in `apps/desktop/src/shared/i18n.ts`.
- [x] 2.3 Build `apps/desktop/src/studio/ShortcutSetupModal.tsx` with mode selection, pause-safe shortcut recorder, quick presets, real-backend live test verification, and actionable error/permission feedback.
- [x] 2.4 Wire first-launch auto-open in `apps/desktop/src/studio/StudioApp.tsx` (when `!config.shortcuts.setupCompleted`) and upgrade `apps/desktop/src/studio/views/ShortcutsTypingView.tsx` with live status banner, pause-during-recording, standalone key support, and "Setup & Test Shortcut" launcher.

## Phase 3: Windows Publisher Metadata & Authenticode Signing Pipeline
- [x] 3.1 Update `apps/desktop/src-tauri/tauri.conf.json` with `bundle.publisher` and `bundle.windows` SHA-256 + RFC 3161 timestamping configuration.
- [x] 3.2 Add `scripts/sign-windows.ps1` supporting Azure Trusted Signing and PKCS#12 PFX signing with `signtool verify /pa /v` verification.
- [x] 3.3 Update `.github/workflows/release.yml` to integrate Windows Authenticode signing when secrets are configured and generate & publish `SHA256SUMS` checksums, and add `docs/windows-code-signing.md`.

## Phase 4: Verification, Review & OpenSpec Validation
- [x] 4.1 Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm --dir apps/desktop typecheck`, and `pnpm --dir apps/desktop build` (confirming `< 40 KB` overlay and `< 180 KB` studio gz bundle budgets).
- [x] 4.2 Run independent Reviewer/Tester subagent audit to verify edge cases, Windows cross-platform cfg correctness, RTL/LTR layout, and zero regressions.
- [x] 4.3 Validate with `openspec validate fix-shortcuts-and-windows-trust` and mark all tasks complete.
