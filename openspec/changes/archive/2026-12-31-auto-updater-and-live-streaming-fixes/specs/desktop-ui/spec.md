## ADDED Requirements

### Requirement: Universal In-App Auto-Updater Across Windows and Linux Packages
Studio SHALL check GitHub Releases for newer Btype versions (automatically on startup when `updates.autoCheck` is enabled and manually from General settings), display version info, release notes, and live download progress in English (LTR) and Persian (RTL), verify SHA-256 checksums when published, and apply updates seamlessly for Windows NSIS/MSI, Linux AppImage, Fedora/RHEL `.rpm`, and Ubuntu/Debian `.deb` installations.

#### Scenario: Update Available Banner and One-Click Install
- **GIVEN** a newer semantic release exists on GitHub Releases with a matching asset for the host installation kind
- **WHEN** `check_for_updates` completes
- **THEN** Studio SHALL display a non-intrusive update banner with the new version and a one-click Update button
- **AND WHEN** the user clicks Update, `install_update` SHALL stream download progress via `btype://update-progress`, verify SHA-256 against release checksums if available, install via the platform-native mechanism, and relaunch Btype automatically.

#### Scenario: Voice Dictation Remains 100% Offline When Updates Are Disabled or Unreachable
- **GIVEN** the host has no internet access or `updates.autoCheck` is disabled
- **WHEN** Btype launches
- **THEN** startup and dictation SHALL proceed without delay or blocking errors, with zero audio or transcript network activity.

---

### Requirement: Unbuffered Real-Time Push-to-Talk Streaming Injection on Linux Wayland
During Push-to-Talk dictation in `Auto-Type` mode on Linux Wayland, stabilized `LivePrefixLock` deltas SHALL inject live while the user is speaking rather than buffering until key release, clearing held Alt modifier state on the virtual keyboard before synthetic paste chords when falling back to Tier-2 `ydotool`.

#### Scenario: Live Word-by-Word Typing in Electron Apps While Holding Right Alt
- **GIVEN** the user holds Right Alt on GNOME Wayland with an Electron/Chromium text input focused where IBus returns `no_focus`
- **WHEN** `LivePrefixLock` emits committed word deltas mid-sentence
- **THEN** Tier-2 `ydotool` SHALL paste each stabilized delta immediately in real time (without waiting for Right Alt release), preserving session-scoped clipboard restoration at dictation end.
