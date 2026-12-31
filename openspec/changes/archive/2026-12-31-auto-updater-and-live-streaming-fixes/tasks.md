# Implementation Tasks: `auto-updater-and-live-streaming-fixes`

## Phase 1: Real-Time Wayland Streaming & Overlay Anchor Fixes
- [x] 1.1 Remove `DEFERRED_PTT_PASTE` deferral in `apps/desktop/src-tauri/src/injector/linux_wayland.rs`, prepend virtual Alt release before `ydotool` paste when `is_ptt_modifier_held()`, and keep session-scoped clipboard snapshot/restore intact.
- [x] 1.2 Restore `ACTIVATE_TIMEOUT_MS = 260` in `apps/desktop/src-tauri/src/injector/ibus_helper.py` and `CMD_TIMEOUT = 450 ms` in `apps/desktop/src-tauri/src/injector/linux_ibus.rs`.
- [x] 1.3 Fix `show_overlay` and `apply_overlay_geometry` in `apps/desktop/src-tauri/src/lib.rs` to always apply geometry before `show()` and re-assert anchor position after `show()` (plus epoch-guarded 28 ms post-map reinforcement on Linux) so the overlay never jumps to screen center.

## Phase 2: Universal Cross-Platform In-App Auto-Updater Backend
- [x] 2.1 Implement zero-bloat HTTPS updater transport (`curl` + `python3` fallback, OS TLS & proxy safe) and add `UpdatesSettings` (`auto_check: bool`, default `true`) to `apps/desktop/src-tauri/src/config.rs`.
- [x] 2.2 Implement `apps/desktop/src-tauri/src/updater.rs` with GitHub Releases check, semver comparison, install-kind detection (`windows_nsis`, `windows_msi`, `linux_appimage`, `linux_rpm`, `linux_deb`, `manual`), HTTPS host validation, streaming download with `btype://update-progress`, SHA-256 verification against `SHA256SUMS-*.txt`, and platform install + auto-relaunch.
- [x] 2.3 Wire `check_for_updates`, `install_update`, `get_update_status` commands in `commands.rs` and `lib.rs`, plus unit tests for semver parsing, asset matching, SHA-256 checksum parsing, and config defaults.

## Phase 3: Auto-Updater Frontend UI & Bilingual i18n
- [x] 3.1 Mirror `UpdateInfo`, `UpdateProgress`, `UpdatesConfig`, IPC commands/events, and `BrowserPreviewRuntime` support in `types.ts`, `ipc.ts`, and `browserPreview.ts`.
- [x] 3.2 Add complete English (LTR) and Persian (RTL) strings for updates in `apps/desktop/src/shared/i18n.ts`.
- [x] 3.3 Add quiet automatic Update Banner + progress state in `StudioApp.tsx` and dedicated Software Updates group in `GeneralSettingsView.tsx`.

## Phase 4: Release `v1.2.0`, Verification, Review & Git Push
- [x] 4.1 Bump version to `1.2.0` across `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/package.json`, and `.github/workflows/release.yml`.
- [x] 4.2 Run `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `pnpm --dir apps/desktop typecheck`, `pnpm --dir apps/desktop build`, and independent Reviewer subagent audit.
- [x] 4.3 Validate & archive OpenSpec change `auto-updater-and-live-streaming-fixes`, commit to `main`, create tag `v1.2.0`, and push `main` and `v1.2.0` to `origin`.
