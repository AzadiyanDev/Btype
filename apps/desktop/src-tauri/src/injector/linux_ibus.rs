//! Zero-clipboard direct Unicode text injection on Linux (GNOME Wayland & X11) via IBus.
//!
//! Spawns a single lightweight persistent `python3` GObject/IBus helper bound to Thread 4
//! (`vtot-injector-worker`). It dynamically registers an ephemeral IBus engine (`vtot-input`)
//! on the active user `ibus-daemon` session and commits Persian, ZWNJ (`\u200C`), English,
//! punctuation, and mixed BiDi strings straight to the focused window via
//! `IBus.Engine.commit_text()` — NEVER touching the system clipboard or polluting clipboard
//! history managers (`clipboard-indicator`, Klipper, CopyQ, GPaste, Pano, `cliphist`).

use serde_json::Value;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::OnceLock;

const HELPER_SCRIPT: &str = include_str!("ibus_helper.py");

static IBUS_AVAILABLE: OnceLock<bool> = OnceLock::new();

/// Probes once whether `python3` with `gi.repository.IBus` can connect to the active `ibus-daemon`.
pub fn is_available() -> bool {
    *IBUS_AVAILABLE.get_or_init(probe_ibus_daemon)
}

fn probe_ibus_daemon() -> bool {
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

struct IbusBridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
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
        let mut stdout = BufReader::new(stdout_pipe);

        let mut ready_line = String::new();
        stdout
            .read_line(&mut ready_line)
            .map_err(|e| format!("ibus helper startup read failed: {e}"))?;
        let parsed: Value = serde_json::from_str(ready_line.trim())
            .map_err(|e| format!("invalid ibus ready payload: {e}"))?;
        if parsed.get("ready").and_then(Value::as_bool) != Some(true) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("ibus helper not ready: {ready_line}"));
        }

        Ok(Self {
            child,
            stdin,
            stdout,
        })
    }

    fn send_cmd(&mut self, payload: &Value) -> Result<bool, String> {
        let line = serde_json::to_string(payload)
            .map_err(|e| format!("failed to encode ibus command: {e}"))?;
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("ibus write failed: {e}"))?;

        let mut reply = String::new();
        let n = self
            .stdout
            .read_line(&mut reply)
            .map_err(|e| format!("ibus read failed: {e}"))?;
        if n == 0 {
            return Err("ibus helper exited unexpectedly".into());
        }
        let parsed: Value = serde_json::from_str(reply.trim())
            .map_err(|e| format!("invalid ibus reply: {e}"))?;
        Ok(parsed.get("ok").and_then(Value::as_bool).unwrap_or(false))
    }

    fn shutdown(mut self) {
        let _ = self.send_cmd(&serde_json::json!({ "cmd": "shutdown" }));
        let _ = self.child.wait();
    }
}

impl Drop for IbusBridge {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"{\"cmd\":\"shutdown\"}\n");
        let _ = self.stdin.flush();
        let _ = self.child.wait();
    }
}

thread_local! {
    /// Persistent IBus helper kept strictly on Thread 4 (`vtot-injector-worker`).
    static IBUS_BRIDGE: RefCell<Option<IbusBridge>> = const { RefCell::new(None) };
}

/// Commits UTF-8 text directly to the focused client via IBus (`0` clipboard touches).
/// Returns `true` on success, `false` if IBus is unavailable or the focused app does not
/// accept IBus input (allowing the caller to fall back cleanly).
pub fn commit_text(text: &str) -> bool {
    if text.is_empty() || !is_available() {
        return false;
    }

    IBUS_BRIDGE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            match IbusBridge::spawn() {
                Ok(bridge) => *guard = Some(bridge),
                Err(_) => return false,
            }
        }

        let payload = serde_json::json!({
            "cmd": "commit",
            "text": text,
        });

        let first = guard.as_mut().map(|b| b.send_cmd(&payload));
        match first {
            Some(Ok(ok)) => ok,
            Some(Err(_)) => {
                // Helper died (e.g. `ibus restart`); respawn once and retry.
                *guard = None;
                match IbusBridge::spawn() {
                    Ok(mut bridge) => {
                        let retry = bridge.send_cmd(&payload).unwrap_or(false);
                        *guard = Some(bridge);
                        retry
                    }
                    Err(_) => false,
                }
            }
            None => false,
        }
    })
}

/// Restores the user's previous IBus keyboard engine promptly once dictation ends.
pub fn end_session() {
    IBUS_BRIDGE.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some(bridge) = guard.as_mut() {
            if bridge.send_cmd(&serde_json::json!({ "cmd": "end" })).is_err() {
                *guard = None;
            }
        }
    });
}

/// Cleanly restores the user's keyboard engine and terminates the IBus helper on app exit.
pub fn shutdown() {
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
            .send_cmd(&serde_json::json!({ "cmd": "end" }))
            .expect("end cmd"));
        bridge.shutdown();
    }
}
