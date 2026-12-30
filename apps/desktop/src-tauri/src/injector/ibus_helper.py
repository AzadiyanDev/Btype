#!/usr/bin/env python3
"""Persistent zero-clipboard IBus Unicode injector bridge for Btype.

Dynamically registers an ephemeral IBus engine (`btype-input`) on the active user
`ibus-daemon` session without root privileges or static XML installation.
Pins the engine across an active dictation session via `begin`/`commit`/`end`
commands, committing arbitrary Unicode (Persian, ZWNJ U+200C, English, punctuation)
straight into the focused client via `IBus.Engine.commit_text()` with zero clipboard
writes, then cleanly restores the user's previous keyboard engine.
"""

import json
import re
import signal
import subprocess
import sys
import threading

import gi

gi.require_version("GLib", "2.0")
gi.require_version("IBus", "1.0")
from gi.repository import GLib, IBus

ENGINE_NAME = "btype-input"
COMPONENT_NAME = "org.freedesktop.IBus.Btype"
ACTIVATE_TIMEOUT_MS = 130
FOCUS_SETTLE_MS = 10
END_FLUSH_MS = 20
IDLE_RESTORE_MS = 2000
SESSION_WATCHDOG_MS = 30000


def write_reply(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def fallback_engine_from_gsettings(bus: IBus.Bus) -> str | None:
    """Resolve the user's active XKB engine from GNOME input-sources if IBus had none."""
    try:
        out = subprocess.check_output(
            ["gsettings", "get", "org.gnome.desktop.input-sources", "mru-sources"],
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=1.0,
        ).strip()
        match = re.search(r"\('([^']+)',\s*'([^']+)'\)", out)
        if not match:
            return None
        kind, value = match.group(1), match.group(2)
        if kind == "ibus":
            return value
        if kind == "xkb":
            parts = value.split("+", 1)
            layout = parts[0]
            variant = parts[1] if len(parts) > 1 else ""
            for desc in bus.list_engines():
                name = desc.get_name() or ""
                if not name.startswith("xkb:"):
                    continue
                if desc.get_layout() == layout and (desc.get_layout_variant() or "") == variant:
                    return name
            return f"xkb:{layout}:{variant}:eng"
    except Exception:
        return None
    return None


class Controller:
    def __init__(self, bus: IBus.Bus, loop: GLib.MainLoop) -> None:
        self.bus = bus
        self.loop = loop
        self.active_engine: VtotEngine | None = None
        self.saved_prev: str | None = None
        self.cached_fallback_engine: str | None = None
        self.fallback_resolved = False
        self.session_active = False
        self.activating = False
        self.restoring_prev = False
        self._restore_callbacks: list = []
        self.pending_begin = False
        self.pending_text: str | None = None
        self.activate_timer: int | None = None
        self.settle_timer: int | None = None
        self.idle_timer: int | None = None
        self.end_timer: int | None = None
        self.shutting_down = False

    def cancel_timer(self, attr: str) -> None:
        tid = getattr(self, attr)
        if tid is not None:
            GLib.source_remove(tid)
            setattr(self, attr, None)

    def _is_our_global_engine(self) -> bool:
        try:
            cur = self.bus.get_global_engine()
            return cur is not None and cur.get_name() == ENGINE_NAME
        except Exception:
            return False

    def capture_prev_engine(self) -> None:
        if self.saved_prev:
            return
        try:
            cur = self.bus.get_global_engine()
            if cur is not None:
                name = cur.get_name()
                if name and name != ENGINE_NAME:
                    self.saved_prev = name
                    self.cached_fallback_engine = name
                    self.fallback_resolved = True
                    return
        except Exception:
            pass
        if not self.fallback_resolved:
            self.cached_fallback_engine = fallback_engine_from_gsettings(self.bus)
            self.fallback_resolved = True
        self.saved_prev = self.cached_fallback_engine

    def schedule_idle_restore(self) -> None:
        self.cancel_timer("idle_timer")
        delay = SESSION_WATCHDOG_MS if self.session_active else IDLE_RESTORE_MS
        self.idle_timer = GLib.timeout_add(delay, self._on_idle_restore)

    def _on_idle_restore(self) -> bool:
        self.idle_timer = None
        self.session_active = False
        self.pending_begin = False
        self.restore_prev_engine(done_cb=None)
        return False

    def restore_prev_engine(self, done_cb) -> None:
        self.cancel_timer("idle_timer")
        self.cancel_timer("settle_timer")
        self.cancel_timer("activate_timer")
        if self.restoring_prev:
            if done_cb:
                self._restore_callbacks.append(done_cb)
            return

        target = self.saved_prev
        self.saved_prev = None
        self.active_engine = None
        self.activating = False
        if not target or target == ENGINE_NAME:
            if done_cb:
                done_cb()
            self._resume_after_restore()
            return

        self.restoring_prev = True
        if done_cb:
            self._restore_callbacks.append(done_cb)

        def on_done(b, res):
            self.restoring_prev = False
            try:
                b.set_global_engine_async_finish(res)
            except Exception:
                pass
            callbacks = self._restore_callbacks
            self._restore_callbacks = []
            for cb in callbacks:
                try:
                    cb()
                except Exception:
                    pass
            self._resume_after_restore()

        try:
            self.bus.set_global_engine_async(target, 1500, None, on_done)
        except Exception:
            self.restoring_prev = False
            callbacks = self._restore_callbacks
            self._restore_callbacks = []
            for cb in callbacks:
                try:
                    cb()
                except Exception:
                    pass
            self._resume_after_restore()

    def _resume_after_restore(self) -> None:
        if self.shutting_down:
            self.pending_begin = False
            self.pending_text = None
            return
        if self.pending_text is not None:
            self.pending_begin = False
            self.capture_prev_engine()
            self.cancel_timer("activate_timer")
            self.activate_timer = GLib.timeout_add(
                ACTIVATE_TIMEOUT_MS, self._on_activate_timeout
            )
            self._activate_engine_async()
        elif self.pending_begin:
            self.pending_begin = False
            self.capture_prev_engine()
            self._activate_engine_async()

    def _activate_engine_async(self) -> None:
        if self.activating or self.shutting_down:
            return
        self.activating = True

        def on_set_done(b, res):
            self.activating = False
            try:
                ok = b.set_global_engine_async_finish(res)
            except Exception:
                ok = False
            if self.shutting_down:
                return
            if not ok and self.pending_text is not None:
                self.pending_text = None
                self.cancel_timer("activate_timer")
                self.restore_prev_engine(
                    done_cb=lambda: write_reply({"ok": False, "reason": "set_engine_failed"})
                )

        try:
            self.bus.set_global_engine_async(ENGINE_NAME, 1500, None, on_set_done)
        except Exception:
            self.activating = False
            if self.pending_text is not None:
                self.pending_text = None
                self.cancel_timer("activate_timer")
                self.restore_prev_engine(
                    done_cb=lambda: write_reply({"ok": False, "reason": "dbus_error"})
                )

    def handle_begin(self) -> None:
        self.session_active = True
        self.cancel_timer("idle_timer")
        if self.end_timer is not None:
            self.cancel_timer("end_timer")
            write_reply({"ok": True})

        self.schedule_idle_restore()

        if self.active_engine is not None and self.active_engine.is_ready:
            write_reply({"ok": True})
            return

        if self.restoring_prev:
            self.pending_begin = True
            write_reply({"ok": True})
            return

        self.capture_prev_engine()
        if not self._is_our_global_engine():
            self._activate_engine_async()
        write_reply({"ok": True})

    def handle_commit(self, text: str) -> None:
        self.cancel_timer("idle_timer")
        if self.end_timer is not None:
            self.cancel_timer("end_timer")
            write_reply({"ok": True})

        if self.active_engine is not None and self.active_engine.is_ready:
            try:
                self.active_engine.commit_text(IBus.Text.new_from_string(text))
                self.schedule_idle_restore()
                write_reply({"ok": True})
                return
            except Exception:
                self.active_engine = None

        # Some toolkits emit `do_enable` without a separate `do_focus_in` when
        # re-activating `ENGINE_NAME` or after `begin` already switched the global engine.
        if (
            self.active_engine is not None
            and self.active_engine.enabled
            and not self.active_engine.lost_focus
            and not self.restoring_prev
            and self._is_our_global_engine()
        ):
            try:
                self.active_engine.commit_text(IBus.Text.new_from_string(text))
                self.schedule_idle_restore()
                write_reply({"ok": True})
                return
            except Exception:
                self.active_engine = None

        self.pending_text = text
        if self.restoring_prev:
            # Wait for in-flight restore to finish; `_resume_after_restore` will activate.
            return

        self.capture_prev_engine()
        self.cancel_timer("activate_timer")
        self.activate_timer = GLib.timeout_add(
            ACTIVATE_TIMEOUT_MS, self._on_activate_timeout
        )
        self._activate_engine_async()

    def on_engine_ready(self, engine: "VtotEngine") -> None:
        self.active_engine = engine
        if self.pending_text is None or not engine.is_ready:
            return
        self.cancel_timer("activate_timer")
        if self.settle_timer is not None:
            return
        self.settle_timer = GLib.timeout_add(FOCUS_SETTLE_MS, self._flush_pending)

    def _flush_pending(self, allow_enabled_only: bool = False) -> bool:
        self.settle_timer = None
        text = self.pending_text
        self.pending_text = None
        if text is None:
            return False
        engine = self.active_engine
        can_commit = engine is not None and (
            engine.is_ready
            or (
                allow_enabled_only
                and engine.enabled
                and not engine.lost_focus
                and self._is_our_global_engine()
            )
        )
        if not can_commit:
            self.restore_prev_engine(
                done_cb=lambda: write_reply({"ok": False, "reason": "engine_lost"})
            )
            return False
        try:
            engine.commit_text(IBus.Text.new_from_string(text))
            self.schedule_idle_restore()
            write_reply({"ok": True})
        except Exception as exc:
            self.restore_prev_engine(
                done_cb=lambda: write_reply({"ok": False, "reason": str(exc)})
            )
        return False

    def _on_activate_timeout(self) -> bool:
        self.activate_timer = None
        if self.pending_text is None:
            return False
        if self.active_engine is not None and (
            self.active_engine.is_ready
            or (
                self.active_engine.enabled
                and not self.active_engine.lost_focus
                and self._is_our_global_engine()
            )
        ):
            self._flush_pending(allow_enabled_only=True)
            return False
        self.pending_text = None
        self.restore_prev_engine(
            done_cb=lambda: write_reply({"ok": False, "reason": "no_focus"})
        )
        return False

    def handle_end(self) -> None:
        self.session_active = False
        self.pending_begin = False
        self.cancel_timer("idle_timer")
        self.cancel_timer("end_timer")
        if self.restoring_prev:
            self._restore_callbacks.append(lambda: write_reply({"ok": True}))
            return
        if not self.saved_prev:
            write_reply({"ok": True})
            return

        def finish_end() -> bool:
            self.end_timer = None
            self.restore_prev_engine(done_cb=lambda: write_reply({"ok": True}))
            return False

        self.end_timer = GLib.timeout_add(END_FLUSH_MS, finish_end)

    def handle_shutdown(self, reply: bool) -> None:
        if self.shutting_down:
            return
        self.shutting_down = True
        self.session_active = False
        self.pending_begin = False
        self.pending_text = None
        self.cancel_timer("end_timer")

        def finish() -> None:
            if reply:
                write_reply({"ok": True})
            self.loop.quit()

        self.restore_prev_engine(done_cb=finish)


_CTRL: Controller | None = None


class VtotEngine(IBus.Engine):
    __gtype_name__ = "BtypeInputEngine"

    def __init__(self, **kwargs) -> None:
        super().__init__(**kwargs)
        self.enabled = False
        self.focused = False
        self.lost_focus = False

    @property
    def is_ready(self) -> bool:
        return self.enabled and self.focused

    def do_enable(self) -> None:
        self.enabled = True
        self.lost_focus = False
        if _CTRL is not None:
            _CTRL.on_engine_ready(self)

    def do_focus_in(self) -> None:
        self.focused = True
        self.lost_focus = False
        if _CTRL is not None:
            _CTRL.on_engine_ready(self)

    def do_focus_in_id(self, _object_path: str, _client: str) -> None:
        self.focused = True
        self.lost_focus = False
        if _CTRL is not None:
            _CTRL.on_engine_ready(self)

    def do_disable(self) -> None:
        self.enabled = False
        self.focused = False
        self.lost_focus = False
        if _CTRL is not None and _CTRL.active_engine is self:
            _CTRL.active_engine = None

    def do_focus_out(self) -> None:
        self.focused = False
        self.lost_focus = True

    def do_focus_out_id(self, _object_path: str) -> None:
        self.focused = False
        self.lost_focus = True

    def do_process_key_event(self, _keyval: int, _keycode: int, _state: int) -> bool:
        # Never swallow physical keyboard input if the user types during dictation.
        return False


def main() -> int:
    global _CTRL
    IBus.init()
    bus = IBus.Bus()
    if not bus.is_connected():
        write_reply({"ready": False, "reason": "bus_disconnected"})
        return 1

    loop = GLib.MainLoop()
    _CTRL = Controller(bus, loop)

    factory = IBus.Factory.new(bus.get_connection())
    factory.add_engine(ENGINE_NAME, VtotEngine.__gtype__)

    comp = IBus.Component.new(
        COMPONENT_NAME,
        "Btype Voice Input",
        "1.0",
        "MIT",
        "Btype",
        "",
        "",
        "btype",
    )
    comp.add_engine(
        IBus.EngineDesc.new(
            ENGINE_NAME,
            "Btype Voice Input",
            "Zero-clipboard Unicode text injector for Btype",
            "fa",
            "MIT",
            "Btype",
            "",
            "default",
        )
    )
    if not bus.register_component(comp):
        write_reply({"ready": False, "reason": "register_failed"})
        return 1
    bus.request_name(COMPONENT_NAME, 0)

    def on_signal(_sig, _frame):
        GLib.idle_add(_CTRL.handle_shutdown, False)

    signal.signal(signal.SIGTERM, on_signal)
    signal.signal(signal.SIGINT, on_signal)

    def stdin_reader() -> None:
        for raw_line in sys.stdin:
            line = raw_line.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except Exception:
                continue
            cmd = msg.get("cmd")
            if cmd == "begin":
                GLib.idle_add(_CTRL.handle_begin)
            elif cmd == "commit":
                text = str(msg.get("text", ""))
                GLib.idle_add(_CTRL.handle_commit, text)
            elif cmd == "end":
                GLib.idle_add(_CTRL.handle_end)
            elif cmd == "shutdown":
                GLib.idle_add(_CTRL.handle_shutdown, True)
                return
        GLib.idle_add(_CTRL.handle_shutdown, False)

    reader = threading.Thread(target=stdin_reader, daemon=True)
    reader.start()

    write_reply({"ready": True})
    loop.run()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
