## ADDED Requirements

### Requirement: Formatting Preview & Autostart Tauri Commands
The desktop IPC contract SHALL expose `preview_postproc`, `get_autostart_enabled`, and `set_autostart_enabled` commands with strict TypeScript DTO mirrors and backwards-compatible `config.json` defaults for all new typography and decoding settings.

#### Scenario: Existing v2 Configuration Migrates Seamlessly With New Defaults
- **GIVEN** an existing `~/.config/btype/config.json` saved by v1.0.0 without new typography or decode-profile keys
- **WHEN** Btype v1.1.0 loads the configuration
- **THEN** deserialization SHALL preserve all existing user preferences and populate every new typography and decode-profile field with safe defaults.
