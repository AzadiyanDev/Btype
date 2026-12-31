# Technical Design: Cross-Platform Global Shortcuts, Setup Verification Dialog & Windows Signing

## 1. Root-Cause Summary

1. **Silent failure masking:** `AppState::apply_config_patch` discards the `Result` of `hotkeys::register_shortcuts(...)` (`let _ = ...`), and `register_shortcuts` also swallows Wayland errors by returning `Ok(())`.
2. **Linux Wayland coverage gap:** `right_alt` only checks hardcoded `KEY_RIGHTALT` (evdev code 100) in `PushToTalk` mode. Any other key or combo on Wayland falls through to `tauri-plugin-global-shortcut` (X11 `XGrabKey`), which cannot intercept global shortcuts across native Wayland windows.
3. **Windows binding & PTT gaps:** `tauri-plugin-global-shortcut` (`RegisterHotKey`) rejects standalone modifier keys (`AltRight`, `ControlRight`) and its Windows release poller checks `GetAsyncKeyState == 0` instead of `(state & 0x8000) == 0`. Conflicts with system/PowerToys `Alt+Space` fail silently.
4. **No first-launch onboarding or real verification:** Users have no dialog on first launch ("login") to pick their shortcut and confirm that the OS actually delivers key press/release events to Btype.
5. **Windows SmartScreen warning:** `tauri.conf.json` lacks `bundle.publisher` and Authenticode signing configuration, and `.github/workflows/release.yml` produces unsigned `.exe`/`.msi` artifacts.

## 2. Backend Shortcut Architecture (`apps/desktop/src-tauri/src/hotkeys.rs`)

### 2.1 Canonical `ParsedShortcut` Representation
- `ShortcutKey`: unified enum covering modifiers (`AltLeft`, `AltRight`, `ControlLeft`, `ControlRight`, `ShiftLeft`, `ShiftRight`, `SuperLeft`, `SuperRight`) and non-modifier keys (`Space`, `A`–`Z`, `Digit0`–`Digit9`, `F1`–`F12`, `CapsLock`, `ScrollLock`, `Pause`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `Tab`, `Enter`, `Backspace`, `Delete`, arrows, and OEM punctuation).
- `ParsedShortcut { modifiers: ModFlags, primary: ShortcutKey, canonical: String }`:
  - `is_standalone_modifier()`: true when `modifiers.is_empty()` and `primary` is a modifier key (e.g., `AltRight`, `ControlRight`, `ShiftRight`).
  - `to_global_hotkey_string() -> Option<String>`: converts combos and non-modifier single keys (`F8`, `Alt+Space`, `Ctrl+Shift+Space`) to `global-hotkey` format; returns `None` for standalone modifier keys.
  - `to_evdev_spec()` (Linux) and `to_win32_vk_spec()` (Windows): converts modifiers (matching either Left/Right modifier bit unless side-specific) + primary key code.

### 2.2 Runtime Modes (`AtomicBool` + `RwLock<ShortcutRuntime>`)
- `SHORTCUT_CAPTURE_PAUSED: AtomicBool`: when `true`, both `global-shortcut` callbacks and native pollers ignore all triggers (so recording never triggers dictation).
- `SHORTCUT_TEST_MODE: AtomicBool`: when `true`, matched triggers do NOT start/stop dictation; instead they emit `btype://shortcut-test-event`:
  - **Toggle mode:** on press → emits `phase: "verified"` (with `holdMs: 0`).
  - **Push-to-Talk mode:** on hold-start → emits `phase: "pressed"`; on release → emits `phase: "verified"` (with `holdMs`).
- `LAST_STATUS: RwLock<ShortcutStatusDto>`: updated atomically on every `register_shortcuts` call and broadcast via `btype://shortcut-status`.

### 2.3 Platform Execution Strategy
- **Linux:**
  - Generalized `linux_evdev` single background thread (hot-swaps its target `Arc<RwLock<EvdevBinding>>`, zero thread leak on rebind!).
  - Uses `EVIOCGKEY` ioctl bitmap ONLY for the target keycode(s) (zero event-stream reading / keylogging) and periodic `loginctl` active/unlocked session checks.
  - **Wayland:** Uses `linux_evdev` for ALL shortcuts (both Toggle and Push-to-Talk, combos and standalone keys). If `/dev/input/event*` is unreadable, reports `registered: false`, `backend: "unavailable_evdev_permission"`, and remediation command `sudo usermod -aG input $USER` (plus `btype --toggle` CLI fallback).
  - **X11:** Uses `tauri-plugin-global-shortcut` (`XGrabKey`) for modifier+key Toggle combos (consumes keystrokes cleanly), and `linux_evdev` for standalone keys (`AltRight`, `ControlRight`) and Push-to-Talk (or fallback if `XGrabKey` fails).
- **Windows:**
  - **Zero `WH_KEYBOARD_LL` hooks** to avoid Windows Defender / AV keylogger false positives.
  - **Toggle combos & non-modifier function keys:** `tauri-plugin-global-shortcut` (`RegisterHotKey`) so the combo is cleanly intercepted; errors are surfaced explicitly in `ShortcutStatusDto`.
  - **Push-to-Talk (any key/combo) & standalone modifier keys (Toggle or PTT):** Dedicated `windows_poll` single background thread polling ONLY the configured VK code(s) via `(GetAsyncKeyState(vk) as u16 & 0x8000) != 0` at 12 ms idle / 8 ms active. Hot-swappable target config via `Arc<RwLock<WinBinding>>`.

## 3. First-Launch Setup & Live Verification UI

- **`apps/desktop/src/studio/ShortcutSetupModal.tsx`:**
  - Opens automatically in `StudioApp` once `getConfig()` resolves with `!cfg.shortcuts.setupCompleted` (and can be reopened anytime from `ShortcutsTypingView`).
  - Matte graphite modal (`bg-surface`, hairline borders, calm `140ms` transitions, full English LTR & Persian RTL support).
  - **3 crisp inline sections in one compact dialog:**
    1. **Mode selector:** `Push-to-Talk` vs `Toggle`.
    2. **Shortcut recorder + quick presets:** Click-to-record (calls `setShortcutCapturePaused(true)` while recording, supports `AltRight`, `ControlRight`, `ShiftRight`, `F8`, `F9`, and any `Ctrl`/`Alt`/`Shift`/`Super` + key combo!) + one-click conflict-free presets (`Right Alt`, `Ctrl+Shift+Space`, `Alt+Space`, `F8`). Shows immediate backend registration status or conflict/permission remediation.
    3. **Live Global Test box:** Calls `startShortcutTest()` and listens to `btype://shortcut-test-event`. Prompt tells user to press (or hold & release for PTT) their chosen shortcut right now; transitions visually from *Waiting* → *Holding...* (PTT) → *Verified!* with backend badge (`Linux evdev`, `Windows Global Hotkey`, etc.).
  - **Actions:** `Skip for now` (closes for this session, or `Save & Finish` which persists `shortcuts.setupCompleted = true` and `verifiedAtMs`).
- **`apps/desktop/src/studio/views/ShortcutsTypingView.tsx`:**
  - Live **Shortcut Status Banner** showing whether the current shortcut is active, which backend handles it, or why it failed (with copyable fix command for Linux `input` group if needed).
  - Calls `setShortcutCapturePaused(true/false)` whenever `recordingSlot` toggles!
  - Adds **Setup & Test Shortcut** button to launch `ShortcutSetupModal` anytime.
  - Allows recording standalone trigger keys (`AltRight`, `ControlRight`, `ShiftRight`, `F1`–`F12`) on BOTH Linux and Windows.

## 4. Windows Authenticode Signing & SmartScreen Remediation

- **`apps/desktop/src-tauri/tauri.conf.json`:**
  - Add `"publisher": "AzadiyanDev"` to `bundle`.
  - Under `bundle.windows`, set `"digestAlgorithm": "sha256"`, `"timestampUrl": "http://timestamp.digicert.com"`, `"tsp": true`, keeping `"nsis": { "installMode": "currentUser" }`.
- **`scripts/sign-windows.ps1`:**
  - Invoked by CI (or Tauri `signCommand` when signing env vars are present) to sign a target PE/MSI file using:
    1. **Azure Trusted Signing** (`AZURE_SIGNING_ENDPOINT` + `AZURE_SIGNING_ACCOUNT` + `AZURE_SIGNING_PROFILE`) via `signtool.exe` + `Azure.CodeSigning.Dlib` + `http://timestamp.acs.microsoft.com`.
    2. **PKCS#12 Certificate** (`WINDOWS_CERTIFICATE_PATH` + `WINDOWS_CERTIFICATE_PASSWORD`) via `signtool.exe sign /fd sha256 /tr http://timestamp.digicert.com /td sha256`.
  - Verifies every signed binary with `signtool.exe verify /pa /v`.
- **`.github/workflows/release.yml`:**
  - Automatically configures Azure Trusted Signing or PFX certificate when corresponding repository secrets are present, passes `TAURI_SIGNING_COMMAND` / signs both `btype.exe` and final installers, runs `signtool verify /pa /v`, and publishes `SHA256SUMS.txt` alongside release assets.
- **`docs/windows-code-signing.md`:**
  - Concise setup guide for enabling **SignPath Foundation (free for open-source)** or **Azure Trusted Signing (instant SmartScreen removal)** with GitHub Secrets.
