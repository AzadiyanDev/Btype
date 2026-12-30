use crate::injector::clipboard::{
    clear_arboard, content_hash, has_binary_or_file_drop_mime, should_restore_clipboard,
    snapshot_arboard_text, snapshot_with_clipboard, write_text_arboard, write_text_with_clipboard,
    ClipboardGuardError,
};
use crate::injector::linux_ibus;
use crate::injector::{
    is_terminal_class_or_exe, resolve_settle_delay_ms, DisplayServer, InjectionMode,
    InjectionNotice, InjectionNoticeKind, InjectionRequest,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::env;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, Window, WindowClass};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// 5-tier Wayland injection capability ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaylandInjectorTier {
    /// Tier 1: `wtype` (`zwp_virtual_keyboard_v1`, native UTF-8 Persian + ZWNJ).
    Wtype,
    /// Tier 1b (GNOME/IBus): Direct `IBus.Engine.commit_text()` — 0 clipboard touches, full Unicode.
    Ibus,
    /// Tier 2: Clipboard-Swap (`arboard`/`wl-copy`) + `ydotool key` paste chord (NEVER `ydotool type`).
    YdotoolClipboard,
    /// Tier 3: `libei` / `RemoteDesktop` portal available (clipboard fallback until user portal consent).
    PortalRemoteDesktop,
    /// Tier 4: Clipboard-only graceful degradation with toast notification.
    ClipboardOnly,
}

impl WaylandInjectorTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Wtype => "wayland_wtype",
            Self::Ibus => "wayland_ibus",
            Self::YdotoolClipboard => "wayland_ydotool_clipboard",
            Self::PortalRemoteDesktop => "wayland_portal",
            Self::ClipboardOnly => "wayland_clipboard_only",
        }
    }
}

static HAS_WTYPE: OnceLock<bool> = OnceLock::new();
static HAS_YDOTOOL: OnceLock<bool> = OnceLock::new();
static HAS_WL_COPY: OnceLock<bool> = OnceLock::new();
static HAS_WL_PASTE: OnceLock<bool> = OnceLock::new();
static HAS_XCLIP: OnceLock<bool> = OnceLock::new();
static HAS_HYPRCTL: OnceLock<bool> = OnceLock::new();
static HAS_SWAYMSG: OnceLock<bool> = OnceLock::new();

/// Checks whether a binary exists and is executable on `$PATH` without spawning a subprocess.
/// Results for hot-path binaries are cached via `OnceLock<bool>` (zero per-chunk `$PATH` walks).
pub fn command_exists(binary: &str) -> bool {
    match binary {
        "wtype" => *HAS_WTYPE.get_or_init(|| probe_command_exists("wtype")),
        "ydotool" => *HAS_YDOTOOL.get_or_init(|| probe_command_exists("ydotool")),
        "wl-copy" => *HAS_WL_COPY.get_or_init(|| probe_command_exists("wl-copy")),
        "wl-paste" => *HAS_WL_PASTE.get_or_init(|| probe_command_exists("wl-paste")),
        "xclip" => *HAS_XCLIP.get_or_init(|| probe_command_exists("xclip")),
        "hyprctl" => *HAS_HYPRCTL.get_or_init(|| probe_command_exists("hyprctl")),
        "swaymsg" => *HAS_SWAYMSG.get_or_init(|| probe_command_exists("swaymsg")),
        other => probe_command_exists(other),
    }
}

fn probe_command_exists(binary: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if is_executable_file(&candidate) {
            return true;
        }
    }
    false
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

pub fn is_gnome_wayland() -> bool {
    env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.to_ascii_lowercase().contains("gnome"))
        .unwrap_or(false)
}

/// Probes the highest-capability Wayland injection tier available on the host.
pub fn probe_wayland_tier() -> WaylandInjectorTier {
    // GNOME Mutter does not implement `zwp_virtual_keyboard_v1`, so skip wtype there.
    if !is_gnome_wayland() && command_exists("wtype") {
        return WaylandInjectorTier::Wtype;
    }
    if linux_ibus::is_available() {
        return WaylandInjectorTier::Ibus;
    }
    if command_exists("ydotool") {
        return WaylandInjectorTier::YdotoolClipboard;
    }
    if Path::new("/usr/share/xdg-desktop-portal/portals").exists()
        && env::var("DBUS_SESSION_BUS_ADDRESS")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    {
        // Note: PortalRemoteDesktop still degrades cleanly to clipboard copy when ungranted.
        return WaylandInjectorTier::ClipboardOnly;
    }
    WaylandInjectorTier::ClipboardOnly
}

#[derive(Debug, Clone, Default)]
struct WaylandActiveWindow {
    class_name: Option<String>,
    pid: Option<u32>,
}

/// Queries compositor active window class & PID on Hyprland (`hyprctl`) or Sway (`swaymsg`),
/// cached once per dictation session on Thread 4.
fn query_active_window_cached() -> Option<WaylandActiveWindow> {
    SESSION_ACTIVE_WINDOW.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
        let queried = query_active_window_uncached();
        *guard = Some(queried.clone());
        queried
    })
}

fn query_active_window_uncached() -> Option<WaylandActiveWindow> {
    if env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
        && command_exists("hyprctl")
    {
        if let Ok(out) = Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
        {
            if out.status.success() {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    let class_name = val
                        .get("class")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| val.get("initialClass").and_then(|v| v.as_str()))
                        .map(str::to_string);
                    let pid = val.get("pid").and_then(|v| v.as_u64()).map(|p| p as u32);
                    return Some(WaylandActiveWindow { class_name, pid });
                }
            }
        }
    }

    if env::var("SWAYSOCK").map(|v| !v.is_empty()).unwrap_or(false) && command_exists("swaymsg") {
        if let Ok(out) = Command::new("swaymsg").args(["-t", "get_tree"]).output() {
            if out.status.success() {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    if let Some(focused) = find_focused_sway_node(&val) {
                        let class_name = focused
                            .get("app_id")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                focused
                                    .get("window_properties")
                                    .and_then(|wp| wp.get("class"))
                                    .and_then(|v| v.as_str())
                            })
                            .map(str::to_string);
                        let pid = focused
                            .get("pid")
                            .and_then(|v| v.as_u64())
                            .map(|p| p as u32);
                        return Some(WaylandActiveWindow { class_name, pid });
                    }
                }
            }
        }
    }

    None
}

fn find_focused_sway_node(node: &serde_json::Value) -> Option<&serde_json::Value> {
    if node.get("focused").and_then(|v| v.as_bool()) == Some(true) {
        return Some(node);
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(arr) = node.get(key).and_then(|v| v.as_array()) {
            for child in arr {
                if let Some(found) = find_focused_sway_node(child) {
                    return Some(found);
                }
            }
        }
    }
    None
}

struct WaylandSessionClipboard {
    previous: PreviousSelection,
    last_payload_hash: [u8; 32],
    restore_delay_ms: Option<u32>,
}

struct DeferredPttPaste {
    text: String,
    is_terminal: bool,
    clipboard_restore_delay_ms: Option<u32>,
}

struct XWaylandTargetsClient {
    conn: RustConnection,
    win: Window,
    atom_clipboard: u32,
    atom_targets: u32,
    atom_prop: u32,
    atom_names: HashMap<u32, String>,
}

impl XWaylandTargetsClient {
    fn connect() -> Option<Self> {
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen_num)?.root;
        let c_clip = conn.intern_atom(false, b"CLIPBOARD").ok()?;
        let c_targets = conn.intern_atom(false, b"TARGETS").ok()?;
        let c_prop = conn.intern_atom(false, b"BTYPE_TARGETS_PROP").ok()?;
        let atom_clipboard = c_clip.reply().ok()?.atom;
        let atom_targets = c_targets.reply().ok()?.atom;
        let atom_prop = c_prop.reply().ok()?.atom;
        let win = conn.generate_id().ok()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new(),
        )
        .ok()?;
        conn.flush().ok()?;
        Some(Self {
            conn,
            win,
            atom_clipboard,
            atom_targets,
            atom_prop,
            atom_names: HashMap::new(),
        })
    }

    fn query_targets(&mut self) -> Result<String, ()> {
        let owner = self
            .conn
            .get_selection_owner(self.atom_clipboard)
            .map_err(|_| ())?
            .reply()
            .map_err(|_| ())?
            .owner;
        if owner == x11rb::NONE {
            return Ok(String::new());
        }

        // Drain any stale queued events before requesting a fresh TARGETS conversion.
        while let Ok(Some(_)) = self.conn.poll_for_event() {}

        let _ = self.conn.delete_property(self.win, self.atom_prop);
        self.conn
            .convert_selection(
                self.win,
                self.atom_clipboard,
                self.atom_targets,
                self.atom_prop,
                x11rb::CURRENT_TIME,
            )
            .map_err(|_| ())?;
        self.conn.flush().map_err(|_| ())?;

        let deadline = Instant::now() + Duration::from_millis(80);
        let fd = self.conn.stream().as_raw_fd();
        loop {
            while let Some(event) = self.conn.poll_for_event().map_err(|_| ())? {
                if let Event::SelectionNotify(ev) = event {
                    if ev.requestor == self.win && ev.selection == self.atom_clipboard {
                        if ev.property == x11rb::NONE {
                            return Ok(String::new());
                        }
                        let reply = self
                            .conn
                            .get_property(true, self.win, self.atom_prop, AtomEnum::ATOM, 0, 256)
                            .map_err(|_| ())?
                            .reply()
                            .map_err(|_| ())?;
                        let Some(atoms) = reply.value32() else {
                            return Ok(String::new());
                        };
                        let mut out = Vec::new();
                        for atom in atoms {
                            if atom == 0 {
                                continue;
                            }
                            let name = if let Some(cached) = self.atom_names.get(&atom) {
                                cached.clone()
                            } else if let Some(r) = self
                                .conn
                                .get_atom_name(atom)
                                .ok()
                                .and_then(|c| c.reply().ok())
                            {
                                let s = String::from_utf8_lossy(&r.name).into_owned();
                                self.atom_names.insert(atom, s.clone());
                                s
                            } else {
                                continue;
                            };
                            if !matches!(
                                name.as_str(),
                                "TARGETS" | "TIMESTAMP" | "MULTIPLE" | "SAVE_TARGETS"
                            ) {
                                out.push(name);
                            }
                        }
                        return Ok(out.join("\n"));
                    }
                }
            }

            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(String::new());
            };
            let timeout_ms = remaining.as_millis().clamp(1, 80) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` points to a single initialized `libc::pollfd` on the stack.
            let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if rc < 0 || (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return Err(());
            }
            if rc == 0 {
                return Ok(String::new());
            }
        }
    }
}

thread_local! {
    /// Persistent XWayland clipboard owner so `arboard`'s `.exclude_from_history()`
    /// (`x-kde-passwordManagerHint = "secret"`) remains owned until paste completes.
    static XWAYLAND_CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    /// Persistent XWayland `x11rb` connection for zero-fork `TARGETS` MIME probing.
    static XWAYLAND_TARGETS: RefCell<Option<XWaylandTargetsClient>> = const { RefCell::new(None) };
    /// Cached compositor active window queried at most once per dictation session.
    static SESSION_ACTIVE_WINDOW: RefCell<Option<Option<WaylandActiveWindow>>> = const { RefCell::new(None) };
    /// Tracks whether the one-time non-PTT `wtype` modifier-settle sleep has already occurred.
    static WTYPE_SETTLED_THIS_SESSION: Cell<bool> = const { Cell::new(false) };
    /// Session-scoped Tier-2 clipboard snapshot (captured once, restored once at session end).
    static SESSION_CLIPBOARD: RefCell<Option<WaylandSessionClipboard>> = const { RefCell::new(None) };
    /// Coalesced Tier-2 buffer deferred while Push-to-Talk modifier (Right Alt) is physically held.
    static DEFERRED_PTT_PASTE: RefCell<Option<DeferredPttPaste>> = const { RefCell::new(None) };
}

/// Resets per-session Wayland caches and ensures any previous session clipboard is restored.
pub fn begin_session() {
    SESSION_ACTIVE_WINDOW.with(|s| *s.borrow_mut() = None);
    WTYPE_SETTLED_THIS_SESSION.with(|s| s.set(false));
    DEFERRED_PTT_PASTE.with(|s| *s.borrow_mut() = None);
    let _ = restore_session_clipboard_if_any();
}

/// Flushes any PTT-deferred Tier-2 text in one atomic paste after Right Alt releases,
/// then performs the single session-end conditional clipboard restore.
pub fn end_session() -> Option<InjectionNotice> {
    SESSION_ACTIVE_WINDOW.with(|s| *s.borrow_mut() = None);
    WTYPE_SETTLED_THIS_SESSION.with(|s| s.set(false));

    let deferred = DEFERRED_PTT_PASTE.with(|s| s.borrow_mut().take());
    let mut notice = None;

    if let Some(buf) = deferred {
        if !buf.text.is_empty() {
            // Brief settle so the physical PTT key release clears compositor modifier state.
            thread::sleep(Duration::from_millis(20));
            if let Err(outcome) = inject_via_clipboard_and_ydotool_session(
                &buf.text,
                buf.is_terminal,
                buf.clipboard_restore_delay_ms,
                true,
            ) {
                notice = Some(outcome_to_notice(outcome));
            }
        }
    }

    if let Some(restore_notice) = restore_session_clipboard_if_any() {
        if notice.is_none() {
            notice = Some(restore_notice);
        }
    }
    notice
}

/// Discards any PTT-deferred buffer on cancellation/shutdown and restores the session clipboard.
pub fn cancel_session() {
    SESSION_ACTIVE_WINDOW.with(|s| *s.borrow_mut() = None);
    WTYPE_SETTLED_THIS_SESSION.with(|s| s.set(false));
    DEFERRED_PTT_PASTE.with(|s| *s.borrow_mut() = None);
    let _ = restore_session_clipboard_if_any();
}

/// Executes Wayland injection along the 5-tier ladder:
/// - Tier 1: `wtype` (native UTF-8 Persian+ZWNJ, `AutoType` mode only on wlroots)
/// - Tier 1b: Direct IBus `commit_text()` (0 clipboard touches, session-pinned on GNOME/IBus)
/// - Tier 2: Session-scoped Clipboard-Swap (`arboard`/`wl-copy`) + `ydotool key --key-delay 0`
///   (deferred & coalesced while PTT modifier is held so Right Alt never corrupts `Ctrl+V`)
/// - Tier 3/4: Portal / Clipboard-Only graceful fallback with user diagnostic notice.
pub fn inject(req: &InjectionRequest) -> Option<InjectionNotice> {
    let active = query_active_window_cached();
    if let Some(win) = &active {
        if win.pid == Some(std::process::id()) {
            // Never self-inject into Btype Studio / Overlay
            return None;
        }
    }

    let is_terminal = req.force_terminal_paste
        || active
            .as_ref()
            .and_then(|w| w.class_name.as_deref())
            .is_some_and(is_terminal_class_or_exe);

    // Tier 1: `wtype` for Auto-Type mode on wlroots compositors (0 clipboard touches)
    if req.mode == InjectionMode::AutoType
        && !is_gnome_wayland()
        && !req.text.contains('\n')
        && command_exists("wtype")
    {
        // Only pause once on the first chunk of a non-PTT session; 0 ms during live streaming.
        if !WTYPE_SETTLED_THIS_SESSION.with(|s| s.replace(true))
            && !crate::hotkeys::is_ptt_modifier_held()
        {
            thread::sleep(Duration::from_millis(40));
        }
        if run_wtype(&req.text) {
            return None;
        }
    }

    // Tier 1b: Direct IBus `commit_text()` for Auto-Type mode on GNOME/IBus Wayland.
    // Commits arbitrary Persian, ZWNJ (\u200C), English, and punctuation with ZERO clipboard writes.
    if req.mode == InjectionMode::AutoType
        && linux_ibus::is_available()
        && linux_ibus::commit_text(&req.text)
    {
        return None;
    }

    // Tier 2: Session-scoped Clipboard-Swap + `ydotool key` paste (NEVER `ydotool type` for Persian!)
    if command_exists("ydotool") {
        // When Push-to-Talk (Right Alt) is physically held, firing `ydotool key Ctrl+V` produces
        // `Ctrl+Alt+V` in the target app and drops words. Also keep appending into an existing
        // deferred PTT buffer so final `session.finish()` words emitted right after Right Alt
        // release never paste ahead of earlier deferred chunks (preserving strict FIFO order).
        let defer_to_ptt_buf = crate::hotkeys::is_ptt_modifier_held()
            || DEFERRED_PTT_PASTE.with(|slot| slot.borrow().is_some());
        if defer_to_ptt_buf {
            DEFERRED_PTT_PASTE.with(|slot| {
                let mut guard = slot.borrow_mut();
                match guard.as_mut() {
                    Some(buf) => {
                        buf.text.push_str(&req.text);
                        buf.is_terminal |= is_terminal;
                        if req.clipboard_restore_delay_ms.is_some() {
                            buf.clipboard_restore_delay_ms = req.clipboard_restore_delay_ms;
                        }
                    }
                    None => {
                        *guard = Some(DeferredPttPaste {
                            text: req.text.clone(),
                            is_terminal,
                            clipboard_restore_delay_ms: req.clipboard_restore_delay_ms,
                        });
                    }
                }
            });
            return None;
        }

        return match inject_via_clipboard_and_ydotool_session(
            &req.text,
            is_terminal,
            req.clipboard_restore_delay_ms,
            false,
        ) {
            Ok(()) => None,
            Err(outcome) => Some(outcome_to_notice(outcome)),
        };
    }

    // The clipboard-only fallback must respect the same guard as the paste path.
    if wayland_clipboard_has_binary_or_file_drop()
        || matches!(
            wayland_read_clipboard(),
            Err(ClipboardGuardError::BinaryOrFileDropPresent)
        )
    {
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::ClipboardPreservedBinary,
            message: "Preserved file/image on clipboard instead of overwriting it.".into(),
        });
    }
    if wayland_write_clipboard(&req.text).is_ok() {
        Some(InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardOnly,
            message: "Copied to clipboard — press Ctrl+V to paste.".into(),
        })
    } else if is_gnome_wayland() {
        Some(InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardBlocked,
            message:
                "GNOME Wayland blocked unfocused clipboard write — copy from Btype or install ydotool."
                    .into(),
        })
    } else {
        Some(InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardOnly,
            message: "Unable to write Wayland clipboard — text remains saved in Btype.".into(),
        })
    }
}

fn outcome_to_notice(outcome: YdotoolOutcome) -> InjectionNotice {
    match outcome {
        YdotoolOutcome::BinaryPreserved => InjectionNotice {
            kind: InjectionNoticeKind::ClipboardPreservedBinary,
            message: "Preserved file/image on clipboard instead of overwriting it.".into(),
        },
        YdotoolOutcome::ImageRestoreFailed => InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardBlocked,
            message: "Could not restore the clipboard image.".into(),
        },
        YdotoolOutcome::ClipboardBlockedGnome => InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardBlocked,
            message: "GNOME Wayland blocked background clipboard write — copy from Btype.".into(),
        },
        YdotoolOutcome::PasteFailedCopied => InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardOnly,
            message: "Copied to clipboard (ydotoold unavailable) — press Ctrl+V to paste.".into(),
        },
    }
}

fn run_wtype(text: &str) -> bool {
    Command::new("wtype")
        .arg("--")
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// Keep an explicit socket or the user's session daemon in preference to
// the system ydotoold deployment used by Fedora. Never trust arbitrary /tmp files.
fn ydotool_command() -> Command {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let mut cmd = Command::new("ydotool");
    let system = Path::new("/tmp/.ydotool_socket");
    let user_socket = env::var_os("XDG_RUNTIME_DIR")
        .is_some_and(|dir| Path::new(&dir).join(".ydotool_socket").exists());
    if env::var_os("YDOTOOL_SOCKET").is_none()
        && !user_socket
        && system
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket() && m.uid() == 0)
    {
        cmd.env("YDOTOOL_SOCKET", system);
    }
    cmd
}

enum PreviousSelection {
    Text(Option<String>),
    Image(String, Vec<u8>),
}

fn restorable_image(types: &[&str]) -> bool {
    matches!(types, ["image/png" | "image/jpeg" | "image/webp"])
}

// wl-paste / wl-copy briefly take keyboard focus on GNOME Wayland.
// XWayland shares the compositor selection via persistent arboard + x11rb without focus steals.
fn use_x_selection() -> bool {
    is_gnome_wayland()
        && env::var_os("DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
}

fn selection_reader(mime: &str) -> Option<Command> {
    if use_x_selection() {
        if !command_exists("xclip") {
            return None;
        }
        let mut cmd = Command::new("xclip");
        cmd.args(["-selection", "clipboard", "-o", "-target", mime]);
        Some(cmd)
    } else if command_exists("wl-paste") {
        let mut cmd = Command::new("wl-paste");
        cmd.args(["--no-newline", "--type", mime]);
        Some(cmd)
    } else {
        None
    }
}

fn can_restore_image() -> bool {
    if use_x_selection() {
        command_exists("xclip")
    } else {
        command_exists("wl-copy")
    }
}

fn snapshot_selection() -> Result<PreviousSelection, YdotoolOutcome> {
    let offered = wayland_types();
    let types: Vec<_> = offered.lines().collect();
    if restorable_image(&types) && can_restore_image() {
        // Only swap a single, exactly restorable format. Cap memory and never
        // truncate, convert, or write clipboard images to disk.
        const LIMIT: u64 = 32 * 1024 * 1024;
        let mut child = selection_reader(types[0])
            .ok_or(YdotoolOutcome::BinaryPreserved)?
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| YdotoolOutcome::BinaryPreserved)?;
        let mut bytes = Vec::new();
        let read = child
            .stdout
            .take()
            .ok_or(YdotoolOutcome::BinaryPreserved)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes);
        if !child.wait().is_ok_and(|s| s.success())
            || read.is_err()
            || bytes.is_empty()
            || bytes.len() as u64 > LIMIT
            || wayland_types() != offered
        {
            return Err(YdotoolOutcome::BinaryPreserved);
        }
        return Ok(PreviousSelection::Image(types[0].to_owned(), bytes));
    }
    if protected_selection(&types) {
        return Err(YdotoolOutcome::BinaryPreserved);
    }
    wayland_read_clipboard()
        .map(PreviousSelection::Text)
        .map_err(|e| match e {
            ClipboardGuardError::BinaryOrFileDropPresent => YdotoolOutcome::BinaryPreserved,
            _ => YdotoolOutcome::ClipboardBlockedGnome,
        })
}

enum YdotoolOutcome {
    ImageRestoreFailed,
    BinaryPreserved,
    ClipboardBlockedGnome,
    PasteFailedCopied,
}

fn inject_via_clipboard_and_ydotool_session(
    text: &str,
    is_terminal: bool,
    restore_delay_ms: Option<u32>,
    is_final_flush: bool,
) -> Result<(), YdotoolOutcome> {
    let fast = use_x_selection();

    // Check whether we already hold a valid session-scoped snapshot.
    let mut need_snapshot = true;
    SESSION_CLIPBOARD.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some(sess) = guard.as_mut() {
            let current = wayland_read_clipboard_text_only();
            if should_restore_clipboard(current.as_deref(), &sess.last_payload_hash) {
                if restore_delay_ms.is_some() {
                    sess.restore_delay_ms = restore_delay_ms;
                }
                need_snapshot = false;
            } else {
                // User manually copied something new mid-session; drop stale snapshot and
                // re-snapshot so we preserve their new clipboard content safely.
                *guard = None;
            }
        }
    });

    let mut fresh_previous = None;
    if need_snapshot {
        if !fast && !is_final_flush {
            thread::sleep(Duration::from_millis(45));
        }
        fresh_previous = Some(snapshot_selection()?);
    }

    // Step 2: Publish and verify the short-lived selection.
    wayland_write_clipboard(text).map_err(|_| YdotoolOutcome::ClipboardBlockedGnome)?;
    if fast {
        thread::sleep(Duration::from_millis(18));
    }
    let payload_hash = content_hash(text);
    if !should_restore_clipboard(wayland_read_clipboard_text_only().as_deref(), &payload_hash) {
        // Never send Ctrl+V for an unrelated selection.
        return Err(YdotoolOutcome::ClipboardBlockedGnome);
    }

    // Commit session clipboard state before emitting paste.
    let is_image_session = SESSION_CLIPBOARD.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some(prev) = fresh_previous {
            let is_img = matches!(prev, PreviousSelection::Image(..));
            *guard = Some(WaylandSessionClipboard {
                previous: prev,
                last_payload_hash: payload_hash,
                restore_delay_ms,
            });
            is_img
        } else if let Some(sess) = guard.as_mut() {
            sess.last_payload_hash = payload_hash;
            if restore_delay_ms.is_some() {
                sess.restore_delay_ms = restore_delay_ms;
            }
            matches!(sess.previous, PreviousSelection::Image(..))
        } else {
            false
        }
    });

    if !fast {
        // Non-XWayland wl-paste needs time to return focus on GNOME.
        thread::sleep(Duration::from_millis(if is_gnome_wayland() {
            335
        } else {
            90
        }));
    }

    // `--key-delay 0` removes ydotool's default 12 ms inter-event sleep (saves 48–72 ms/paste).
    let keys: &[&str] = if is_terminal {
        &[
            "key",
            "--key-delay",
            "0",
            "29:1",
            "42:1",
            "47:1",
            "47:0",
            "42:0",
            "29:0",
        ]
    } else {
        &["key", "--key-delay", "0", "29:1", "47:1", "47:0", "29:0"]
    };

    let pasted = ydotool_command()
        .args(keys)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !pasted {
        if is_image_session {
            if restore_session_clipboard_if_any().is_some() {
                return Err(YdotoolOutcome::ImageRestoreFailed);
            }
            return Err(YdotoolOutcome::BinaryPreserved);
        }
        // Leave text on clipboard so user can paste manually; do not overwrite it at session end.
        SESSION_CLIPBOARD.with(|slot| *slot.borrow_mut() = None);
        return Err(YdotoolOutcome::PasteFailedCopied);
    }

    // Brief inter-paste settle during active streaming; full settle + restore runs once in `end_session`.
    if !is_final_flush {
        thread::sleep(Duration::from_millis(35));
    }
    Ok(())
}

fn restore_session_clipboard_if_any() -> Option<InjectionNotice> {
    let sess = SESSION_CLIPBOARD.with(|slot| slot.borrow_mut().take())?;
    let settle_ms = resolve_settle_delay_ms(sess.restore_delay_ms, DisplayServer::Wayland);
    thread::sleep(Duration::from_millis(settle_ms));

    let current = wayland_read_clipboard_text_only();
    if should_restore_clipboard(current.as_deref(), &sess.last_payload_hash)
        && !wayland_clipboard_has_binary_or_file_drop()
    {
        match sess.previous {
            PreviousSelection::Text(Some(prev)) => {
                let _ = wayland_write_clipboard(&prev);
            }
            PreviousSelection::Text(None) => wayland_clear_clipboard(),
            PreviousSelection::Image(mime, bytes) => {
                if !wl_copy(&mime, &bytes).unwrap_or(false) {
                    return Some(outcome_to_notice(YdotoolOutcome::ImageRestoreFailed));
                }
            }
        }
    }
    None
}

fn protected_selection(types: &[&str]) -> bool {
    has_binary_or_file_drop_mime(types) || types.iter().any(|t| t.starts_with("image/"))
}

fn wayland_clipboard_has_binary_or_file_drop() -> bool {
    protected_selection(&wayland_types().lines().collect::<Vec<_>>())
}

fn query_xwayland_targets() -> Option<String> {
    XWAYLAND_TARGETS.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            *guard = XWaylandTargetsClient::connect();
        }
        let client = guard.as_mut()?;
        match client.query_targets() {
            Ok(types) => Some(types),
            Err(()) => {
                *guard = None;
                None
            }
        }
    })
}

fn filter_x11_targets(raw: &str) -> String {
    raw.lines()
        .filter(|t| !matches!(*t, "TARGETS" | "TIMESTAMP" | "MULTIPLE" | "SAVE_TARGETS"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wayland_types() -> String {
    if use_x_selection() {
        if let Some(types) = query_xwayland_targets() {
            return types;
        }
        if command_exists("xclip") {
            if let Ok(out) = Command::new("xclip")
                .args(["-selection", "clipboard", "-o", "-target", "TARGETS"])
                .output()
            {
                if out.status.success() {
                    return filter_x11_targets(&String::from_utf8_lossy(&out.stdout));
                }
            }
        }
        // NEVER fall through to `wl-paste` on GNOME XWayland (steals keyboard focus).
        return String::new();
    }
    if !command_exists("wl-paste") {
        return String::new();
    }
    Command::new("wl-paste")
        .arg("--list-types")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

fn with_xwayland_clipboard<T>(
    f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, ClipboardGuardError>,
) -> Result<T, ClipboardGuardError> {
    XWAYLAND_CLIPBOARD.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            *guard = Some(
                arboard::Clipboard::new()
                    .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?,
            );
        }
        match guard.as_mut() {
            Some(cb) => f(cb),
            None => Err(ClipboardGuardError::AccessFailed(
                "xwayland clipboard unavailable".into(),
            )),
        }
    })
}

fn wayland_read_clipboard() -> Result<Option<String>, ClipboardGuardError> {
    if use_x_selection() {
        return with_xwayland_clipboard(snapshot_with_clipboard);
    }
    if command_exists("wl-paste") {
        if let Ok(out) = Command::new("wl-paste")
            .args(["--no-newline", "--type", "text/plain;charset=utf-8"])
            .output()
        {
            if out.status.success() {
                return Ok(Some(String::from_utf8_lossy(&out.stdout).to_string()));
            }
        }
    }
    snapshot_arboard_text()
}

/// Lightweight text-only read used to verify our own payload hash without re-probing binary formats.
fn wayland_read_clipboard_text_only() -> Option<String> {
    if use_x_selection() {
        return with_xwayland_clipboard(|cb| Ok(cb.get_text().ok()))
            .ok()
            .flatten();
    }
    wayland_read_clipboard().ok().flatten()
}

fn wayland_write_clipboard(text: &str) -> Result<(), ClipboardGuardError> {
    // On GNOME + XWayland, stay strictly on persistent `arboard` (`x-kde-passwordManagerHint`)
    // and never fall through to `wl-copy` (which creates a focus-stealing Wayland surface).
    if use_x_selection() {
        return with_xwayland_clipboard(|cb| write_text_with_clipboard(cb, text));
    }
    if command_exists("wl-copy") && wl_copy("text/plain;charset=utf-8", text.as_bytes())? {
        return Ok(());
    }
    write_text_arboard(text)
}

fn wl_copy(mime: &str, data: &[u8]) -> Result<bool, ClipboardGuardError> {
    let mut cmd = if use_x_selection() {
        let mut x = Command::new("xclip");
        x.args(["-selection", "clipboard", "-target", mime, "-i"]);
        x
    } else {
        let mut wl = Command::new("wl-copy");
        wl.args(["--type", mime]);
        wl
    };
    let mut child = cmd
        .env("CLIPBOARD_STATE", "sensitive")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(data)
            .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?;
    }
    let status = child
        .wait()
        .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?;
    Ok(status.success())
}

fn wayland_clear_clipboard() {
    if use_x_selection() {
        let _ = with_xwayland_clipboard(|cb| {
            cb.clear()
                .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))
        });
        return;
    }
    if command_exists("wl-copy") {
        let _ = Command::new("wl-copy")
            .arg("--clear")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        let _ = clear_arboard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_single_losslessly_restorable_images_can_be_swapped() {
        for mime in ["image/png", "image/jpeg", "image/webp"] {
            assert!(restorable_image(&[mime]));
            assert!(protected_selection(&[mime]));
        }
        for types in [
            &["image/png", "text/uri-list"][..],
            &["image/png", "text/plain"],
            &["image/svg+xml"],
            &["text/uri-list", "text/plain"],
        ] {
            assert!(!restorable_image(types));
            assert!(protected_selection(types));
        }
        assert!(!protected_selection(&["text/plain;charset=utf-8"]));
    }
}
