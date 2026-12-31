## ADDED Requirements

### Requirement: Shortcut Diagnostics, Capture Pause & Live Test IPC Contract
The desktop Tauri v2 IPC contract SHALL expose strictly typed commands and events for shortcut registration health, recording pause/resume, and real-backend shortcut verification, plus backwards-compatible `shortcuts.setupCompleted` and `shortcuts.verifiedAtMs` fields in `config.json`.

#### Canonical Shortcut IPC Commands & Events
- `get_shortcut_status() -> ShortcutStatusDto`: returns `{ registered, backend, activeShortcut, mode, error, remediation, evdevAccessible, waylandPortalStatus }`.
- `set_shortcut_capture_paused(paused: bool) -> Result<(), AppError>`: temporarily suspends global shortcut dispatch while the Studio recorder is listening for a new key binding.
- `start_shortcut_test() -> Result<ShortcutStatusDto, AppError>`: enables real-backend test verification mode so pressing/holding the configured global shortcut emits `btype://shortcut-test-event` instead of starting microphone capture.
- `stop_shortcut_test() -> Result<(), AppError>`: exits test verification mode and restores normal dictation dispatch.
- Event `btype://shortcut-status` — `ShortcutStatusDto` (emitted whenever shortcuts are re-registered).
- Event `btype://shortcut-test-event` — `ShortcutTestEventDto` (`{ phase: "pressed" | "released" | "verified", shortcut, mode, backend, holdMs }`).

#### Scenario: Existing Configuration Loads Cleanly With Shortcut Setup Fields
- **GIVEN** an existing `config.json` from Btype v1.1.0 without `setupCompleted` or `verifiedAtMs` under `shortcuts`
- **WHEN** Btype loads the configuration
- **THEN** deserialization SHALL succeed preserving all existing shortcut bindings and defaulting `setupCompleted` to `false` and `verifiedAtMs` to `null`.

#### Scenario: Pausing Capture Prevents Dictation From Firing While Rebinding
- **GIVEN** a global shortcut (`Alt+Space` or `AltRight`) is currently registered and active
- **WHEN** Studio calls `set_shortcut_capture_paused(true)` while recording a new shortcut
- **THEN** pressing the existing shortcut SHALL NOT trigger `start_dictation`
- **AND** calling `set_shortcut_capture_paused(false)` SHALL immediately restore normal global triggering.
