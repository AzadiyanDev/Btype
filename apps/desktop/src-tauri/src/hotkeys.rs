use crate::commands::{DictationSource, PlatformCapabilitiesDto};
use crate::config::ShortcutsSettings;
use crate::error::AppError;
use crate::injector::{detect_display_server, resolve_settle_delay_ms, DisplayServer};
use crate::AppState;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use voice_core::DictationMode;

const SHORTCUT_DEBOUNCE: Duration = Duration::from_millis(30);

static PTT_MODIFIER_HELD: AtomicBool = AtomicBool::new(false);

/// Returns `true` while a Push-to-Talk key (e.g. Right Alt or a global PTT combo) is physically
/// held down, allowing OS injectors to avoid emitting corrupted modified paste chords.
pub fn is_ptt_modifier_held() -> bool {
    PTT_MODIFIER_HELD.load(Ordering::Acquire)
}

/// Returns `$XDG_RUNTIME_DIR/btype.sock` (or `/tmp/btype-$UID.sock` fallback) on Unix.
pub fn control_socket_path() -> PathBuf {
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !runtime_dir.is_empty() {
            return PathBuf::from(runtime_dir).join("btype.sock");
        }
    }
    PathBuf::from(format!("/tmp/btype-{}.sock", current_uid()))
}

fn current_uid() -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self")
            .map(|m| m.uid())
            .unwrap_or(1000)
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// Sends a fast `< 5 ms` CLI control command (`toggle`, `start`, `stop`) to a running instance.
#[cfg(unix)]
pub fn send_cli_socket_command(cmd: &str) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let path = control_socket_path();
    let mut stream = UnixStream::connect(&path).map_err(|e| {
        format!(
            "Btype is not running or socket {} is unreachable ({e})",
            path.display()
        )
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    stream
        .write_all(format!("{cmd}\n").as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("failed to send '{cmd}' to Btype socket: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let _ = reader.read_line(&mut reply);
    if let Some(err) = reply.trim().strip_prefix("err:") {
        return Err(err.trim().to_string());
    }
    Ok(())
}

/// Spawns the Linux/Unix local IPC listener on `$XDG_RUNTIME_DIR/vtot.sock` for Wayland hotkeys.
#[cfg(unix)]
pub fn spawn_unix_socket_server(app: AppHandle) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let path = control_socket_path();
    let _ = std::fs::remove_file(&path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let Ok(listener) = UnixListener::bind(&path) else {
        eprintln!(
            "[btype] warning: failed to bind control socket {}",
            path.display()
        );
        return;
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));

    let _ = std::thread::Builder::new()
        .name("btype-cli-sock".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut stream) = conn else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                let mut line = String::new();
                {
                    let mut reader = BufReader::new((&stream).take(64));
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                }
                let cmd = line.trim().to_ascii_lowercase();
                let state = app.state::<Arc<AppState>>();
                let result = match cmd.as_str() {
                    "toggle" => state.toggle_dictation(&app, DictationSource::Cli),
                    "start" => state.start_dictation(&app, DictationSource::Cli),
                    "stop" => state.stop_dictation(&app),
                    "cancel" => state.cancel_dictation(&app),
                    "ping" => Ok(()),
                    _ => Err(AppError::InvalidArgument(format!(
                        "unknown socket command: {cmd}"
                    ))),
                };
                let reply = match result {
                    Ok(()) => "ok\n".to_string(),
                    Err(e) => format!("err: {e}\n"),
                };
                let _ = stream.write_all(reply.as_bytes());
                let _ = stream.flush();
            }
        });
}

#[cfg(unix)]
pub fn cleanup_unix_socket() {
    let _ = std::fs::remove_file(control_socket_path());
}

#[derive(Default)]
struct DebounceTracker {
    last_pressed: Option<Instant>,
    last_released: Option<Instant>,
}

impl DebounceTracker {
    fn accept(&mut self, state: ShortcutState) -> bool {
        let now = Instant::now();
        match state {
            ShortcutState::Pressed => {
                if self
                    .last_pressed
                    .is_some_and(|t| now.duration_since(t) < SHORTCUT_DEBOUNCE)
                {
                    return false;
                }
                self.last_pressed = Some(now);
                true
            }
            ShortcutState::Released => {
                if self
                    .last_released
                    .is_some_and(|t| now.duration_since(t) < SHORTCUT_DEBOUNCE)
                {
                    return false;
                }
                self.last_released = Some(now);
                true
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod right_alt {
    use super::*;
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use voice_core::PipelineState;

    const KEY_RIGHTALT: usize = 100;
    type KeyBits = [u8; 16];
    const HOLD: Duration = Duration::from_millis(55);
    const POLL: Duration = Duration::from_millis(16);
    const POLL_ACTIVE: Duration = Duration::from_millis(8);
    const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(2500);

    // Query a state bitmap, never read or forward keyboard events. Only inspect
    // KEY_RIGHTALT; left Alt and auto-repeat cannot start additional sessions.
    fn right_alt(file: &File, capabilities: bool) -> Option<bool> {
        let mut bits = KeyBits::default();
        let nr = if capabilities { 0x21 } else { 0x18 }; // EVIOCGBIT(EV_KEY), EVIOCGKEY
        let request = libc::_IOR::<KeyBits>(b'E' as u32, nr);
        // SAFETY: fd is borrowed and the writable buffer matches the ioctl's encoded length.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), request, bits.as_mut_ptr()) };
        (result >= 0).then(|| bits[KEY_RIGHTALT / 8] & (1 << (KEY_RIGHTALT % 8)) != 0)
    }

    fn keyboards() -> Vec<File> {
        std::fs::read_dir("/dev/input")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"event"))
            .filter_map(|entry| File::open(entry.path()).ok())
            .filter(|file| right_alt(file, true) == Some(true))
            .collect()
    }

    #[derive(Default)]
    enum Hold {
        #[default]
        Idle,
        Pending(Instant),
        Active,
        Ignored,
    }

    impl Hold {
        fn update(&mut self, down: bool, now: Instant, start: impl FnOnce() -> bool) -> bool {
            if !down {
                let stop = matches!(self, Self::Active);
                *self = Self::Idle;
                return stop;
            }
            match self {
                Self::Idle => *self = Self::Pending(now),
                Self::Pending(since) if now.duration_since(*since) >= HOLD => {
                    *self = if start() { Self::Active } else { Self::Ignored };
                }
                _ => {}
            }
            false
        }
    }

    fn query_session_unlocked() -> bool {
        // evdev is seat-wide; do not activate behind a locked or inactive logind session.
        if !std::path::Path::new("/run/systemd/seats").exists() {
            return true;
        }
        let Ok(out) = std::process::Command::new("loginctl")
            .args(["show-session", "auto", "-p", "Active", "-p", "LockedHint"])
            .output()
        else {
            // Fail open gracefully if `loginctl` cannot be spawned.
            return true;
        };
        if !out.status.success() {
            // Fail open gracefully when `XDG_SESSION_ID` is unset (e.g. non-logind shells).
            return std::env::var_os("XDG_SESSION_ID")
                .map(|v| v.is_empty())
                .unwrap_or(true);
        }
        let status = String::from_utf8_lossy(&out.stdout);
        let active_ok = !status.lines().any(|l| l == "Active=no");
        let unlocked_ok = !status.lines().any(|l| l == "LockedHint=yes");
        active_ok && unlocked_ok
    }

    struct Monitor(Arc<AtomicBool>);

    pub fn configure(app: &AppHandle, enabled: bool) -> Result<(), AppError> {
        if let Some(monitor) = app.try_state::<Monitor>() {
            monitor.0.store(enabled, Ordering::Release);
            if !enabled {
                PTT_MODIFIER_HELD.store(false, Ordering::Release);
            }
            return Ok(());
        }
        if !enabled {
            PTT_MODIFIER_HELD.store(false, Ordering::Release);
            return Ok(());
        }
        let mut devices = keyboards();
        let missing = devices.is_empty();
        let flag = Arc::new(AtomicBool::new(true));
        let running = flag.clone();
        let handle = app.clone();
        std::thread::Builder::new()
            .name("btype-right-alt".into())
            .spawn(move || {
                let state = handle.state::<Arc<AppState>>();
                let mut hold = Hold::default();
                let mut session_unlocked = query_session_unlocked();
                let mut check_lock = Instant::now() + LOCK_CHECK_INTERVAL;
                let mut rescan = Instant::now() + Duration::from_secs(3);
                while !state.is_quitting() {
                    let enabled = running.load(Ordering::Acquire);
                    let now = Instant::now();
                    if !enabled {
                        devices.clear();
                        rescan = now;
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                    } else if now >= rescan && !matches!(hold, Hold::Pending(_) | Hold::Active) {
                        devices = keyboards();
                        rescan = now + Duration::from_secs(3);
                    }

                    let down = devices.iter().any(|f| right_alt(f, false) == Some(true));

                    // Refresh logind lock state only periodically and never synchronously on a
                    // press or release edge so key transitions stay < 8 ms.
                    if enabled && now >= check_lock && !matches!(hold, Hold::Pending(_)) {
                        let on_edge = (down && matches!(hold, Hold::Idle))
                            || (!down && matches!(hold, Hold::Active));
                        if !on_edge {
                            check_lock = now + LOCK_CHECK_INTERVAL;
                            session_unlocked = query_session_unlocked();
                            if !session_unlocked && matches!(hold, Hold::Active) {
                                hold = Hold::Ignored;
                                PTT_MODIFIER_HELD.store(false, Ordering::Release);
                                let _ = state.cancel_dictation(&handle);
                            }
                        }
                    }

                    if !down {
                        // Clear before stop_dictation so Thread 4 immediately sees the release.
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                    }

                    let stopped = hold.update(down, now, || {
                        if !session_unlocked
                            || !matches!(
                                state.current_pipeline_state(),
                                PipelineState::Idle | PipelineState::Error
                            )
                        {
                            return false;
                        }
                        PTT_MODIFIER_HELD.store(true, Ordering::Release);
                        state
                            .start_dictation(&handle, DictationSource::PushToTalk)
                            .is_ok()
                    });

                    PTT_MODIFIER_HELD.store(
                        enabled && down && matches!(hold, Hold::Pending(_) | Hold::Active),
                        Ordering::Release,
                    );

                    if stopped {
                        if session_unlocked {
                            let _ = state.stop_dictation(&handle);
                        } else {
                            let _ = state.cancel_dictation(&handle);
                        }
                    }

                    let sleep_dur = if devices.is_empty() {
                        Duration::from_millis(250)
                    } else if matches!(hold, Hold::Pending(_) | Hold::Active) {
                        POLL_ACTIVE
                    } else {
                        POLL
                    };
                    std::thread::sleep(sleep_dur);
                }
                PTT_MODIFIER_HELD.store(false, Ordering::Release);
            })
            .map_err(|e| AppError::Shortcut(e.to_string()))?;
        app.manage(Monitor(flag));
        if missing {
            return Err(AppError::Shortcut(
                "Right Alt needs a readable /dev/input keyboard; retrying automatically".into(),
            ));
        }
        Ok(())
    }

    #[test]
    fn tap_repeat_and_unowned_session_do_not_toggle_recording() {
        let mut hold = Hold::default();
        let t = Instant::now();
        assert!(!hold.update(true, t, || panic!()));
        assert!(!hold.update(false, t + POLL, || panic!()));
        for owned in [false, true] {
            assert!(!hold.update(true, t, || panic!()));
            assert!(!hold.update(true, t + HOLD, || owned));
            assert!(!hold.update(true, t + HOLD + POLL, || panic!()));
            assert_eq!(hold.update(false, t + HOLD + POLL, || panic!()), owned);
            assert!(!hold.update(false, t + HOLD + POLL, || panic!()));
        }
    }
}

/// Registers configured global shortcuts with 30 ms Toggle / Push-to-Talk debounce.
pub fn register_shortcuts(app: &AppHandle, shortcuts: &ShortcutsSettings) -> Result<(), AppError> {
    PTT_MODIFIER_HELD.store(false, Ordering::Release);
    let manager = app.global_shortcut();
    let _ = manager.unregister_all();

    let toggle_combo = shortcuts.toggle_dictation.trim();
    let ptt_combo = shortcuts
        .push_to_talk
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mode = shortcuts.mode;
    #[cfg(target_os = "linux")]
    {
        let right_alt_ptt = mode == DictationMode::PushToTalk
            && ptt_combo
                .unwrap_or(toggle_combo)
                .eq_ignore_ascii_case("AltRight");
        right_alt::configure(app, right_alt_ptt)?;
        if right_alt_ptt {
            return Ok(());
        }
    }

    #[cfg(target_os = "linux")]
    let ptt_combo = ptt_combo.filter(|s| !s.eq_ignore_ascii_case("AltRight"));
    let same_key_ptt = ptt_combo.is_none() && mode == DictationMode::PushToTalk;

    if !toggle_combo.is_empty() {
        let debounce = Arc::new(Mutex::new(DebounceTracker::default()));
        let register_res =
            manager.on_shortcut(toggle_combo, move |app_handle, _shortcut, event| {
                let allowed = debounce
                    .lock()
                    .map(|mut d| d.accept(event.state))
                    .unwrap_or(true);
                if !allowed {
                    return;
                }
                let state = app_handle.state::<Arc<AppState>>();
                if same_key_ptt {
                    match event.state {
                        ShortcutState::Pressed => {
                            PTT_MODIFIER_HELD.store(true, Ordering::Release);
                            if state
                                .start_dictation(app_handle, DictationSource::PushToTalk)
                                .is_err()
                            {
                                PTT_MODIFIER_HELD.store(false, Ordering::Release);
                            }
                        }
                        ShortcutState::Released => {
                            PTT_MODIFIER_HELD.store(false, Ordering::Release);
                            let _ = state.stop_dictation(app_handle);
                        }
                    }
                } else if event.state == ShortcutState::Pressed {
                    let _ = state.toggle_dictation(app_handle, DictationSource::Hotkey);
                }
            });

        if let Err(err) = register_res {
            // Pure Wayland compositors routinely deny X11-style global key grabs;
            // keep startup healthy because `$XDG_RUNTIME_DIR/vtot.sock` handles `vtot --toggle`.
            if detect_display_server() != DisplayServer::Wayland {
                return Err(AppError::Shortcut(format!(
                    "failed to register shortcut '{toggle_combo}': {err}"
                )));
            }
        }
    }

    if let Some(ptt) = ptt_combo {
        if !ptt.eq_ignore_ascii_case(toggle_combo) {
            let debounce = Arc::new(Mutex::new(DebounceTracker::default()));
            let register_res = manager.on_shortcut(ptt, move |app_handle, _shortcut, event| {
                let allowed = debounce
                    .lock()
                    .map(|mut d| d.accept(event.state))
                    .unwrap_or(true);
                if !allowed {
                    return;
                }
                let state = app_handle.state::<Arc<AppState>>();
                match event.state {
                    ShortcutState::Pressed => {
                        PTT_MODIFIER_HELD.store(true, Ordering::Release);
                        if state
                            .start_dictation(app_handle, DictationSource::PushToTalk)
                            .is_err()
                        {
                            PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        }
                    }
                    ShortcutState::Released => {
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        let _ = state.stop_dictation(app_handle);
                    }
                }
            });
            if let Err(err) = register_res {
                if detect_display_server() != DisplayServer::Wayland {
                    return Err(AppError::Shortcut(format!(
                        "failed to register push-to-talk shortcut '{ptt}': {err}"
                    )));
                }
            }
        }
    }

    Ok(())
}

/// Probes OS, display server, injector ladder, Wayland portal status, and GPU safeguards.
pub fn probe_platform_capabilities() -> PlatformCapabilitiesDto {
    let server = detect_display_server();
    let default_delay = resolve_settle_delay_ms(None, server) as u32;

    #[cfg(target_os = "linux")]
    let nvidia_detected = std::path::Path::new("/sys/module/nvidia").exists();
    #[cfg(not(target_os = "linux"))]
    let nvidia_detected = false;

    let dmabuf_disabled = std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    #[cfg(target_os = "windows")]
    {
        PlatformCapabilitiesDto {
            os: "windows".to_string(),
            display_server: "windows".to_string(),
            active_injector_tier: "Win32 SendInput (UTF-16) + Clipboard-Swap".to_string(),
            available_injector_tiers: vec![
                "win32_sendinput".to_string(),
                "clipboard_swap".to_string(),
            ],
            supports_auto_type: true,
            supports_active_window_query: true,
            wayland_portal_status: "not_applicable".to_string(),
            cli_trigger_command: "btype --toggle".to_string(),
            nvidia_detected,
            dmabuf_disabled,
            default_clipboard_restore_delay_ms: default_delay,
        }
    }

    #[cfg(target_os = "linux")]
    {
        use crate::injector::linux_wayland::{
            command_exists, is_gnome_wayland, probe_wayland_tier, WaylandInjectorTier,
        };

        match server {
            DisplayServer::X11 => {
                let ibus_ready = crate::injector::linux_ibus::is_available();
                let mut available = Vec::new();
                if ibus_ready {
                    available.push("ibus_direct".to_string());
                }
                available.push("x11_clipboard_xtest".to_string());
                available.push("clipboard_only".to_string());
                PlatformCapabilitiesDto {
                    os: "linux".to_string(),
                    display_server: "x11".to_string(),
                    active_injector_tier: if ibus_ready {
                        "IBus direct (zero-clipboard)".to_string()
                    } else {
                        "x11rb Clipboard-Swap + XTest".to_string()
                    },
                    available_injector_tiers: available,
                    supports_auto_type: true,
                    supports_active_window_query: true,
                    wayland_portal_status: "not_applicable".to_string(),
                    cli_trigger_command: "btype --toggle".to_string(),
                    nvidia_detected,
                    dmabuf_disabled,
                    default_clipboard_restore_delay_ms: default_delay,
                }
            }
            DisplayServer::Wayland => {
                let tier = probe_wayland_tier();
                let active_label = match tier {
                    WaylandInjectorTier::Wtype => "wtype (zwp_virtual_keyboard_v1)".to_string(),
                    WaylandInjectorTier::Ibus => "IBus direct (zero-clipboard)".to_string(),
                    WaylandInjectorTier::YdotoolClipboard => "clipboard_swap + ydotool".to_string(),
                    WaylandInjectorTier::PortalRemoteDesktop => {
                        "xdg-desktop-portal RemoteDesktop".to_string()
                    }
                    WaylandInjectorTier::ClipboardOnly => "clipboard_only".to_string(),
                };

                let mut available = Vec::new();
                if !is_gnome_wayland() && command_exists("wtype") {
                    available.push("wtype".to_string());
                }
                if crate::injector::linux_ibus::is_available() {
                    available.push("ibus_direct".to_string());
                }
                if command_exists("ydotool") {
                    available.push("clipboard_swap + ydotool".to_string());
                }
                if command_exists("wl-copy") {
                    available.push("wl-copy".to_string());
                }
                available.push("clipboard_only".to_string());

                let has_hypr_or_sway = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
                    .map(|v| !v.is_empty())
                    .unwrap_or(false)
                    || std::env::var("SWAYSOCK")
                        .map(|v| !v.is_empty())
                        .unwrap_or(false);

                let portal_status = probe_wayland_global_shortcuts_portal();

                PlatformCapabilitiesDto {
                    os: "linux".to_string(),
                    display_server: "wayland".to_string(),
                    active_injector_tier: active_label,
                    available_injector_tiers: available,
                    supports_auto_type: matches!(
                        tier,
                        WaylandInjectorTier::Wtype
                            | WaylandInjectorTier::Ibus
                            | WaylandInjectorTier::YdotoolClipboard
                    ),
                    supports_active_window_query: has_hypr_or_sway,
                    wayland_portal_status: portal_status.to_string(),
                    cli_trigger_command: "btype --toggle".to_string(),
                    nvidia_detected,
                    dmabuf_disabled,
                    default_clipboard_restore_delay_ms: default_delay,
                }
            }
            _ => PlatformCapabilitiesDto {
                os: "linux".to_string(),
                display_server: server.as_str().to_string(),
                active_injector_tier: "clipboard_only".to_string(),
                available_injector_tiers: vec!["clipboard_only".to_string()],
                supports_auto_type: false,
                supports_active_window_query: false,
                wayland_portal_status: "unavailable".to_string(),
                cli_trigger_command: "btype --toggle".to_string(),
                nvidia_detected,
                dmabuf_disabled,
                default_clipboard_restore_delay_ms: default_delay,
            },
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        PlatformCapabilitiesDto {
            os: std::env::consts::OS.to_string(),
            display_server: server.as_str().to_string(),
            active_injector_tier: "clipboard_only".to_string(),
            available_injector_tiers: vec!["clipboard_only".to_string()],
            supports_auto_type: false,
            supports_active_window_query: false,
            wayland_portal_status: "not_applicable".to_string(),
            cli_trigger_command: "btype --toggle".to_string(),
            nvidia_detected,
            dmabuf_disabled,
            default_clipboard_restore_delay_ms: default_delay,
        }
    }
}

/// Checks whether XDG `org.freedesktop.portal.GlobalShortcuts` appears available on Wayland.
#[cfg(target_os = "linux")]
fn probe_wayland_global_shortcuts_portal() -> &'static str {
    let has_dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if !has_dbus {
        return "unavailable";
    }
    let portal_dirs = [
        "/usr/share/xdg-desktop-portal/portals",
        "/usr/local/share/xdg-desktop-portal/portals",
    ];
    for dir in portal_dirs {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if let Ok(contents) = std::fs::read_to_string(entry.path()) {
                    if contents.contains("org.freedesktop.impl.portal.GlobalShortcuts") {
                        return "available";
                    }
                }
            }
        }
    }
    "unavailable"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_capabilities_probe_populates_valid_defaults() {
        let caps = probe_platform_capabilities();
        assert!(!caps.os.is_empty());
        assert_eq!(caps.cli_trigger_command, "btype --toggle");
        assert!(
            caps.default_clipboard_restore_delay_ms == 120
                || caps.default_clipboard_restore_delay_ms == 180
        );
        assert!(!caps.available_injector_tiers.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unix_cli_socket_protocol_responds_under_50ms() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::{UnixListener, UnixStream};

        let sock_path =
            std::env::temp_dir().join(format!("vtot-test-{}.sock", uuid::Uuid::now_v7()));
        let listener = UnixListener::bind(&sock_path).expect("bind test unix socket");

        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                reader.read_line(&mut line).expect("read command");
                assert_eq!(line.trim(), "toggle");
                stream.write_all(b"ok\n").expect("write reply");
                stream.flush().expect("flush reply");
            }
        });

        let t0 = Instant::now();
        let mut client = UnixStream::connect(&sock_path).expect("connect client");
        client.write_all(b"toggle\n").expect("send toggle");
        client.flush().expect("flush");
        let mut reply = String::new();
        BufReader::new(client)
            .read_line(&mut reply)
            .expect("read ok");
        let elapsed = t0.elapsed();

        assert_eq!(reply.trim(), "ok");
        assert!(
            elapsed < Duration::from_millis(50),
            "CLI socket IPC too slow: {elapsed:?}"
        );

        let _ = server.join();
        let _ = std::fs::remove_file(&sock_path);
    }
}
