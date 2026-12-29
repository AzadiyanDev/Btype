use crate::injector::clipboard::{
    conditional_restore_with_clipboard, content_hash, has_binary_or_file_drop_mime,
    snapshot_with_clipboard, write_text_with_clipboard, ClipboardGuardError, ClipboardSnapshot,
};
use crate::injector::linux_ibus;
use crate::injector::{
    is_terminal_class_or_exe, resolve_settle_delay_ms, DisplayServer, InjectionMode,
    InjectionNotice, InjectionNoticeKind, InjectionRequest,
};
use std::cell::RefCell;
use std::thread;
use std::time::{Duration, Instant};

thread_local! {
    /// Persistent X11 clipboard owner kept alive on Thread 4 (`vtot-injector-worker`) so
    /// dropping a local `arboard::Clipboard` never destroys the X11 selection before paste
    /// or immediately after restoring the user's prior clipboard.
    static X11_CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

fn with_persistent_clipboard<T>(
    f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, ClipboardGuardError>,
) -> Result<T, ClipboardGuardError> {
    X11_CLIPBOARD.with(|slot| {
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
                "failed to initialize persistent X11 clipboard".into(),
            )),
        }
    })
}
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};
use x11rb::protocol::xtest::ConnectionExt as XTestExt;
use x11rb::rust_connection::RustConnection;

const KEYSYM_CONTROL_L: u32 = 0xffe3;
const KEYSYM_CONTROL_R: u32 = 0xffe4;
const KEYSYM_SHIFT_L: u32 = 0xffe1;
const KEYSYM_SHIFT_R: u32 = 0xffe2;
const KEYSYM_ALT_L: u32 = 0xffe9;
const KEYSYM_ALT_R: u32 = 0xffea;
const KEYSYM_SUPER_L: u32 = 0xffeb;
const KEYSYM_SUPER_R: u32 = 0xffec;
const KEYSYM_V_LOWER: u32 = 0x0076;
const KEYSYM_V_UPPER: u32 = 0x0056;

const KEY_PRESS_EVENT: u8 = 2;
const KEY_RELEASE_EVENT: u8 = 3;

/// Executes Persian/ZWNJ-safe X11 text injection via pure-Rust `x11rb` + Clipboard-Swap + XTest.
pub fn inject(req: &InjectionRequest) -> Option<InjectionNotice> {
    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        // Fallback to plain clipboard copy if X11 connection is unavailable
        let _ = with_persistent_clipboard(|cb| write_text_with_clipboard(cb, &req.text));
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardOnly,
            message: "X11 connection unavailable — text copied, press Ctrl+V.".into(),
        });
    };

    let root = conn.setup().roots[screen_num].root;

    // Inspect active window to avoid self-injection and detect terminal emulators.
    let active_win = query_active_window(&conn, root);
    if let Some(win) = active_win {
        if let Some(pid) = query_window_pid(&conn, win) {
            if pid == std::process::id() {
                return None;
            }
        }
    }

    // Zero-clipboard Auto-Type path via IBus when available (full Persian + ZWNJ + English).
    if req.mode == InjectionMode::AutoType && linux_ibus::is_available() {
        wait_for_modifiers_released(&conn, Duration::from_millis(120));
        if linux_ibus::commit_text(&req.text) {
            return None;
        }
    }

    let is_terminal = req.force_terminal_paste
        || active_win
            .map(|w| query_wm_class(&conn, w))
            .unwrap_or_default()
            .iter()
            .any(|cls| is_terminal_class_or_exe(cls));

    // Step 1: Binary/file-drop protection + text snapshot.
    if x11_clipboard_has_binary_or_file_drop(&conn) {
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::ClipboardPreservedBinary,
            message: "Preserved file/image on clipboard instead of overwriting it.".into(),
        });
    }
    let previous_text = match with_persistent_clipboard(snapshot_with_clipboard) {
        Ok(prev) => prev,
        Err(ClipboardGuardError::BinaryOrFileDropPresent) => {
            return Some(InjectionNotice {
                kind: InjectionNoticeKind::ClipboardPreservedBinary,
                message: "Preserved binary/image data on clipboard without overwriting it.".into(),
            });
        }
        Err(_) => None,
    };

    // Step 2: Write payload via persistent clipboard handle so X11 selection stays owned!
    if let Err(err) = with_persistent_clipboard(|cb| write_text_with_clipboard(cb, &req.text)) {
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardOnly,
            message: format!("Clipboard write failed on X11: {err:?}"),
        });
    }
    let snapshot = ClipboardSnapshot {
        previous_text,
        payload_hash: content_hash(&req.text),
    };

    // Step 3: Wait up to 150 ms for hotkey modifiers to release + re-verify focus != self.
    wait_for_modifiers_released(&conn, Duration::from_millis(150));
    if let Some(win) = query_active_window(&conn, root) {
        if query_window_pid(&conn, win) == Some(std::process::id()) {
            let _ = with_persistent_clipboard(|cb| {
                conditional_restore_with_clipboard(cb, &snapshot);
                Ok(())
            });
            return None;
        }
    }

    // Fire XTest paste chord (`Ctrl+Shift+V` in terminals, `Ctrl+V` elsewhere).
    if send_xtest_paste(&conn, is_terminal).is_err() {
        // Keep dictated text on clipboard (do NOT restore) so user can press Ctrl+V.
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::WaylandClipboardOnly,
            message: "XTest input denied — text copied to clipboard, press Ctrl+V.".into(),
        });
    }

    // Step 4: Settle delay so Electron/browser apps read clipboard before restore.
    let settle_ms = resolve_settle_delay_ms(req.clipboard_restore_delay_ms, DisplayServer::X11);
    thread::sleep(Duration::from_millis(settle_ms));

    // Step 5: Conditional hash-checked restore using persistent owner.
    let _ = with_persistent_clipboard(|cb| {
        conditional_restore_with_clipboard(cb, &snapshot);
        Ok(())
    });
    None
}

fn query_active_window(conn: &RustConnection, root: Window) -> Option<Window> {
    let atom = conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let reply = conn
        .get_property(false, root, atom, AtomEnum::WINDOW, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let win = reply.value32()?.next().filter(|&w| w != 0);
    win
}

fn query_window_pid(conn: &RustConnection, win: Window) -> Option<u32> {
    let atom = conn
        .intern_atom(false, b"_NET_WM_PID")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let reply = conn
        .get_property(false, win, atom, AtomEnum::CARDINAL, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let pid = reply.value32()?.next();
    pid
}

fn query_wm_class(conn: &RustConnection, win: Window) -> Vec<String> {
    let Ok(cookie) = conn.get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
    else {
        return Vec::new();
    };
    let Ok(reply) = cookie.reply() else {
        return Vec::new();
    };
    reply
        .value
        .split(|&b| b == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).to_string())
        .collect()
}

fn x11_clipboard_has_binary_or_file_drop(conn: &RustConnection) -> bool {
    // Check if clipboard selection owner advertises text/uri-list or gnome-copied-files.
    // Using a lightweight owner check + arboard image probe avoids hanging on broken X11 owners.
    let Ok(Ok(clipboard_atom)) = conn.intern_atom(false, b"CLIPBOARD").map(|c| c.reply()) else {
        return false;
    };
    let Ok(Ok(owner_reply)) = conn
        .get_selection_owner(clipboard_atom.atom)
        .map(|c| c.reply())
    else {
        return false;
    };
    if owner_reply.owner == 0 {
        return false;
    }

    // Best-effort probe using `xclip -o -selection clipboard -t TARGETS` if installed (non-blocking).
    if let Ok(output) = std::process::Command::new("xclip")
        .args(["-o", "-selection", "clipboard", "-t", "TARGETS"])
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mimes: Vec<&str> = stdout.lines().collect();
            return has_binary_or_file_drop_mime(&mimes);
        }
    }
    false
}

fn find_keycode(conn: &RustConnection, target_keysyms: &[u32]) -> Option<u8> {
    let setup = conn.setup();
    let min_kc = setup.min_keycode;
    let count = setup.max_keycode.saturating_sub(min_kc) + 1;
    let reply = conn
        .get_keyboard_mapping(min_kc, count)
        .ok()?
        .reply()
        .ok()?;
    let per_kc = reply.keysyms_per_keycode as usize;
    if per_kc == 0 {
        return None;
    }
    for (idx, chunk) in reply.keysyms.chunks(per_kc).enumerate() {
        if chunk.iter().any(|ks| target_keysyms.contains(ks)) {
            return Some(min_kc.saturating_add(idx as u8));
        }
    }
    None
}

fn wait_for_modifiers_released(conn: &RustConnection, timeout: Duration) {
    let modifier_keycodes: Vec<u8> = [
        KEYSYM_ALT_L,
        KEYSYM_ALT_R,
        KEYSYM_CONTROL_L,
        KEYSYM_CONTROL_R,
        KEYSYM_SUPER_L,
        KEYSYM_SUPER_R,
        KEYSYM_SHIFT_L,
        KEYSYM_SHIFT_R,
    ]
    .iter()
    .filter_map(|&ks| find_keycode(conn, &[ks]))
    .collect();

    if modifier_keycodes.is_empty() {
        return;
    }

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let Ok(Ok(keymap)) = conn.query_keymap().map(|c| c.reply()) else {
            break;
        };
        let any_down = modifier_keycodes.iter().any(|&kc| {
            let byte_idx = (kc / 8) as usize;
            let bit_mask = 1u8 << (kc % 8);
            keymap
                .keys
                .get(byte_idx)
                .is_some_and(|&b| (b & bit_mask) != 0)
        });
        if !any_down {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn send_xtest_paste(conn: &RustConnection, terminal_paste: bool) -> Result<(), ()> {
    // Verify XTest extension is available
    conn.xtest_get_version(2, 2)
        .map_err(|_| ())?
        .reply()
        .map_err(|_| ())?;

    let ctrl = find_keycode(conn, &[KEYSYM_CONTROL_L, KEYSYM_CONTROL_R]).ok_or(())?;
    let shift = find_keycode(conn, &[KEYSYM_SHIFT_L, KEYSYM_SHIFT_R]).ok_or(())?;
    let key_v = find_keycode(conn, &[KEYSYM_V_LOWER, KEYSYM_V_UPPER]).ok_or(())?;

    conn.xtest_fake_input(KEY_PRESS_EVENT, ctrl, 0, x11rb::NONE, 0, 0, 0)
        .map_err(|_| ())?;
    if terminal_paste {
        conn.xtest_fake_input(KEY_PRESS_EVENT, shift, 0, x11rb::NONE, 0, 0, 0)
            .map_err(|_| ())?;
    }
    conn.xtest_fake_input(KEY_PRESS_EVENT, key_v, 0, x11rb::NONE, 0, 0, 0)
        .map_err(|_| ())?;
    conn.xtest_fake_input(KEY_RELEASE_EVENT, key_v, 0, x11rb::NONE, 0, 0, 0)
        .map_err(|_| ())?;
    if terminal_paste {
        conn.xtest_fake_input(KEY_RELEASE_EVENT, shift, 0, x11rb::NONE, 0, 0, 0)
            .map_err(|_| ())?;
    }
    conn.xtest_fake_input(KEY_RELEASE_EVENT, ctrl, 0, x11rb::NONE, 0, 0, 0)
        .map_err(|_| ())?;

    conn.flush().map_err(|_| ())?;
    Ok(())
}
