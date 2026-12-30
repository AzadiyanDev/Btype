//! Zero-clipboard direct Unicode text injection on Linux (GNOME Wayland & X11) via IBus.
//!
//! Spawns a single lightweight persistent `python3` GObject/IBus helper pre-warmed on Thread 4
//! (`vtot-injector-worker`). It dynamically registers an ephemeral IBus engine (`btype-input`)
//! on the active user `ibus-daemon` session, pins it across a dictation session via
//! `begin`/`commit`/`end`, and commits Persian, ZWNJ (`\u200C`), English, punctuation, and
//! mixed BiDi strings straight to the focused window via `IBus.Engine.commit_text()` — NEVER
//! touching the system clipboard or polluting clipboard history managers.

use crossbeam_channel::{bounded, Receiver, RecvTimeoutError};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HELPER_SCRIPT: &str = include_str!("ibus_helper.py");

const STATE_UNKNOWN: u8 = 0;
const STATE_AVAILABLE: u8 = 1;
const STATE_UNAVAILABLE: u8 = 2;

const RETRY_COOLDOWN: Duration = Duration::from_secs(5);
const STARTUP_TIMEOUT: Duration = Duration::from_millis(1500);
const CMD_TIMEOUT: Duration = Duration::from_millis(350);
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_millis(200);

static IBUS_STATE: AtomicU8 = AtomicU8::new(STATE_UNKNOWN);
static LAST_UNAVAILABLE_AT: Mutex<Option<Instant>> = Mutex::new(None);

fn mark_available() {
    IBUS_STATE.store(STATE_AVAILABLE, Ordering::Release);
}

fn mark_unavailable() {
    if let Ok(mut guard) = LAST_UNAVAILABLE_AT.lock() {
        *guard = Some(Instant::now());
    }
    IBUS_STATE.store(STATE_UNAVAILABLE, Ordering::Release);
}

fn retry_cooldown_elapsed() -> bool {
    LAST_UNAVAILABLE_AT
        .lock()
        .ok()
        .and_then(|g| *g)
        .map_or(true, |t| t.elapsed() >= RETRY_COOLDOWN)
}

fn quick_probe_ibus_daemon() -> bool {
    const PROBE: &str = "import gi; gi.require_version('IBus','1.0'); from gi.repository import IBus; IBus.init(); b=IBus.Bus(); raise SystemExit(0 if b.is_connected() else 1)";
    Command::new("python3")
        .args(["-c", PROBE])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Reports whether IBus injection is available.
///
/// Fast-paths via the live Thread 4 bridge or cached `AtomicU8` availability state without
/// spawning Python on every call, and automatically retries after a 5 s cooldown if
/// `ibus-daemon` was temporarily unavailable or restarted.
pub fn is_available() -> bool {
    if IBUS_BRIDGE.with(|slot| slot.borrow().is_some()) {
        return true;
    }

    match IBUS_STATE.load(Ordering::Acquire) {
        STATE_AVAILABLE => true,
        STATE_UNAVAILABLE => {
            if !retry_cooldown_elapsed() {
                return false;
            }
            if quick_probe_ibus_daemon() {
                mark_available();
                true
            } else {
                mark_unavailable();
                false
            }
        }
        _ => {
            if quick_probe_ibus_daemon() {
                mark_available();
                true
            } else {
                mark_unavailable();
                false
            }
        }
    }
}

struct IbusBridge {
    child: Child,
    stdin: Option<ChildStdin>,
    reply_rx: Option<Receiver<String>>,
    reader_handle: Option<JoinHandle<()>>,
    wedged: bool,
    reaped: bool,
}

impl IbusBridge {
    fn spawn() -> Result<Self, String> {
        let mut child = Command::new("python3")
            .args(["-u", "-c", HELPER_SCRIPT])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("failed to spawn ibus helper: {e}"))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "ibus helper stdin unavailable".to_string())?;
        let stdout_pipe = child
            .stdout
            .take()
            .ok_or_else(|| "ibus helper stdout unavailable".to_string())?;

        let (reply_tx, reply_rx) = bounded::<String>(8);
        let reader_handle = thread::Builder::new()
            .name("btype-ibus-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout_pipe);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if reply_tx.send(line.clone()).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn ibus reader thread: {e}"))?;

        let mut bridge = Self {
            child,
            stdin: Some(stdin),
            reply_rx: Some(reply_rx),
            reader_handle: Some(reader_handle),
            wedged: false,
            reaped: false,
        };

        let ready_line = match bridge
            .reply_rx
            .as_ref()
            .ok_or_else(|| "ibus reply channel unavailable".to_string())?
            .recv_timeout(STARTUP_TIMEOUT)
        {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                bridge.wedged = true;
                bridge.kill_and_reap();
                return Err("ibus helper startup timed out".into());
            }
            Err(RecvTimeoutError::Disconnected) => {
                bridge.wedged = true;
                bridge.kill_and_reap();
                return Err("ibus helper exited during startup".into());
            }
        };

        let parsed: Value = match serde_json::from_str(ready_line.trim()) {
            Ok(v) => v,
            Err(e) => {
                bridge.wedged = true;
                bridge.kill_and_reap();
                return Err(format!("invalid ibus ready payload: {e}"));
            }
        };
        if parsed.get("ready").and_then(Value::as_bool) != Some(true) {
            bridge.wedged = true;
            bridge.kill_and_reap();
            return Err(format!("ibus helper not ready: {ready_line}"));
        }

        Ok(bridge)
    }

    fn send_cmd(&mut self, payload: &Value) -> Result<bool, String> {
        let line = serde_json::to_string(payload)
            .map_err(|e| format!("failed to encode ibus command: {e}"))?;
        let Some(stdin) = self.stdin.as_mut() else {
            self.wedged = true;
            return Err("ibus helper stdin closed".into());
        };
        if let Err(e) = stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
        {
            self.wedged = true;
            return Err(format!("ibus write failed: {e}"));
        }

        let Some(reply_rx) = self.reply_rx.as_ref() else {
            self.wedged = true;
            return Err("ibus reply channel closed".into());
        };
        let reply = match reply_rx.recv_timeout(CMD_TIMEOUT) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                self.wedged = true;
                return Err("ibus reply timed out".into());
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.wedged = true;
                return Err("ibus helper exited unexpectedly".into());
            }
        };
        let parsed: Value =
            serde_json::from_str(reply.trim()).map_err(|e| format!("invalid ibus reply: {e}"))?;
        Ok(parsed.get("ok").and_then(Value::as_bool).unwrap_or(false))
    }

    fn kill_and_reap(&mut self) {
        if self.reaped {
            return;
        }
        self.reaped = true;
        self.stdin.take();
        // Drop receiver before joining reader so `reply_tx.send()` can never block on a full queue.
        self.reply_rx.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.reader_handle.take() {
            let _ = handle.join();
        }
    }

    fn graceful_reap(&mut self) {
        if self.reaped {
            return;
        }
        if !self.wedged {
            let _ = self.send_cmd(&serde_json::json!({ "cmd": "shutdown" }));
        }
        self.stdin.take();
        self.reply_rx.take();

        if !self.wedged {
            let deadline = Instant::now() + SHUTDOWN_WAIT_TIMEOUT;
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.child.try_wait() {
                    self.reaped = true;
                    if let Some(handle) = self.reader_handle.take() {
                        let _ = handle.join();
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        self.kill_and_reap();
    }

    fn shutdown(mut self) {
        self.graceful_reap();
    }
}

impl Drop for IbusBridge {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        if self.wedged {
            self.kill_and_reap();
        } else {
            self.graceful_reap();
        }
    }
}

thread_local! {
    /// Persistent IBus helper kept strictly on Thread 4 (`vtot-injector-worker`).
    static IBUS_BRIDGE: RefCell<Option<IbusBridge>> = const { RefCell::new(None) };
    /// Negative cache for the active dictation session: once the focused client rejects
    /// IBus `commit_text`, subsequent chunks skip IBus in 0 ms until the next session.
    static IBUS_FAILED_THIS_SESSION: Cell<bool> = const { Cell::new(false) };
}

/// Pre-spawns `IbusBridge` directly on Thread 4 startup so word #1 has zero Python cold-start stall.
pub fn warmup() {
    if IBUS_STATE.load(Ordering::Acquire) == STATE_UNAVAILABLE && !retry_cooldown_elapsed() {
        return;
    }

    IBUS_BRIDGE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_some() {
            mark_available();
            return;
        }
        match IbusBridge::spawn() {
            Ok(bridge) => {
                *guard = Some(bridge);
                mark_available();
            }
            Err(_) => {
                mark_unavailable();
            }
        }
    });
}

/// Resets per-session IBus negative cache and asynchronously pre-activates `btype-input`
/// as dictation begins so the engine is ready before word #1 locks.
pub fn begin_session() {
    IBUS_FAILED_THIS_SESSION.with(|f| f.set(false));

    if IBUS_STATE.load(Ordering::Acquire) == STATE_UNAVAILABLE && !retry_cooldown_elapsed() {
        return;
    }

    IBUS_BRIDGE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            match IbusBridge::spawn() {
                Ok(bridge) => {
                    *guard = Some(bridge);
                    mark_available();
                }
                Err(_) => {
                    mark_unavailable();
                    return;
                }
            }
        }

        let payload = serde_json::json!({ "cmd": "begin" });
        let first = guard.as_mut().map(|b| b.send_cmd(&payload));
        match first {
            Some(Ok(_)) => mark_available(),
            Some(Err(_)) => {
                *guard = None;
                match IbusBridge::spawn() {
                    Ok(mut bridge) => {
                        if bridge.send_cmd(&payload).is_ok() {
                            *guard = Some(bridge);
                            mark_available();
                        } else {
                            mark_unavailable();
                        }
                    }
                    Err(_) => mark_unavailable(),
                }
            }
            None => {}
        }
    });
}

/// Commits UTF-8 text directly to the focused client via IBus (`0` clipboard touches).
/// Returns `true` on success, `false` if IBus is unavailable or the focused app does not
/// accept IBus input (caching the failure for the rest of the session so subsequent words
/// fall through in 0 ms).
pub fn commit_text(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if IBUS_FAILED_THIS_SESSION.with(|f| f.get()) {
        return false;
    }
    if IBUS_STATE.load(Ordering::Acquire) == STATE_UNAVAILABLE && !retry_cooldown_elapsed() {
        return false;
    }

    IBUS_BRIDGE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            match IbusBridge::spawn() {
                Ok(bridge) => {
                    *guard = Some(bridge);
                    mark_available();
                }
                Err(_) => {
                    mark_unavailable();
                    return false;
                }
            }
        }

        let payload = serde_json::json!({
            "cmd": "commit",
            "text": text,
        });

        let first = guard.as_mut().map(|b| b.send_cmd(&payload));
        match first {
            Some(Ok(true)) => true,
            Some(Ok(false)) => {
                IBUS_FAILED_THIS_SESSION.with(|f| f.set(true));
                false
            }
            Some(Err(_)) => {
                // Helper died or timed out (e.g. `ibus restart` or wedged D-Bus); kill & respawn once.
                *guard = None;
                match IbusBridge::spawn() {
                    Ok(mut bridge) => match bridge.send_cmd(&payload) {
                        Ok(true) => {
                            *guard = Some(bridge);
                            mark_available();
                            true
                        }
                        Ok(false) => {
                            *guard = Some(bridge);
                            mark_available();
                            IBUS_FAILED_THIS_SESSION.with(|f| f.set(true));
                            false
                        }
                        Err(_) => {
                            mark_unavailable();
                            IBUS_FAILED_THIS_SESSION.with(|f| f.set(true));
                            false
                        }
                    },
                    Err(_) => {
                        mark_unavailable();
                        IBUS_FAILED_THIS_SESSION.with(|f| f.set(true));
                        false
                    }
                }
            }
            None => false,
        }
    })
}

/// Restores the user's previous IBus keyboard engine promptly once dictation ends.
pub fn end_session() {
    IBUS_FAILED_THIS_SESSION.with(|f| f.set(false));
    IBUS_BRIDGE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some(bridge) = guard.as_mut() {
            if bridge
                .send_cmd(&serde_json::json!({ "cmd": "end" }))
                .is_err()
            {
                *guard = None;
            }
        }
    });
}

/// Cleanly restores the user's keyboard engine and terminates the IBus helper on app exit.
pub fn shutdown() {
    IBUS_FAILED_THIS_SESSION.with(|f| f.set(false));
    IBUS_BRIDGE.with(|slot| {
        if let Some(bridge) = slot.borrow_mut().take() {
            bridge.shutdown();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ibus_helper_starts_and_shuts_down_cleanly_when_ibus_is_running() {
        if !is_available() {
            return;
        }
        let mut bridge = IbusBridge::spawn().expect("spawn ibus bridge");
        assert!(bridge
            .send_cmd(&serde_json::json!({ "cmd": "begin" }))
            .expect("begin cmd"));
        assert!(bridge
            .send_cmd(&serde_json::json!({ "cmd": "end" }))
            .expect("end cmd"));
        bridge.shutdown();
    }
}
