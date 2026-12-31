## ADDED Requirements

### Requirement: Typed Auto-Updater IPC Contract & Configuration
The desktop Tauri v2 IPC contract SHALL expose `check_for_updates`, `install_update`, and `get_update_status` commands, emit `btype://update-progress` during downloads and installs, and persist `updates.autoCheck` (default `true`) in `config.json` with full backwards compatibility.

#### Scenario: Legacy v2 Configuration Loads With Default Auto-Check Enabled
- **GIVEN** an existing `config.json` without an `updates` section
- **WHEN** Btype v1.2.0 loads configuration
- **THEN** `config.updates.autoCheck` SHALL default to `true` without resetting any existing user preferences.
