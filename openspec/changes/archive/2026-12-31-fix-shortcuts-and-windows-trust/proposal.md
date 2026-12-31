# Proposal: Reliable Cross-Platform Global Shortcuts, First-Launch Verification Wizard & Windows Authenticode Trust

## Why

Users on both Linux (Wayland & X11) and Windows currently cannot reliably configure or activate global dictation shortcuts: backend shortcut registration errors are silently discarded, Linux Wayland ignores every shortcut other than hardcoded `AltRight`, Windows cannot bind standalone modifier keys or reliably detect Push-to-Talk key release, and first-launch users have no guided flow to set and test their shortcut in real time. Additionally, Windows installers trigger Microsoft SmartScreen ("Windows protected your PC" / "Run anyway") because publisher metadata and Authenticode code signing are not yet wired into the Tauri bundle and release pipeline.

## What Changes

- **Reliable Cross-Platform Global Shortcut Engine (Linux & Windows):**
  - Replace the hardcoded `AltRight`-only Linux `evdev` monitor with a generalized, privacy-preserving `EVIOCGKEY` bitmap engine supporting any configured Toggle or Push-to-Talk shortcut (standalone trigger keys such as `AltRight`, `ControlRight`, `F8`, `CapsLock` AND modifier+key combos such as `Alt+Space`, `Ctrl+Shift+Space`, `Super+Space`) across Wayland (GNOME, KDE, Hyprland, Sway) and X11.
  - Add a Windows unified shortcut engine combining `tauri-plugin-global-shortcut` (`RegisterHotKey`, zero AV/keylogger hook heuristics) for Toggle combos with targeted `GetAsyncKeyState` polling (`(state & 0x8000) != 0`) for Push-to-Talk hold/release and standalone trigger keys (`AltRight`, `ControlRight`, `ShiftRight`, `F1`–`F12`, etc.).
  - Stop swallowing shortcut registration errors: track and broadcast structured `ShortcutStatusDto` (active backend, registered state, error reason, actionable remediation hint) on startup and every config update.
  - Add pause-during-recording (`set_shortcut_capture_paused`) so recording a new shortcut never triggers active dictation.
- **First-Launch ("Login") Shortcut Setup & Live Verification Dialog:**
  - Persist `shortcuts.setupCompleted` and `shortcuts.verifiedAtMs` in `config.json` (backwards-compatible defaults so existing and fresh installs verify once).
  - Automatically present a matte-graphite bilingual (English LTR & Persian RTL) **Shortcut Setup & Live Test** modal when Studio opens with `setupCompleted == false`, allowing the user to pick Trigger Mode (`Push-to-Talk` / `Toggle`), record or select a preset shortcut, and **verify it live through the real OS global hotkey backend** (`start_shortcut_test` / `stop_shortcut_test` + `btype://shortcut-test-event`) without activating the microphone.
  - Add a live Shortcut Status banner, inline Test Shortcut control, and "Run Setup & Test" action in **Shortcuts & Typing** settings.
- **Windows Installer Trust, Publisher Metadata & Authenticode Signing Pipeline:**
  - Populate `bundle.publisher` and `bundle.windows` SHA-256 + RFC 3161 timestamping configuration in `tauri.conf.json` while retaining per-user NSIS installation (`currentUser`, zero UAC elevation).
  - Add `scripts/sign-windows.ps1` and wire `.github/workflows/release.yml` to support **Azure Trusted Signing** (instant SmartScreen reputation) and **PKCS#12 (`.pfx`) Authenticode signing** for both `btype.exe` and Windows installers (`.exe` / `.msi`), verify signatures with `signtool verify /pa /v`, generate `SHA256SUMS.txt`, and document free OSS signing (**SignPath Foundation**) and Azure Trusted Signing setup in `docs/windows-code-signing.md`.

## Capabilities

### New Capabilities
<!-- None; all behavioral additions extend existing canonical capabilities -->

### Modified Capabilities
- `desktop-ui`: Add generalized cross-platform shortcut registration & status reporting, first-launch Shortcut Setup & Live Verification Dialog, and Windows Authenticode packaging & signing pipeline.
- `architecture`: Add typed Tauri v2 shortcut status, capture-pause, and live-test IPC commands (`get_shortcut_status`, `set_shortcut_capture_paused`, `start_shortcut_test`, `stop_shortcut_test`) and events (`btype://shortcut-status`, `btype://shortcut-test-event`), plus backwards-compatible `shortcuts.setupCompleted` / `shortcuts.verifiedAtMs` config schema fields.

## Impact

- **Backend (`apps/desktop/src-tauri`):** `src/hotkeys.rs`, `src/config.rs`, `src/commands.rs`, `src/lib.rs`, `tauri.conf.json`.
- **Frontend (`apps/desktop/src`):** `src/shared/types.ts`, `src/shared/ipc.ts`, `src/shared/i18n.ts`, `src/shared/browserPreview.ts`, `src/studio/StudioApp.tsx`, `src/studio/ShortcutSetupModal.tsx`, `src/studio/views/ShortcutsTypingView.tsx`.
- **Release & Packaging:** `scripts/sign-windows.ps1`, `.github/workflows/release.yml`, `docs/windows-code-signing.md`.
- **Budgets & Safety:** Zero `WH_KEYBOARD_LL` hooks (zero Windows Defender keylogger heuristics), `overlay.html < 40 KB` gz, `index.html < 180 KB` gz, zero `.unwrap()` on runtime paths, zero clippy warnings.
