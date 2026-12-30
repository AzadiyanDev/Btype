use crate::injector::clipboard::{
    conditional_restore_with_clipboard, content_hash, has_binary_or_file_drop_mime,
    should_restore_clipboard, snapshot_with_clipboard, write_text_with_clipboard,
    ClipboardGuardError, ClipboardSnapshot,
};
use crate::injector::linux_ibus;
use crate::injector::{
    is_terminal_class_or_exe, resolve_settle_delay_ms, DisplayServer, InjectionMode,
    InjectionNotice, InjectionNoticeKind, InjectionRequest,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::thread;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, Window, WindowClass};
use x11rb::protocol::xtest::ConnectionExt as XTestExt;
use x11rb::protocol::Event;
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

struct X11SessionClipboard {
    previous_text: Option<String>,
    last_payload_hash: [u8; 32],
    restore_delay_ms: Option<u32>,
}

/// Persistent X11 connection with interned atoms and cached modifier/paste keycodes on Thread 4.
struct X11Session {
    conn: RustConnection,
    root: Window,
    atom_net_active_window: u32,
    atom_net_wm_pid: u32,
    atom_clipboard: u32,
    atom_targets: u32,
    atom_prop: u32,
    targets_win: Window,
    atom_names: HashMap<u32, String>,
    xtest_ok: bool,
    kc_ctrl: Option<u8>,
    kc_shift: Option<u8>,
    kc_v: Option<u8>,
    modifier_keycodes: Vec<u8>,
    alt_keycodes: Vec<u8>,
}

impl X11Session {
    fn connect() -> Option<Self> {
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen_num)?.root;

        // Pipeline all atom interning + XTest version + keyboard mapping in one flush.
        let c_active = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok()?;
        let c_pid = conn.intern_atom(false, b"_NET_WM_PID").ok()?;
        let c_clip = conn.intern_atom(false, b"CLIPBOARD").ok()?;
        let c_targets = conn.intern_atom(false, b"TARGETS").ok()?;
        let c_prop = conn.intern_atom(false, b"BTYPE_X11_TARGETS").ok()?;
        let c_xtest = conn.xtest_get_version(2, 2).ok();

        let setup = conn.setup();
        let min_kc = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(min_kc) + 1;
        let c_keymap = conn.get_keyboard_mapping(min_kc, count).ok();

        let atom_net_active_window = c_active.reply().ok()?.atom;
        let atom_net_wm_pid = c_pid.reply().ok()?.atom;
        let atom_clipboard = c_clip.reply().ok()?.atom;
        let atom_targets = c_targets.reply().ok()?.atom;
        let atom_prop = c_prop.reply().ok()?.atom;
        let xtest_ok = c_xtest.and_then(|c| c.reply().ok()).is_some();

        let targets_win = conn.generate_id().ok()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            targets_win,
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
        let _ = conn.flush();

        let mut kc_ctrl = None;
        let mut kc_shift = None;
        let mut kc_v = None;
        let mut modifier_keycodes = Vec::new();
        let mut alt_keycodes = Vec::new();

        if let Some(reply) = c_keymap.and_then(|c| c.reply().ok()) {
            let per_kc = reply.keysyms_per_keycode as usize;
            if per_kc > 0 {
                for (idx, chunk) in reply.keysyms.chunks(per_kc).enumerate() {
                    let kc = min_kc.saturating_add(idx as u8);
                    let mut is_mod = false;
                    let mut is_alt = false;
                    for &ks in chunk {
                        match ks {
                            KEYSYM_CONTROL_L | KEYSYM_CONTROL_R => {
                                if kc_ctrl.is_none() {
                                    kc_ctrl = Some(kc);
                                }
                                is_mod = true;
                            }
                            KEYSYM_SHIFT_L | KEYSYM_SHIFT_R => {
                                if kc_shift.is_none() {
                                    kc_shift = Some(kc);
                                }
                                is_mod = true;
                            }
                            KEYSYM_ALT_L | KEYSYM_ALT_R => {
                                is_mod = true;
                                is_alt = true;
                            }
                            KEYSYM_SUPER_L | KEYSYM_SUPER_R => {
                                is_mod = true;
                            }
                            KEYSYM_V_LOWER | KEYSYM_V_UPPER if kc_v.is_none() => {
                                kc_v = Some(kc);
                            }
                            _ => {}
                        }
                    }
                    if is_mod {
                        modifier_keycodes.push(kc);
                    }
                    if is_alt {
                        alt_keycodes.push(kc);
                    }
                }
            }
        }

        Some(Self {
            conn,
            root,
            atom_net_active_window,
            atom_net_wm_pid,
            atom_clipboard,
            atom_targets,
            atom_prop,
            targets_win,
            atom_names: HashMap::new(),
            xtest_ok,
            kc_ctrl,
            kc_shift,
            kc_v,
            modifier_keycodes,
            alt_keycodes,
        })
    }

    fn query_active_window(&self) -> Option<Window> {
        let reply = self
            .conn
            .get_property(
                false,
                self.root,
                self.atom_net_active_window,
                AtomEnum::WINDOW,
                0,
                1,
            )
            .ok()?
            .reply()
            .ok()?;
        let win = reply.value32()?.next().filter(|&w| w != 0);
        win
    }

    fn query_window_pid(&self, win: Window) -> Option<u32> {
        let reply = self
            .conn
            .get_property(false, win, self.atom_net_wm_pid, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let pid = reply.value32()?.next();
        pid
    }

    fn query_wm_class(&self, win: Window) -> Vec<String> {
        let Ok(cookie) =
            self.conn
                .get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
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

    fn clipboard_has_binary_or_file_drop(&mut self) -> bool {
        let Ok(Ok(owner_reply)) = self
            .conn
            .get_selection_owner(self.atom_clipboard)
            .map(|c| c.reply())
        else {
            return false;
        };
        if owner_reply.owner == x11rb::NONE {
            return false;
        }

        // Pure-Rust X11 TARGETS query (zero `xclip` subprocess).
        while let Ok(Some(_)) = self.conn.poll_for_event() {}
        let _ = self.conn.delete_property(self.targets_win, self.atom_prop);
        if self
            .conn
            .convert_selection(
                self.targets_win,
                self.atom_clipboard,
                self.atom_targets,
                self.atom_prop,
                x11rb::CURRENT_TIME,
            )
            .is_err()
            || self.conn.flush().is_err()
        {
            return false;
        }

        let deadline = Instant::now() + Duration::from_millis(80);
        let fd = self.conn.stream().as_raw_fd();
        loop {
            loop {
                let event = match self.conn.poll_for_event() {
                    Ok(Some(ev)) => ev,
                    Ok(None) => break,
                    Err(_) => return false,
                };
                if let Event::SelectionNotify(ev) = event {
                    if ev.requestor == self.targets_win && ev.selection == self.atom_clipboard {
                        if ev.property == x11rb::NONE {
                            return false;
                        }
                        let Ok(Ok(reply)) = self
                            .conn
                            .get_property(
                                true,
                                self.targets_win,
                                self.atom_prop,
                                AtomEnum::ATOM,
                                0,
                                256,
                            )
                            .map(|c| c.reply())
                        else {
                            return false;
                        };
                        let Some(atoms) = reply.value32() else {
                            return false;
                        };
                        let mut mimes = Vec::new();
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
                            mimes.push(name);
                        }
                        let refs: Vec<&str> = mimes.iter().map(String::as_str).collect();
                        return has_binary_or_file_drop_mime(&refs);
                    }
                }
            }

            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let timeout_ms = remaining.as_millis().clamp(1, 80) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` points to a single initialized `libc::pollfd` on the stack.
            let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if rc <= 0 || (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return false;
            }
        }
    }

    fn wait_for_modifiers_released(&self, timeout: Duration) {
        if self.modifier_keycodes.is_empty() {
            return;
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let Ok(Ok(keymap)) = self.conn.query_keymap().map(|c| c.reply()) else {
                break;
            };
            let any_down = self.modifier_keycodes.iter().any(|&kc| {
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

    fn send_xtest_paste(&self, terminal_paste: bool, release_held_alt: bool) -> Result<(), ()> {
        if !self.xtest_ok {
            return Err(());
        }
        let ctrl = self.kc_ctrl.ok_or(())?;
        let shift = self.kc_shift.ok_or(())?;
        let key_v = self.kc_v.ok_or(())?;

        if release_held_alt && !self.alt_keycodes.is_empty() {
            if let Ok(Ok(keymap)) = self.conn.query_keymap().map(|c| c.reply()) {
                for &alt_kc in &self.alt_keycodes {
                    let byte_idx = (alt_kc / 8) as usize;
                    let bit_mask = 1u8 << (alt_kc % 8);
                    if keymap
                        .keys
                        .get(byte_idx)
                        .is_some_and(|&b| (b & bit_mask) != 0)
                    {
                        self.conn
                            .xtest_fake_input(KEY_RELEASE_EVENT, alt_kc, 0, x11rb::NONE, 0, 0, 0)
                            .map_err(|_| ())?;
                    }
                }
            }
        }

        self.conn
            .xtest_fake_input(KEY_PRESS_EVENT, ctrl, 0, x11rb::NONE, 0, 0, 0)
            .map_err(|_| ())?;
        if terminal_paste {
            self.conn
                .xtest_fake_input(KEY_PRESS_EVENT, shift, 0, x11rb::NONE, 0, 0, 0)
                .map_err(|_| ())?;
        }
        self.conn
            .xtest_fake_input(KEY_PRESS_EVENT, key_v, 0, x11rb::NONE, 0, 0, 0)
            .map_err(|_| ())?;
        self.conn
            .xtest_fake_input(KEY_RELEASE_EVENT, key_v, 0, x11rb::NONE, 0, 0, 0)
            .map_err(|_| ())?;
        if terminal_paste {
            self.conn
                .xtest_fake_input(KEY_RELEASE_EVENT, shift, 0, x11rb::NONE, 0, 0, 0)
                .map_err(|_| ())?;
        }
        self.conn
            .xtest_fake_input(KEY_RELEASE_EVENT, ctrl, 0, x11rb::NONE, 0, 0, 0)
            .map_err(|_| ())?;

        self.conn.flush().map_err(|_| ())?;
        Ok(())
    }
}

thread_local! {
    /// Persistent X11 clipboard owner kept alive on Thread 4 (`vtot-injector-worker`) so
    /// dropping a local `arboard::Clipboard` never destroys the X11 selection before paste
    /// or immediately after restoring the user's prior clipboard.
    static X11_CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    /// Persistent X11 connection, interned atoms, and resolved keycodes on Thread 4.
    static X11_SESSION: RefCell<Option<X11Session>> = const { RefCell::new(None) };
    /// Session-scoped clipboard snapshot (captured once, restored once on `end_session`).
    static X11_SESSION_CLIPBOARD: RefCell<Option<X11SessionClipboard>> = const { RefCell::new(None) };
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

fn restore_x11_session_clipboard_if_any() {
    let Some(sess) = X11_SESSION_CLIPBOARD.with(|slot| slot.borrow_mut().take()) else {
        return;
    };
    let settle_ms = resolve_settle_delay_ms(sess.restore_delay_ms, DisplayServer::X11);
    thread::sleep(Duration::from_millis(settle_ms));
    let snapshot = ClipboardSnapshot {
        previous_text: sess.previous_text,
        payload_hash: sess.last_payload_hash,
    };
    let _ = with_persistent_clipboard(|cb| {
        conditional_restore_with_clipboard(cb, &snapshot);
        Ok(())
    });
}

/// Ensures any prior X11 session clipboard swap is cleanly restored before a new session starts.
pub fn begin_session() {
    restore_x11_session_clipboard_if_any();
}

/// Performs the single session-end settle delay and conditional clipboard restore on X11.
pub fn end_session() {
    restore_x11_session_clipboard_if_any();
}

/// Executes Persian/ZWNJ-safe X11 text injection via IBus direct typing or persistent `x11rb`
/// + session-scoped Clipboard-Swap + XTest (releasing held PTT Alt before `Ctrl+V`).
pub fn inject(req: &InjectionRequest) -> Option<InjectionNotice> {
    X11_SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            *guard = X11Session::connect();
        }
        let Some(session) = guard.as_mut() else {
            // Fallback to plain clipboard copy if X11 connection is unavailable
            let _ = with_persistent_clipboard(|cb| write_text_with_clipboard(cb, &req.text));
            return Some(InjectionNotice {
                kind: InjectionNoticeKind::WaylandClipboardOnly,
                message: "X11 connection unavailable — text copied, press Ctrl+V.".into(),
            });
        };

        // Inspect active window to avoid self-injection and detect terminal emulators.
        let active_win = session.query_active_window();
        if let Some(win) = active_win {
            if session.query_window_pid(win) == Some(std::process::id()) {
                return None;
            }
        }

        // Zero-clipboard Auto-Type path via IBus (zero modifier wait needed!).
        if req.mode == InjectionMode::AutoType
            && linux_ibus::is_available()
            && linux_ibus::commit_text(&req.text)
        {
            return None;
        }

        let is_terminal = req.force_terminal_paste
            || active_win
                .map(|w| session.query_wm_class(w))
                .unwrap_or_default()
                .iter()
                .any(|cls| is_terminal_class_or_exe(cls));

        // Step 1: Session-scoped binary/file-drop protection + text snapshot (once per session).
        let mut need_snapshot = true;
        X11_SESSION_CLIPBOARD.with(|clip_slot| {
            let mut clip_guard = clip_slot.borrow_mut();
            if let Some(sess) = clip_guard.as_mut() {
                let current = with_persistent_clipboard(|cb| Ok(cb.get_text().ok()))
                    .ok()
                    .flatten();
                if should_restore_clipboard(current.as_deref(), &sess.last_payload_hash) {
                    if req.clipboard_restore_delay_ms.is_some() {
                        sess.restore_delay_ms = req.clipboard_restore_delay_ms;
                    }
                    need_snapshot = false;
                } else {
                    *clip_guard = None;
                }
            }
        });

        let mut fresh_previous = None;
        if need_snapshot {
            if session.clipboard_has_binary_or_file_drop() {
                return Some(InjectionNotice {
                    kind: InjectionNoticeKind::ClipboardPreservedBinary,
                    message: "Preserved file/image on clipboard instead of overwriting it.".into(),
                });
            }
            let prev = match with_persistent_clipboard(snapshot_with_clipboard) {
                Ok(prev) => prev,
                Err(ClipboardGuardError::BinaryOrFileDropPresent) => {
                    return Some(InjectionNotice {
                        kind: InjectionNoticeKind::ClipboardPreservedBinary,
                        message: "Preserved binary/image data on clipboard without overwriting it."
                            .into(),
                    });
                }
                Err(_) => None,
            };
            fresh_previous = Some(prev);
        }

        // Step 2: Write payload via persistent clipboard handle so X11 selection stays owned.
        if let Err(err) = with_persistent_clipboard(|cb| write_text_with_clipboard(cb, &req.text)) {
            return Some(InjectionNotice {
                kind: InjectionNoticeKind::WaylandClipboardOnly,
                message: format!("Clipboard write failed on X11: {err:?}"),
            });
        }
        let payload_hash = content_hash(&req.text);

        X11_SESSION_CLIPBOARD.with(|clip_slot| {
            let mut clip_guard = clip_slot.borrow_mut();
            if let Some(previous_text) = fresh_previous {
                *clip_guard = Some(X11SessionClipboard {
                    previous_text,
                    last_payload_hash: payload_hash,
                    restore_delay_ms: req.clipboard_restore_delay_ms,
                });
            } else if let Some(sess) = clip_guard.as_mut() {
                sess.last_payload_hash = payload_hash;
                if req.clipboard_restore_delay_ms.is_some() {
                    sess.restore_delay_ms = req.clipboard_restore_delay_ms;
                }
            }
        });

        // Step 3: Modifier handling + re-verify focus != self.
        // When PTT modifier is held, skip the 150 ms wait and release held Alt via XTest instead.
        let ptt_held = crate::hotkeys::is_ptt_modifier_held();
        if !ptt_held {
            session.wait_for_modifiers_released(Duration::from_millis(150));
        }
        if let Some(win) = session.query_active_window() {
            if session.query_window_pid(win) == Some(std::process::id()) {
                restore_x11_session_clipboard_if_any();
                return None;
            }
        }

        // Fire XTest paste chord (`Ctrl+Shift+V` in terminals, `Ctrl+V` elsewhere).
        if session.send_xtest_paste(is_terminal, ptt_held).is_err() {
            // Reconnect on next call in case the X11 server dropped the connection.
            *guard = None;
            // Keep dictated text on clipboard (do NOT restore) so user can press Ctrl+V.
            X11_SESSION_CLIPBOARD.with(|clip_slot| *clip_slot.borrow_mut() = None);
            return Some(InjectionNotice {
                kind: InjectionNoticeKind::WaylandClipboardOnly,
                message: "XTest input denied — text copied to clipboard, press Ctrl+V.".into(),
            });
        }

        // Brief inter-paste settle; full settle + conditional restore executes once in `end_session`.
        thread::sleep(Duration::from_millis(35));
        None
    })
}
