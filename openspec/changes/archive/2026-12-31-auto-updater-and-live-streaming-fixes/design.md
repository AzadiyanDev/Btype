# Technical Design: Universal Auto-Updater, Real-Time Wayland Streaming & Overlay Anchor Fix

## 1. Universal In-App Auto-Updater (`apps/desktop/src-tauri/src/updater.rs`)

### 1.1 Install Kind Detection (`InstallKind`)
- **Windows:**
  - `windows_nsis`: default for user-installed NSIS builds (`Btype_*_x64-setup.exe`).
  - `windows_msi`: if installed under `Program Files` with MSI product or no NSIS uninstaller (`uninstall.exe` absent beside `btype.exe`), still supports `.exe` / `.msi` asset selection (prefers NSIS `*-setup.exe` for per-user installs, `.msi` for machine installs).
- **Linux:**
  - `linux_appimage`: `APPIMAGE` environment variable points to an existing regular file -> picks `*.AppImage`.
  - `linux_rpm`: `rpm -qf <current_exe>` succeeds (or `dnf` present on RPM distro) -> picks `*.rpm`.
  - `linux_deb`: `dpkg -S <current_exe>` succeeds (or `apt-get` present on Debian/Ubuntu) -> picks `*.deb`.
  - `manual`: development build (`target/debug` or `target/release`) or unknown layout -> still checks & downloads or opens release page cleanly.

### 1.2 GitHub Releases Protocol & Integrity Verification
- Endpoint: `https://api.github.com/repos/AzadiyanDev/Btype/releases/latest` (`reqwest::blocking::Client`, `User-Agent: Btype/<version>`, connect timeout 8 s, read timeout 15 s for metadata, streaming download with 60 s per-read timeout).
- Strict semantic version parser (`parse_semver("v1.2.0") -> (1, 2, 0)`), strictly rejecting pre-release/downgrade noise unless newer `(major, minor, patch)`.
- SHA-256 verification: looks for `SHA256SUMS-Windows.txt` (Windows) or `SHA256SUMS-Linux.txt` (Linux) among release assets; if present, parses `<64-hex>  <filename>` and requires exact SHA-256 match against the downloaded bytes before executing any installer!
- Download URL validation: only allows HTTPS URLs on `github.com` / `objects.githubusercontent.com` / `release-assets.githubusercontent.com`.

### 1.3 Platform Install & Relaunch Mechanics
- **Windows (`.exe` NSIS):** Spawns a detached `cmd /C` / `powershell` mini-waiter that waits 1.5 s for Btype to exit, runs `"<installer>" /S` (NSIS silent upgrade preserving user config & models), then launches `"<exe>"` — and calls `state.initiate_shutdown(&app)` cleanly! For `.msi`, uses `msiexec /i "<msi>" /passive`.
- **Linux AppImage:** Downloads to `<APPIMAGE>.new`, verifies SHA-256, `chmod 0755`, atomically `fs::rename` over `<APPIMAGE>`, spawns the updated AppImage detached, and cleanly exits the old process.
- **Linux `.rpm` (Fedora/RHEL):** Runs `pkexec dnf install -y <downloaded.rpm>` (native graphical polkit auth dialog, shows `stage: "installing"`), then spawns `/usr/bin/btype` detached and exits the old process!
- **Linux `.deb` (Ubuntu/Debian):** Runs `pkexec apt-get install -y <downloaded.deb>`, then spawns `/usr/bin/btype` detached and exits the old process!

### 1.4 Studio UX
- Non-blocking background check 3.5 s after Studio mounts when `config.updates.autoCheck` is `true` (respecting dismiss-for-version in session).
- Quiet matte-graphite top banner inside Studio when an update is available (shows `v1.2.0` badge, short summary, live progress bar during download/verify/install, and **Update & Restart** CTA).
- Dedicated **Software Updates** `SettingGroup` in **General** settings: current version (`v1.2.0`), install channel readout, **Automatically check for updates** toggle, **Check for updates** button, collapsible release notes, and **Download & Install** button.

## 2. Unbuffered Real-Time Push-to-Talk Typing (`linux_wayland.rs`, `ibus_helper.py`, `linux_ibus.rs`)
- Remove `DEFERRED_PTT_PASTE` whole-utterance buffering in `apps/desktop/src-tauri/src/injector/linux_wayland.rs` so every `LivePrefixLock` committed delta pastes immediately in real time while speaking.
- When `crate::hotkeys::is_ptt_modifier_held()` is true during a `ydotool` paste, prepend virtual modifier releases (`100:0`, `56:0` for Right/Left Alt) before `29:1 47:1 47:0 29:0` (`Ctrl+V`) or `Ctrl+Shift+V` (terminals) so held Right Alt does not corrupt the paste chord.
- Keep session-scoped clipboard snapshot/restore (`SESSION_CLIPBOARD`) so clipboard history is untouched and restored once cleanly at `end_session()`.
- Restore `ACTIVATE_TIMEOUT_MS = 260` in `ibus_helper.py` and `CMD_TIMEOUT = 450 ms` in `linux_ibus.rs` so IBus never prematurely fails on word #1.

## 3. Deterministic Overlay Anchor Positioning (`lib.rs`)
- Update `show_overlay()` to ALWAYS call `apply_overlay_geometry(overlay, cfg)` BEFORE `overlay.show()` AND immediately re-apply `apply_overlay_position(overlay, cfg)` AFTER `overlay.show()`.
- On Linux (`#[cfg(target_os = "linux")]`), also schedule a single lightweight 25 ms post-map position reinforcement (guarded by `overlay_visible` & `overlay_hide_epoch` and skipped if `overlay_drag_unlocked`) so Mutter/GNOME XWayland cannot override newly mapped window placement back to screen center.
