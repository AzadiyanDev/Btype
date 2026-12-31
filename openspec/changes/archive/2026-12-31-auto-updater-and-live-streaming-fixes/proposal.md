# Proposal: Universal In-App Auto-Updater, Live Streaming Injection Fix & Deterministic Overlay Positioning (`v1.2.0`)

## Why

Three user-reported regressions and product gaps block daily usability:
1. Users want Btype to automatically detect and apply new GitHub Releases seamlessly in-app across every supported installation target (Windows `.exe`/`.msi`, Linux `.AppImage`, Fedora/RHEL `.rpm`, and Ubuntu/Debian `.deb`) without manual browser downloads.
2. Real-time streaming typing regressed in `v1.1.0` on Linux Wayland Push-to-Talk: whenever Tier-1b `IBus` fails or times out (e.g. Electron/Chromium apps), Tier-2 `ydotool` buffers all dictated words in `DEFERRED_PTT_PASTE` until the user releases Right Alt instead of typing words live as they speak.
3. The floating Liquid Ring overlay jumps to the center of the screen on GNOME Wayland / XWayland because `v1.1.0` gated `apply_overlay_geometry` behind `overlay_geometry_dirty`, allowing Mutter to reset hidden-and-reshown window placement back to screen center.

## What Changes

- **Universal In-App Auto-Updater Engine (`apps/desktop/src-tauri/src/updater.rs` + Studio UI):**
  - Query GitHub Releases (`AzadiyanDev/Btype/releases/latest`), compare semantic versions against `CARGO_PKG_VERSION`, auto-detect the host install kind (`windows_nsis`, `windows_msi`, `linux_appimage`, `linux_rpm`, `linux_deb`, `manual`), match the platform installer asset, and verify downloaded artifacts against release `SHA256SUMS-*.txt`.
  - Stream download progress (`btype://update-progress`), install cleanly per platform (Windows silent/passive NSIS upgrade + relaunch, Linux AppImage atomic replace + relaunch, Linux `.rpm`/`.deb` via native graphical `pkexec dnf/apt-get install` + relaunch), and expose `updates.autoCheck` in `config.json` (default `true`, zero telemetry; voice pipeline remains 100% offline).
  - Add a quiet, matte-graphite bilingual (English LTR & Persian RTL) Update Banner in Studio when a newer version is available and a dedicated **Software Updates** group in **General** settings with current version, manual Check button, release notes preview, progress bar, and one-click Update & Restart.
- **Restore Unbuffered Real-Time Streaming Injection (`linux_wayland.rs`, `ibus_helper.py`, `linux_ibus.rs`):**
  - Remove `DEFERRED_PTT_PASTE` whole-utterance deferral in `linux_wayland.rs` so stabilized `LivePrefixLock` deltas paste live immediately while speaking, releasing held Alt on the virtual keyboard before `Ctrl+V` / `Ctrl+Shift+V` when a PTT modifier is held.
  - Restore `ACTIVATE_TIMEOUT_MS = 260 ms` in `ibus_helper.py` and `CMD_TIMEOUT = 450 ms` in `linux_ibus.rs` to eliminate premature IBus fallback on word #1.
- **Deterministic Overlay Anchor Positioning (`lib.rs`):**
  - Always apply `apply_overlay_geometry` BEFORE `overlay.show()` and re-assert the calculated anchor position immediately AFTER `overlay.show()` (with a brief post-map reinforcement on Linux) so GNOME/Mutter never centers the overlay on first show or re-show.
- **Release `v1.2.0`:**
  - Bump version to `1.2.0` across workspace manifests, release workflow, and README, and publish to Git (`main` + `v1.2.0` tag).

## Capabilities

### New Capabilities
<!-- Extends canonical desktop-ui, liquid-overlay, and architecture capabilities -->

### Modified Capabilities
- `desktop-ui`: Add universal in-app auto-updater UX & cross-platform installer execution, and restore unbuffered live streaming Tier-2 Wayland typing during Push-to-Talk.
- `liquid-overlay`: Guarantee deterministic anchor positioning across hide/show cycles so the overlay never jumps to screen center on Linux/Windows.
- `architecture`: Add typed update IPC commands (`check_for_updates`, `install_update`, `get_update_status`), `btype://update-progress` event, and backwards-compatible `updates.autoCheck` config field.

## Impact

- **Backend:** `apps/desktop/src-tauri/{Cargo.toml,tauri.conf.json,src/{updater.rs,config.rs,commands.rs,lib.rs,injector/{linux_wayland.rs,linux_ibus.rs,ibus_helper.py}}}`.
- **Frontend:** `apps/desktop/src/{shared/{types.ts,ipc.ts,i18n.ts,browserPreview.ts},studio/{StudioApp.tsx,views/GeneralSettingsView.tsx}}`.
- **Release & Docs:** `.github/workflows/release.yml`, `apps/desktop/package.json`, `README.md`.
