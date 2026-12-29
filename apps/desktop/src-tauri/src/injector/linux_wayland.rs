use crate::injector::clipboard::{
    clear_arboard, content_hash, has_binary_or_file_drop_mime, should_restore_clipboard,
    snapshot_arboard_text, write_text_arboard, write_text_with_clipboard, ClipboardGuardError,
};
use crate::injector::linux_ibus;
use crate::injector::{
    is_terminal_class_or_exe, resolve_settle_delay_ms, DisplayServer, InjectionMode,
    InjectionNotice, InjectionNoticeKind, InjectionRequest,
};
use std::cell::RefCell;
use std::env;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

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

/// Checks whether a binary exists and is executable on `$PATH` without spawning a subprocess.
pub fn command_exists(binary: &str) -> bool {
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

#[derive(Debug, Default)]
struct WaylandActiveWindow {
    class_name: Option<String>,
    pid: Option<u32>,
}

/// Queries compositor active window class & PID on Hyprland (`hyprctl`) or Sway (`swaymsg`).
fn query_active_window() -> Option<WaylandActiveWindow> {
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

/// Executes Wayland injection along the 4-tier ladder:
/// 1. `wtype` (native UTF-8 Persian+ZWNJ, `AutoType` mode only)
/// 2. Clipboard-Swap (`wl-copy`/`arboard`) + `ydotool key` (`Ctrl+V` / `Ctrl+Shift+V`)
/// 3. Portal / 4. Clipboard-Only graceful fallback with user diagnostic notice.
pub fn inject(req: &InjectionRequest) -> Option<InjectionNotice> {
    let active = query_active_window();
    if let Some(win) = &active {
        if win.pid == Some(std::process::id()) {
            // Never self-inject into VtoT Studio / Overlay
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
        // Brief guard so hotkey modifiers finish releasing
        thread::sleep(Duration::from_millis(40));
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

    // Tier 2: 5-step Clipboard-Swap + `ydotool key` paste (NEVER `ydotool type` for Persian!)
    if command_exists("ydotool") {
        match inject_via_clipboard_and_ydotool(req, is_terminal) {
            Ok(()) => return None,
            Err(YdotoolOutcome::BinaryPreserved) => {
                return Some(InjectionNotice {
                    kind: InjectionNoticeKind::ClipboardPreservedBinary,
                    message: "Preserved file/image on clipboard instead of overwriting it.".into(),
                });
            }
            Err(YdotoolOutcome::ImageRestoreFailed) => {
                return Some(InjectionNotice {
                    kind: InjectionNoticeKind::WaylandClipboardBlocked,
                    message: "Could not restore the clipboard image.".into(),
                });
            }
            Err(YdotoolOutcome::ClipboardBlockedGnome) => {
                return Some(InjectionNotice {
                    kind: InjectionNoticeKind::WaylandClipboardBlocked,
                    message:
                        "GNOME Wayland blocked background clipboard write — copy from Btype."
                            .into(),
                });
            }
            Err(YdotoolOutcome::PasteFailedCopied) => {
                return Some(InjectionNotice {
                    kind: InjectionNoticeKind::WaylandClipboardOnly,
                    message: "Copied to clipboard (ydotoold unavailable) — press Ctrl+V to paste."
                        .into(),
                });
            }
        }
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
            message: "Unable to write Wayland clipboard — text remains saved in Btype."
                .into(),
        })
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

// wl-paste briefly takes keyboard focus on GNOME. XWayland shares the
// compositor selection without opening a helper surface for each word.
fn use_x_selection() -> bool {
    is_gnome_wayland() && env::var_os("DISPLAY").is_some() && command_exists("xclip")
}

fn selection_reader(mime: &str) -> Command {
    if use_x_selection() {
        let mut cmd = Command::new("xclip");
        cmd.args(["-selection", "clipboard", "-o", "-target", mime]);
        cmd
    } else {
        let mut cmd = Command::new("wl-paste");
        cmd.args(["--no-newline", "--type", mime]);
        cmd
    }
}

fn snapshot_selection() -> Result<PreviousSelection, YdotoolOutcome> {
    let offered = wayland_types();
    let types: Vec<_> = offered.lines().collect();
    if restorable_image(&types) && command_exists("wl-copy") {
        // Only swap a single, exactly restorable format. Cap memory and never
        // truncate, convert, or write clipboard images to disk.
        const LIMIT: u64 = 32 * 1024 * 1024;
        let mut child = selection_reader(types[0])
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

fn inject_via_clipboard_and_ydotool(
    req: &InjectionRequest,
    is_terminal: bool,
) -> Result<(), YdotoolOutcome> {
    let fast = use_x_selection();
    if !fast {
        thread::sleep(Duration::from_millis(45));
    }
    let previous = snapshot_selection()?;

    // Step 2: Publish and verify the short-lived selection.
    wayland_write_clipboard(&req.text).map_err(|_| YdotoolOutcome::ClipboardBlockedGnome)?;
    if fast {
        thread::sleep(Duration::from_millis(35));
    }
    let payload_hash = content_hash(&req.text);
    if !should_restore_clipboard(
        wayland_read_clipboard().ok().flatten().as_deref(),
        &payload_hash,
    ) {
        // Never send Ctrl+V for an unrelated selection.
        return Err(YdotoolOutcome::ClipboardBlockedGnome);
    }

    if !fast {
        // GNOME needs time to return focus after wl-paste.
        thread::sleep(Duration::from_millis(if is_gnome_wayland() {
            335
        } else {
            90
        }));
    }
    let keys: &[&str] = if is_terminal {
        &["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"]
    } else {
        &["key", "29:1", "47:1", "47:0", "29:0"]
    };

    let pasted = ydotool_command()
        .args(keys)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !pasted && !matches!(previous, PreviousSelection::Image(..)) {
        // Leave text on clipboard so user can paste manually
        return Err(YdotoolOutcome::PasteFailedCopied);
    }

    // Step 4: Target-app settle delay (180 ms Wayland default or 60..=400 ms override).
    let settle_ms = resolve_settle_delay_ms(req.clipboard_restore_delay_ms, DisplayServer::Wayland);
    thread::sleep(Duration::from_millis(settle_ms));

    // Step 5: Conditional hash-checked restore.
    let current = wayland_read_clipboard().ok().flatten();
    if should_restore_clipboard(current.as_deref(), &payload_hash)
        && !wayland_clipboard_has_binary_or_file_drop()
    {
        match previous {
            PreviousSelection::Text(Some(prev)) => {
                let _ = wayland_write_clipboard(&prev);
            }
            PreviousSelection::Text(None) => wayland_clear_clipboard(),
            PreviousSelection::Image(mime, bytes) => {
                if !wl_copy(&mime, &bytes).unwrap_or(false) {
                    return Err(YdotoolOutcome::ImageRestoreFailed);
                }
            }
        }
    }

    if !pasted {
        return Err(YdotoolOutcome::BinaryPreserved);
    }
    Ok(())
}

fn protected_selection(types: &[&str]) -> bool {
    has_binary_or_file_drop_mime(types) || types.iter().any(|t| t.starts_with("image/"))
}

fn wayland_clipboard_has_binary_or_file_drop() -> bool {
    protected_selection(&wayland_types().lines().collect::<Vec<_>>())
}

fn wayland_types() -> String {
    if use_x_selection() {
        if let Ok(out) = selection_reader("TARGETS").output() {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter(|t| {
                        !matches!(*t, "TARGETS" | "TIMESTAMP" | "MULTIPLE" | "SAVE_TARGETS")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
    }
    Command::new("wl-paste")
        .arg("--list-types")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

fn wayland_read_clipboard() -> Result<Option<String>, ClipboardGuardError> {
    if command_exists("wl-paste") {
        if let Ok(out) = selection_reader("text/plain;charset=utf-8").output() {
            if out.status.success() {
                return Ok(Some(String::from_utf8_lossy(&out.stdout).to_string()));
            }
        }
    }
    snapshot_arboard_text()
}

thread_local! {
    /// Persistent XWayland clipboard owner so `arboard`'s `.exclude_from_history()`
    /// (`x-kde-passwordManagerHint = "secret"`) remains owned until paste completes.
    static XWAYLAND_CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

fn write_xwayland_excluded(text: &str) -> Result<(), ClipboardGuardError> {
    XWAYLAND_CLIPBOARD.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            *guard = Some(
                arboard::Clipboard::new()
                    .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?,
            );
        }
        match guard.as_mut() {
            Some(cb) => write_text_with_clipboard(cb, text),
            None => Err(ClipboardGuardError::AccessFailed(
                "xwayland clipboard unavailable".into(),
            )),
        }
    })
}

fn wayland_write_clipboard(text: &str) -> Result<(), ClipboardGuardError> {
    // Prefer persistent XWayland `arboard` with `x-kde-passwordManagerHint` exclusion on GNOME
    // so history-aware clipboard managers (Klipper, CopyQ, GPaste, Pano) ignore temporary swaps.
    if use_x_selection() && write_xwayland_excluded(text).is_ok() {
        return Ok(());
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
