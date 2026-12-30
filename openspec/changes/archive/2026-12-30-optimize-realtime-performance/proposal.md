# Change Proposal: `optimize-realtime-performance` — Zero-Stall Real-Time Streaming & Full-Stack Performance Optimization

## Why

During continuous voice dictation (especially Linux GNOME Wayland Hold-Right-Alt Push-to-Talk with Persian `fa.tzf.gz`), live text typing frequently stalls mid-sentence and fails to emit incrementally until the speaker finishes and releases the hotkey. A comprehensive OpenSpec audit of all workspace crates and frontend layers uncovered **seven compounding root causes** plus significant CPU, GPU, IPC, and bundle-size inefficiencies:

1. **Permanent Utterance-Wide `LivePrefixLock` Deadlock (`crates/voice-core/src/stt/stabilizer.rs`):** Any retroactive punctuation, spelling refinement, or Persian ZWNJ suffix fusion in an earlier word turns `prefix_intact` to `false` for the entire remaining utterance (up to 20 s), freezing live word locking until `session.finish()` fires on key release.
2. **`TinyASR` `display()` Deduplication vs. `MIN_AGREEMENT = 2`:** `tinyasr::Session::display()` suppresses unchanged `(open, tail)` outputs, leaving newly confirmed `open` words stuck at `stability_counts == 1` across pauses or when `tail` is empty.
3. **Unbounded 20 s Open Utterances + `beam = 4` Quadratic Slowdown (`tinyasr_engine.rs`):** Neither bundled pack (`fa.tzf.gz` TZF7 Zapformer nor `en-fa.tzf.gz` TZF3) contains an `eou_head`. Running `beam = 4` across growing 8–20 s windows inflates `redecode()` times and stretches `self.gap` to multiple seconds.
4. **40–60 Hz `StateChanged` & Tray PNG Rebuild Storm (`crates/voice-core/src/pipeline.rs`):** Emitting `StateChanged(Speaking <-> Listening)` when `frames_emitted == 0` spams `vtot-event-pump` and `sync_tray()` 40–60 times/sec, blocking transcript delivery and risking silent `try_send` drops.
5. **IBus Mid-Speech Teardown & Timeout Storm (`apps/desktop/src-tauri/src/injector/ibus_helper.py`, `linux_ibus.rs`):** `IDLE_RESTORE_MS = 450` unloads `btype-input` mid-dictation during natural pauses, racing async D-Bus restores into 260 ms `no_focus` timeouts, while non-IBus apps pay 260 ms on every single chunk.
6. **Held Right-Alt PTT Modifier Collision & Uncoalesced 400–1,030 ms Clipboard-Swap (`hotkeys.rs`, `injector/*`, `lib.rs`):** Physical `Right Alt` held during PTT turns fallback `Ctrl+V` pastes into ignored `Ctrl+Alt+V`; `InjectorWorker` lacks chunk coalescing and runs per-word clipboard swaps with subprocess forks; `spawn_telemetry_pump` and `inject_external` perform synchronous GTK main-thread round-trips (`is_visible()` 120×/s, `studio.is_focused().unwrap_or(true)` fail-closed).
7. **Frontend & WebGL2 Overhead + OpenSpec Drift (`apps/desktop/src/`):** `overlay.html` is **95.9 KB gz** (2.4× over the `< 40 KB` gz budget due to React 19 + unsplit `BrowserPreviewRuntime`), Pass 2 shaders compute silk ribbons/4-tap aura over ~75% empty pixels at forced `3×` DPR, `LiquidRingEngine` never pauses on `document.hidden` or caps >60 Hz refresh rates, `PipelineState::Error` leaves Overlay unhidden and Studio frozen, `StudioApp` re-renders at 15–30 Hz on partial deltas, and range sliders invoke unthrottled disk `fsync()` at 60 Hz.

## What Changes

- **Streaming STT & Stabilizer (`streaming-stt`):**
  - Replace full-prefix exact match with normalized frontier-anchor alignment + trailing attachment delta emission so retroactive edits NEVER freeze live streaming.
  - Add dwell-time word promotion (`240 ms` / pause flush) and `LAG_WORDS = 0` when `tail` is non-empty, plus Persian suffix & voice-command holdback guards and newline-safe tokenization.
  - Optimize `TinyAsrEngine` live decoding (`beam = 1` live greedy with fast `REFRESH`, warm thread-pool init, metadata-cached `.tzf` loading, truthful `emits_eou` capability reporting) and proactive silence-pause utterance rollover (`>= 8 s` speech + `>= 360 ms` pause) for models without `eou_head`.
  - Eliminate per-character allocations in `PersianPostProcessor` and expand the non-silent consonant-`ه` guard (`*گاه`, `*شاه`, `*خواه`, `*نگاه`, `گروه`, etc.).
- **Audio & Real-Time Pipeline (`audio-pipeline`):**
  - Fix the 40–60 Hz `StateChanged` storm by gating on `frames_emitted > 0`.
  - Guarantee zero dropped critical events (`StateChanged`, `Error`, committed `TranscriptDelta`) on `event_tx`.
  - Drain Ring Buffer #1 and flush `DspChain` on `stop_session()` so the final 20–100 ms of speech are never clipped.
  - Align `STT_WAKE_CHUNK_SAMPLES` to `640` (`40 ms` = `tinyasr::FR`) with atomic park/unpark wakeups, bypass redundant `FastVadGate` audio withholding when `built_in_vad == true`, reuse `DspChain` & `TelemetryExtractor` across sessions, cache `AudioConfig` by version counter (zero heap clones per 10 ms), and resolve `cpal` devices once with low-latency buffer hints.
- **Tauri Backend, Hotkeys & OS Injection (`desktop-ui`, `architecture`):**
  - Pre-warm persistent `IbusBridge`, wire `WorkerCmd::BeginDictation` -> `{"cmd": "begin"}` to pin `btype-input` across the whole active session (removing mid-speech 450 ms teardown), serialize async D-Bus transitions, add a per-session IBus negative cache, and add a strict 350 ms Rust read timeout.
  - Coalesce consecutive queued `InjectionRequest` chunks in `InjectorWorker`, make `EndDictation` non-droppable, and implement session-scoped clipboard snapshot/restore.
  - Expose `is_ptt_modifier_held()` from `hotkeys.rs` so Tier-2 `ydotool` never fires corrupted `Ctrl+Alt+V` while Right Alt is held, X11 XTest / Windows `SendInput` handle held PTT modifiers cleanly without 120–300 ms per-chunk stalls, and GNOME XWayland uses persistent `arboard` + `x11rb` without focus-stealing `wl-paste`/`wl-copy --clear` fallthroughs or `xclip` forks.
  - Replace 120/s `is_visible()` and per-chunk `studio.is_focused().unwrap_or(true)` GTK round-trips with lock-free `AtomicBool`s; cache `ModelInfo` & tray icon decoding; offload SQLite history writes & heavy Tauri commands off the main thread; cache `loginctl` lock status off the hotkey press/release path.
  - Fix `voice-ffi` `VoiceEngineHandle` `Drop` + blocking `crossbeam_channel::select!` (zero 125 Hz idle spin).
- **Overlay WebGL2 & Studio UI (`liquid-overlay`, `desktop-ui`):**
  - Rewrite `overlay.html` entrypoint to zero-React Vanilla TypeScript + slim `overlayIpc.ts` (bringing bundle from **95.9 KB gz** down to **`< 25 KB` gz**, well below the `< 40 KB` gz hard budget).
  - Add `document.visibilitychange` auto-pause, 60 fps refresh cap, `<= 2×` DPR cap, Pass 2 early-out before silk ribbons/aura, fast-path `LiquidPhysics` when no droplets/pointer active, and strict Single-Active-Canvas + `Error`-state hide recovery.
  - Isolate live transcript updates from `StudioApp` root state, debounce slider `updateConfig` IPC (180 ms + pointerup flush + monotonic request sequencing), cap `CaptionPill` DOM window with zero-reflow bottom pinning, fix `TelemetryStore` double-smoothing & stuck VU bar on idle, auto-suspend Web Audio `AudioContext`, optimize `HistoryView` pagination/BiDi/date caching, fix physical `e.code` shortcut recording under Persian layouts, and replace `motion` with lightweight CSS transitions.

## Impact

- **Crates & Modules:** `crates/voice-core`, `crates/voice-ffi`, `apps/desktop/src-tauri`, `apps/desktop/src/{overlay,liquid,shared,studio}`, `apps/desktop/vite.config.ts`, `openspec/specs/*`.
- **Success Criteria:**
  1. Continuous live word streaming with **zero mid-utterance freezes** across retroactive re-decode revisions, Persian ZWNJ fusions, pauses, and 20+ second dictations (verified by deterministic unit + real `fa.tzf.gz` integration benchmarks).
  2. `overlay.html` production gzip bundle strictly **`< 40 KB` gz** (target `< 25 KB` gz); `index.html` strictly `< 150 KB` gz.
  3. Zero compiler warnings (`cargo clippy --workspace --all-targets -- -D warnings`), 100% passing Rust & TypeScript checks, and `openspec validate --all` passing cleanly.
