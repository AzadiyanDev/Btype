## ADDED Requirements

### Requirement: Generalized Cross-Platform Global Shortcut Registration & Live Diagnostics
The desktop backend SHALL register and verify user-configured Toggle and Push-to-Talk global shortcuts (modifier+key combos and standalone keys like `AltRight`, `ControlRight`, `ShiftRight`, `CapsLock`, `F1`–`F12`) across Linux (Wayland & X11) and Windows without silently discarding failures. Linux SHALL use generalized `evdev` bitmap monitoring on Wayland and for standalone keys; Windows SHALL pair `RegisterHotKey` with targeted `GetAsyncKeyState` polling (zero `WH_KEYBOARD_LL` hooks), surfacing real status via `ShortcutStatusDto`.

#### Scenario: User Configures Custom Combo on Linux Wayland
- **GIVEN** Btype is running on Linux Wayland with readable `/dev/input` keyboard access
- **WHEN** the user sets Toggle dictation to `Ctrl+Shift+Space` (or Push-to-Talk to `ControlRight`)
- **THEN** the generalized `evdev` monitor SHALL register the binding without requiring `AltRight`
- **AND** `get_shortcut_status` SHALL report `registered: true` with `backend: "linux_evdev"`.

#### Scenario: Shortcut Registration Conflict Surfaces Real Error on Windows
- **GIVEN** Btype is running on Windows and another application already holds `Alt+Space`
- **WHEN** the user assigns `Alt+Space` as a Toggle shortcut
- **THEN** the backend SHALL NOT silently swallow the `RegisterHotKey` error
- **AND** `get_shortcut_status` and `btype://shortcut-status` SHALL report `registered: false` with a clear conflict reason so the UI guides the user to pick another shortcut.

---

### Requirement: First-Launch Shortcut Setup & Live Verification Dialog
Upon launching Studio when `shortcuts.setupCompleted` is `false`, Studio SHALL display a matte-graphite bilingual (English LTR & Persian RTL) **Shortcut Setup & Live Verification Dialog** that lets the user choose their activation mode (`Push-to-Talk` or `Toggle`), record or select a shortcut while global triggers are paused, and verify it live through the real OS global shortcut engine without starting audio capture.

#### Scenario: First-Launch Shortcut Selection and Live Global Verification
- **GIVEN** Studio opens for the first time (`shortcuts.setupCompleted === false`)
- **WHEN** the user selects `Toggle` or `Push-to-Talk`, records a shortcut (or chooses a preset), and activates live verification (`start_shortcut_test`)
- **THEN** the real OS global shortcut backend SHALL intercept the user's physical key press (and key hold + release for Push-to-Talk) and emit `btype://shortcut-test-event` without opening the microphone
- **AND** upon verification, Studio SHALL show an explicit verified confirmation and persist `shortcuts.setupCompleted = true` and `shortcuts.verifiedAtMs` when the user finishes setup.

#### Scenario: Re-Running Shortcut Verification From Shortcuts Settings
- **GIVEN** the user has already completed initial shortcut setup
- **WHEN** the user opens **Shortcuts & Typing** settings
- **THEN** Studio SHALL display the current shortcut registration status (active backend, verified badge, or remediation notice) and provide a button to re-open the Shortcut Setup & Live Verification Dialog at any time.

---

### Requirement: Windows Publisher Identity & Authenticode Code-Signing Release Pipeline
The Windows build configuration and GitHub release workflow SHALL embed explicit publisher metadata (`AzadiyanDev`), maintain per-user NSIS installation (`currentUser`, no UAC elevation prompt), generate `SHA256SUMS.txt` checksums, and automatically Authenticode-sign and verify (`signtool verify /pa /v`) both `btype.exe` and Windows installers (`.exe`, `.msi`) with SHA-256 and RFC 3161 timestamping whenever Azure Trusted Signing or PKCS#12 certificate secrets are configured.

#### Scenario: Signed Windows Release Build With Configured Credentials
- **GIVEN** the GitHub Actions release workflow runs on `windows-latest` with Azure Trusted Signing or `WINDOWS_CERTIFICATE_BASE64` secrets configured
- **WHEN** Tauri builds the NSIS `.exe` and WiX `.msi` installers
- **THEN** `scripts/sign-windows.ps1` SHALL sign both the application executable and every generated installer with SHA-256 and an RFC 3161 timestamp server and pass `signtool verify /pa /v`
- **AND** when signing secrets are absent, the workflow SHALL still build cleanly, publish `SHA256SUMS.txt`, and record unsigned build status in the CI log.
