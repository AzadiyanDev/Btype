## ADDED Requirements

### Requirement: Power-User Writing Controls, Live Sandbox, Starter Packs & OS Autostart
Studio SHALL expose writing style profiles, grouped Persian and English typography toggles, an expanded 20+ voice-command reference, a live Rust-backed formatting sandbox, replacement starter packs with JSON export/import, live Studio metrics and re-format controls, OS Launch-at-Login management, decoding speed/accuracy profiles, config JSON export/import, and a Tray Writing Style submenu in English (LTR) and Persian (RTL).

#### Scenario: Live Formatting Sandbox Evaluates Active Rules via Rust Core
- **GIVEN** the user opens Audio & Text settings and enters a Persian/English test sentence in the live formatting sandbox
- **WHEN** the user toggles Persian Compounds or English Contractions
- **THEN** Studio SHALL invoke `preview_postproc` and display the exact formatted output from `PersianPostProcessor` immediately.

#### Scenario: Launch at System Login Synchronizes Native Autostart Entry
- **GIVEN** the user toggles Launch at Login in General settings on Linux or Windows
- **WHEN** `set_autostart_enabled` executes
- **THEN** the backend SHALL create or remove the native user-level autostart entry (`~/.config/autostart/btype.desktop` on Linux or `HKCU\...\Run\Btype` on Windows) without requiring administrator privileges.
