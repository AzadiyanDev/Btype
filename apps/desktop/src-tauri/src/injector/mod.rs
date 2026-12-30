pub mod clipboard;
#[cfg(target_os = "linux")]
pub mod linux_ibus;
#[cfg(target_os = "linux")]
pub mod linux_wayland;
#[cfg(target_os = "linux")]
pub mod linux_x11;
#[cfg(target_os = "windows")]
pub mod windows;

use crossbeam_channel::{bounded, Sender};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

/// User-selectable OS text injection strategy.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum InjectionMode {
    #[default]
    AutoType,
    ClipboardSafe,
    OverlayOnly,
}

/// Canonical diagnostic notice categories emitted on `vtot://injection-notice`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InjectionNoticeKind {
    UipiBlocked,
    WaylandClipboardOnly,
    WaylandClipboardBlocked,
    ClipboardPreservedBinary,
    DivergenceInfo,
}

/// Payload emitted over `vtot://injection-notice`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InjectionNotice {
    pub kind: InjectionNoticeKind,
    pub message: String,
}

/// Single sequential injection job routed to Thread 4 (`vtot-injector-worker`).
#[derive(Debug, Clone)]
pub struct InjectionRequest {
    pub text: String,
    pub mode: InjectionMode,
    pub force_terminal_paste: bool,
    pub clipboard_restore_delay_ms: Option<u32>,
}

/// Active Linux display session type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayServer {
    Windows,
    X11,
    Wayland,
    Unknown,
}

impl DisplayServer {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::X11 => "x11",
            Self::Wayland => "wayland",
            Self::Unknown => "unknown",
        }
    }
}

/// Detects the current OS display server (`windows`, `wayland`, `x11`, or `unknown`).
pub fn detect_display_server() -> DisplayServer {
    #[cfg(target_os = "windows")]
    {
        DisplayServer::Windows
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var("XDG_SESSION_TYPE")
            .map(|s| s.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
            || std::env::var("WAYLAND_DISPLAY")
                .map(|s| !s.is_empty())
                .unwrap_or(false)
        {
            return DisplayServer::Wayland;
        }
        if std::env::var("XDG_SESSION_TYPE")
            .map(|s| s.eq_ignore_ascii_case("x11"))
            .unwrap_or(false)
            || std::env::var("DISPLAY")
                .map(|s| !s.is_empty())
                .unwrap_or(false)
        {
            return DisplayServer::X11;
        }
        DisplayServer::Unknown
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        DisplayServer::Unknown
    }
}

/// Returns platform-default settle delay (`180 ms` on Wayland, `120 ms` on Windows/X11)
/// or clamps an explicit user override to `60..=400 ms`.
pub fn resolve_settle_delay_ms(override_ms: Option<u32>, server: DisplayServer) -> u64 {
    match override_ms {
        Some(ms) => ms.clamp(60, 400) as u64,
        None => match server {
            DisplayServer::Wayland => 180,
            _ => 120,
        },
    }
}

/// Matches known terminal emulator executables (Windows) and `WM_CLASS` / `app_id` (Linux).
pub fn is_terminal_class_or_exe(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    // Extract basename if a full path was provided
    let base = lower.rsplit(['/', '\\']).next().unwrap_or(lower.as_str());

    const TERMINALS: &[&str] = &[
        // Windows terminals
        "windowsterminal.exe",
        "wt.exe",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "alacritty.exe",
        "wezterm-gui.exe",
        "wezterm.exe",
        "kitty.exe",
        "mintty.exe",
        "conemu.exe",
        "conemu64.exe",
        "hyper.exe",
        "tabby.exe",
        "rio.exe",
        // Linux X11 / Wayland terminals
        "alacritty",
        "kitty",
        "wezterm",
        "wezterm-gui",
        "org.wezfurlong.wezterm",
        "foot",
        "footclient",
        "ghostty",
        "com.mitchellh.ghostty",
        "gnome-terminal",
        "gnome-terminal-server",
        "org.gnome.terminal",
        "kgx",
        "org.gnome.console",
        "ptyxis",
        "org.gnome.ptyxis",
        "konsole",
        "org.kde.konsole",
        "xfce4-terminal",
        "tilix",
        "terminator",
        "urxvt",
        "rxvt",
        "xterm",
        "uxterm",
        "st",
        "st-256color",
        "sakura",
        "lxterminal",
        "mate-terminal",
        "guake",
        "yakuake",
        "tilda",
        "rio",
        "warp",
        "warp-terminal",
        "dev.warp.warp",
        "contour",
        "blackbox",
        "com.raggesilver.blackbox",
        "hyper",
        "tabby",
    ];

    TERMINALS.contains(&base)
}

/// Returns the human-readable active injector tier identifier for `PlatformCapabilitiesDto`.
pub fn active_injector_id() -> &'static str {
    match detect_display_server() {
        DisplayServer::Windows => "win32_sendinput",
        DisplayServer::X11 => {
            #[cfg(target_os = "linux")]
            {
                if linux_ibus::is_available() {
                    "x11_ibus"
                } else {
                    "x11_clipboard_xtest"
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                "x11_clipboard_xtest"
            }
        }
        DisplayServer::Wayland => {
            #[cfg(target_os = "linux")]
            {
                linux_wayland::probe_wayland_tier().as_str()
            }
            #[cfg(not(target_os = "linux"))]
            {
                "wayland_clipboard_only"
            }
        }
        DisplayServer::Unknown => "clipboard_only",
    }
}

pub type NoticeCallback = Arc<dyn Fn(InjectionNotice) + Send + Sync>;

enum WorkerCmd {
    BeginDictation,
    Inject(InjectionRequest),
    EndDictation,
    CancelDictation,
    Shutdown,
}

/// Pre-warms platform injector helpers on Thread 4 startup (zero word-1 cold-start stall).
pub fn warmup() {
    #[cfg(target_os = "linux")]
    linux_ibus::warmup();
}

fn begin_platform_session() {
    #[cfg(target_os = "linux")]
    {
        linux_ibus::begin_session();
        match detect_display_server() {
            DisplayServer::Wayland => linux_wayland::begin_session(),
            DisplayServer::X11 => linux_x11::begin_session(),
            _ => {}
        }
    }
    #[cfg(target_os = "windows")]
    {
        windows::begin_session();
    }
}

fn end_platform_session() -> Option<InjectionNotice> {
    #[cfg(target_os = "linux")]
    {
        linux_ibus::end_session();
        match detect_display_server() {
            DisplayServer::Wayland => linux_wayland::end_session(),
            DisplayServer::X11 => {
                linux_x11::end_session();
                None
            }
            _ => None,
        }
    }
    #[cfg(target_os = "windows")]
    {
        windows::end_session();
        None
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

fn cancel_platform_session() {
    #[cfg(target_os = "linux")]
    {
        linux_ibus::end_session();
        match detect_display_server() {
            DisplayServer::Wayland => linux_wayland::cancel_session(),
            DisplayServer::X11 => linux_x11::end_session(),
            _ => {}
        }
    }
    #[cfg(target_os = "windows")]
    {
        windows::end_session();
    }
}

fn shutdown_platform_session() {
    #[cfg(target_os = "linux")]
    {
        match detect_display_server() {
            DisplayServer::Wayland => linux_wayland::cancel_session(),
            DisplayServer::X11 => linux_x11::end_session(),
            _ => {}
        }
        linux_ibus::shutdown();
    }
    #[cfg(target_os = "windows")]
    {
        windows::end_session();
    }
}

/// Dedicated Thread 4 sequential actor guaranteeing streaming deltas never race or corrupt the clipboard.
pub struct InjectorWorker {
    tx: Sender<WorkerCmd>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl InjectorWorker {
    pub fn spawn(on_notice: NoticeCallback) -> Self {
        Self::spawn_inner(execute_injection, on_notice, true)
    }

    #[cfg(test)]
    fn spawn_with_handler<F>(handler: F, on_notice: NoticeCallback) -> Self
    where
        F: Fn(&InjectionRequest) -> Option<InjectionNotice> + Send + 'static,
    {
        Self::spawn_inner(handler, on_notice, false)
    }

    fn spawn_inner<F>(handler: F, on_notice: NoticeCallback, platform_hooks: bool) -> Self
    where
        F: Fn(&InjectionRequest) -> Option<InjectionNotice> + Send + 'static,
    {
        let (tx, rx) = bounded::<WorkerCmd>(256);
        let handle = thread::Builder::new()
            .name("vtot-injector-worker".into())
            .spawn(move || {
                if platform_hooks {
                    warmup();
                }

                let mut binary_reported = false;
                let mut peeked: Option<WorkerCmd> = None;

                let emit_notice = |notice: InjectionNotice, reported: &mut bool| {
                    if notice.kind == InjectionNoticeKind::ClipboardPreservedBinary {
                        if *reported {
                            return;
                        }
                        *reported = true;
                    }
                    on_notice(notice);
                };

                loop {
                    let cmd = match peeked.take() {
                        Some(c) => c,
                        None => match rx.recv() {
                            Ok(c) => c,
                            Err(_) => break,
                        },
                    };

                    match cmd {
                        WorkerCmd::BeginDictation => {
                            binary_reported = false;
                            if platform_hooks {
                                begin_platform_session();
                            }
                        }
                        WorkerCmd::Inject(mut req) => {
                            // Coalesce consecutive immediately-queued compatible deltas into one
                            // atomic injection, preserving any non-matching or control command.
                            loop {
                                match rx.try_recv() {
                                    Ok(WorkerCmd::Inject(next))
                                        if next.mode == req.mode
                                            && next.force_terminal_paste
                                                == req.force_terminal_paste =>
                                    {
                                        req.text.push_str(&next.text);
                                        req.clipboard_restore_delay_ms =
                                            next.clipboard_restore_delay_ms;
                                    }
                                    Ok(other) => {
                                        peeked = Some(other);
                                        break;
                                    }
                                    Err(_) => break,
                                }
                            }

                            if let Some(notice) = handler(&req) {
                                emit_notice(notice, &mut binary_reported);
                            }
                        }
                        WorkerCmd::EndDictation => {
                            if platform_hooks {
                                if let Some(notice) = end_platform_session() {
                                    emit_notice(notice, &mut binary_reported);
                                }
                            }
                        }
                        WorkerCmd::CancelDictation => {
                            if platform_hooks {
                                cancel_platform_session();
                            }
                        }
                        WorkerCmd::Shutdown => {
                            if platform_hooks {
                                shutdown_platform_session();
                            }
                            break;
                        }
                    }
                }
            })
            .expect("failed to spawn vtot-injector-worker");

        Self {
            tx,
            handle: Mutex::new(Some(handle)),
        }
    }

    /// Serializes session startup, IBus pre-warming, and notice reset behind any prior deltas.
    pub fn begin_dictation(&self) {
        let _ = self.tx.send(WorkerCmd::BeginDictation);
    }

    /// Restores transient IBus/clipboard state and flushes any deferred PTT paste strictly after
    /// all queued deltas finish (never silently dropped).
    pub fn end_dictation(&self) {
        let _ = self.tx.send(WorkerCmd::EndDictation);
    }

    /// Discards any deferred PTT paste and restores transient IBus/clipboard state on cancel.
    pub fn cancel_dictation(&self) {
        let _ = self.tx.send(WorkerCmd::CancelDictation);
    }

    /// Enqueues a text delta for sequential OS injection.
    pub fn enqueue(&self, req: InjectionRequest) {
        if req.mode == InjectionMode::OverlayOnly || req.text.is_empty() {
            return;
        }
        let _ = self.tx.try_send(WorkerCmd::Inject(req));
    }

    /// Drains any pending injection/clipboard-restore and joins Thread 4 cleanly.
    pub fn shutdown(&self) {
        let _ = self.tx.send(WorkerCmd::Shutdown);
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for InjectorWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Executes a single injection request synchronously on Thread 4.
pub fn execute_injection(req: &InjectionRequest) -> Option<InjectionNotice> {
    if req.mode == InjectionMode::OverlayOnly || req.text.is_empty() {
        return None;
    }

    #[cfg(target_os = "windows")]
    {
        windows::inject(req)
    }

    #[cfg(target_os = "linux")]
    {
        match detect_display_server() {
            DisplayServer::Wayland => linux_wayland::inject(req),
            DisplayServer::X11 => linux_x11::inject(req),
            _ => {
                // Unknown display session: best-effort clipboard copy
                if clipboard::write_text_arboard(&req.text).is_ok() {
                    Some(InjectionNotice {
                        kind: InjectionNoticeKind::WaylandClipboardOnly,
                        message: "Copied to clipboard — press Ctrl+V to paste.".into(),
                    })
                } else {
                    None
                }
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        if clipboard::write_text_arboard(&req.text).is_ok() {
            Some(InjectionNotice {
                kind: InjectionNoticeKind::WaylandClipboardOnly,
                message: "Copied to clipboard — press Ctrl+V to paste.".into(),
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn terminal_detection_covers_windows_and_linux_emulators() {
        assert!(is_terminal_class_or_exe("WindowsTerminal.exe"));
        assert!(is_terminal_class_or_exe(r"C:\Windows\System32\cmd.exe"));
        assert!(is_terminal_class_or_exe("pwsh.exe"));
        assert!(is_terminal_class_or_exe("alacritty"));
        assert!(is_terminal_class_or_exe("com.mitchellh.ghostty"));
        assert!(is_terminal_class_or_exe("org.wezfurlong.wezterm"));
        assert!(is_terminal_class_or_exe("gnome-terminal-server"));
        assert!(is_terminal_class_or_exe("konsole"));
        assert!(is_terminal_class_or_exe("kitty"));
        assert!(is_terminal_class_or_exe("foot"));

        assert!(!is_terminal_class_or_exe("firefox"));
        assert!(!is_terminal_class_or_exe("code"));
        assert!(!is_terminal_class_or_exe("chrome.exe"));
        assert!(!is_terminal_class_or_exe("notepad.exe"));
        assert!(!is_terminal_class_or_exe(""));
    }

    #[test]
    fn settle_delay_uses_platform_defaults_and_clamps_override() {
        assert_eq!(resolve_settle_delay_ms(None, DisplayServer::Windows), 120);
        assert_eq!(resolve_settle_delay_ms(None, DisplayServer::X11), 120);
        assert_eq!(resolve_settle_delay_ms(None, DisplayServer::Wayland), 180);
        assert_eq!(
            resolve_settle_delay_ms(Some(20), DisplayServer::Wayland),
            60
        );
        assert_eq!(resolve_settle_delay_ms(Some(999), DisplayServer::X11), 400);
        assert_eq!(
            resolve_settle_delay_ms(Some(250), DisplayServer::Windows),
            250
        );
    }

    #[test]
    fn binary_warning_is_once_per_session_without_suppressing_other_notices() {
        use InjectionNoticeKind::{ClipboardPreservedBinary, WaylandClipboardOnly};
        let (tx, rx) = crossbeam_channel::unbounded();
        let (ack_tx, ack_rx) = crossbeam_channel::unbounded();
        let worker = InjectorWorker::spawn_with_handler(
            move |req| {
                let kind = if req.text == "image" {
                    ClipboardPreservedBinary
                } else {
                    WaylandClipboardOnly
                };
                let _ = ack_tx.send(());
                Some(InjectionNotice {
                    kind,
                    message: String::new(),
                })
            },
            Arc::new(move |notice| tx.send(notice.kind).unwrap()),
        );
        for _ in 0..2 {
            worker.begin_dictation();
            for text in ["image", "image", "text", "image"] {
                worker.enqueue(InjectionRequest {
                    text: text.into(),
                    mode: InjectionMode::ClipboardSafe,
                    force_terminal_paste: false,
                    clipboard_restore_delay_ms: None,
                });
                ack_rx.recv().unwrap();
            }
        }
        worker.shutdown();
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                ClipboardPreservedBinary,
                WaylandClipboardOnly,
                ClipboardPreservedBinary,
                WaylandClipboardOnly
            ]
        );
    }

    #[test]
    fn injector_worker_preserves_strict_fifo_order() {
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let log_clone = Arc::clone(&log);
        let (ack_tx, ack_rx) = crossbeam_channel::unbounded();

        let worker = InjectorWorker::spawn_with_handler(
            move |req| {
                log_clone.lock().unwrap().push(req.text.clone());
                let _ = ack_tx.send(());
                None
            },
            Arc::new(|_| {}),
        );

        for token in ["سلام", "من", "می‌خواهم", "WebGL2"] {
            worker.enqueue(InjectionRequest {
                text: token.to_string(),
                mode: InjectionMode::AutoType,
                force_terminal_paste: false,
                clipboard_restore_delay_ms: None,
            });
            ack_rx.recv().unwrap();
        }
        // OverlayOnly must be skipped
        worker.enqueue(InjectionRequest {
            text: "ignored".to_string(),
            mode: InjectionMode::OverlayOnly,
            force_terminal_paste: false,
            clipboard_restore_delay_ms: None,
        });

        worker.shutdown();
        let captured = log.lock().unwrap().clone();
        assert_eq!(captured, vec!["سلام", "من", "می‌خواهم", "WebGL2"]);
    }

    #[test]
    fn injector_worker_coalesces_backlogged_compatible_deltas() {
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let log_clone = Arc::clone(&log);
        let (started_tx, started_rx) = crossbeam_channel::bounded(1);
        let (release_tx, release_rx) = crossbeam_channel::bounded(1);

        let worker = InjectorWorker::spawn_with_handler(
            move |req| {
                if req.text == "first " {
                    let _ = started_tx.send(());
                    let _ = release_rx.recv();
                }
                log_clone.lock().unwrap().push(req.text.clone());
                None
            },
            Arc::new(|_| {}),
        );

        worker.enqueue(InjectionRequest {
            text: "first ".into(),
            mode: InjectionMode::AutoType,
            force_terminal_paste: false,
            clipboard_restore_delay_ms: None,
        });
        started_rx.recv().unwrap();

        for part in ["سلام ", "دنیا ", "خوبی"] {
            worker.enqueue(InjectionRequest {
                text: part.into(),
                mode: InjectionMode::AutoType,
                force_terminal_paste: false,
                clipboard_restore_delay_ms: None,
            });
        }
        worker.enqueue(InjectionRequest {
            text: "separate".into(),
            mode: InjectionMode::ClipboardSafe,
            force_terminal_paste: false,
            clipboard_restore_delay_ms: None,
        });
        worker.end_dictation();
        release_tx.send(()).unwrap();
        worker.shutdown();

        let captured = log.lock().unwrap().clone();
        assert_eq!(captured, vec!["first ", "سلام دنیا خوبی", "separate"]);
    }
}
