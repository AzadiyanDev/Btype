# Implementation Plan (`tasks.md`): `bootstrap-mvp`

> **Status:** All 4 MVP phases implemented, reviewed, and verified (zero warnings, all tests passing).  
> **Workflow Rule:** Check off each task only after its code, unit/integration tests, and performance invariants are verified.

---

## Phase 1: Workspace Scaffold, `voice-core` Pipeline & 60 Hz Audio Telemetry

- [x] **1.1 Cargo Workspace & Crate Scaffolds**
  - Create root `Cargo.toml` (`resolver = "2"`) registering `crates/voice-core`, `crates/voice-ffi`, and `apps/desktop/src-tauri`.
  - Configure `crates/voice-core/Cargo.toml` with zero UI deps and feature flags (`default = ["cpal-capture", "rnnoise"]`, optional `tinyasr-engine` wired in Phase 4).
  - Create `crates/voice-ffi/Cargo.toml` and UniFFI proc-macro scaffold (`VoiceCoreConfig`, `AudioTelemetryDto`, `TranscriptDeltaDto`, `VoiceEventListener`, `VoiceEngineHandle` with `push_external_pcm`).
- [x] **1.2 Lock-Free Capture & Ring Buffer Transport (`crates/voice-core/src/audio/`)**
  - Implement `cpal` capture worker (Thread 1) with multi-format (`F32`/`I16`/`U16`/`I32`) normalization, stack-buffer (`[f32; 1024]`) mono downmix, zero heap allocs, wait-free `ringbuf::HeapRb<f32>` push, `producer_dropped_samples` counter, atomic park/wake, and `DeviceFault` recovery signal.
  - Implement external PCM ingestion entrypoint (`push_external_pcm`) feeding the exact same ring buffer for mobile/tests.
- [x] **1.3 Order-Correct DSP Chain & 300 ms Pre-Roll (`crates/voice-core/src/dsp/`)**
  - Implement Thread 2 DSP stage: `sr_in → 48 kHz` (`SincFixedIn`, zero-cost passthrough at 48 kHz) → `nnnoiseless` (480-sample frames, `×32768.0`/`÷32768.0` scaling, 1-frame warm-up discard) → `SincFixedIn` 3:1 decimation to 16 kHz (`sinc_len = 64`, `f_cutoff = 0.90`, `BlackmanHarris2`) → 60 Hz 2nd-order Butterworth HPF; auto-bypass RNNoise when `sr_in < 24 kHz`.
  - Implement `[f32; 4800]` (300 ms) circular pre-roll buffer draining cleanly on `Listening → Speaking` without duplicating samples.
  - Implement fast Thread 2 energy + `rnnoise_vad` gate with adaptive noise floor and 400 ms hangover.
- [x] **1.4 Exact 60 Hz 3-Band FFT Telemetry (`crates/voice-core/src/telemetry.rs`)**
  - Implement `[267, 267, 266]` Bresenham hop scheduler + `realfft` 512-pt Hann FFT extracting `Low (60–300 Hz)`, `Mid (300–2000 Hz)`, `High (2000–7500 Hz)`, normalized RMS, `clipped`, and asymmetric EMA (`τ_attack = 15 ms`, `τ_release = 110 ms`) over a lossy latest-value mailbox.
- [x] **1.5 `SttEngine` Trait, `MockSttEngine`, Stabilizers & Persian Post-Processor (`crates/voice-core/src/stt/`, `postproc/`)**
  - Define lifetime-safe `SttEngine` / `SttSession` traits, `RawSttEvent`, `EngineCapabilities`, and Thread 3 `SttWorker` loop.
  - Implement deterministic `MockSttEngine` (Persian, English, and mixed bilingual scripted timelines).
  - Implement `LivePrefixLock` (with Persian `"می"`/`"نمی"` & multi-word voice-command holdback guard, LCP reconciliation, append-only invariant), `UtteranceCommit`, and generic `SlidingWindowStabilizer` (Local Agreement-2).
  - Implement `O(n)` single-pass `PersianPostProcessor` (Arabic→Persian canonicalization, idempotent ZWNJ rules + safe `است` guard, punctuation & bilingual spacing, reversible voice commands with `"کلمه "`/`"literal "` escape).
- [x] **1.6 Phase 1 Verification Gate**
  - Unit tests for ring overflow/staleness skip, RNNoise scaling & speech preservation, 48→16 kHz anti-aliasing, 300 ms pre-roll integrity, 150/1000/4500 Hz FFT band separation, `LivePrefixLock` holdback & divergence safety, `SlidingWindowStabilizer`, and Persian ZWNJ idempotency.
  - `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p voice-core`, and `cargo check -p voice-ffi --no-default-features`.

---

## Phase 2: WebGL2 Fluid-Metaball Liquid Overlay & Floating Caption Pill

- [x] **2.1 Tauri v2 Desktop & Multi-Entry Vite Bootstrap (`apps/desktop`)**
  - Initialize Tauri v2 (`src-tauri`) with React 19 + TypeScript (strict) + Vite multi-entry (`overlay.html` + `index.html`) + Tailwind CSS v4 + offline-bundled `.woff2` fonts (`Vazirmatn`, `Inter`, `JetBrains Mono`) and strict offline CSP.
  - Wire `subscribe_telemetry` (`tauri::ipc::Channel<AudioTelemetryDto>`), `start_dictation`, `stop_dictation`, `cancel_dictation`, `vtot://state-changed`, `vtot://transcript-update`, and `vtot://overlay-lifecycle` backed by `MockSttEngine`.
- [x] **2.2 Transparent Frameless Overlay Window & Platform Safeguards**
  - Configure `overlay` window (`transparent: true`, `decorations: false`, `shadow: false`, `always_on_top: true`, `skip_taskbar: true`, `visible: false`, least-privilege `capabilities/overlay.json`).
  - Apply Windows `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` + zero-alpha boot color; apply Linux NVIDIA-only `WEBKIT_DISABLE_DMABUF_RENDERER=1` auto-detection (`VTOT_DMABUF_MODE` override) + optional `gtk-layer-shell` Wayland anchor support.
  - Enforce continuous `set_ignore_cursor_events(true)` unless explicit drag-reposition unlock mode is active.
- [x] **2.3 Shared `LiquidRingEngine` Physics & 2-Pass WebGL2 Renderer (`apps/desktop/src/liquid/`)**
  - Implement zero-allocation CPU SoA physics (`MAX_PARTICLES = 144`: 88 ring, 16 bridge, 40 droplet pool, 16×16 spatial hash, asymmetric hollow-ring potential, yielding viscoelastic edges, capillary cohesion/repulsion, XSPH viscosity, curl noise, transient droplet ejection/recapture, pointer splash/pull API).
  - Implement Pass 1 half-res instanced Wyvill splat FBO (`RGBA16F` probe + `RGBA8` fallback with unified non-negative velocity packing).
  - Implement Pass 2 full-res meniscus shader (`fwidth` AA, `∇φ` dome normal, Beer-Lambert crimson ramp, dual-phase Vlachos flow-advected internal micro-grain shimmer, dual-light wet specular + Schlick Fresnel, premultiplied alpha).
  - Implement 3 uniform theme presets (`Crimson Liquid`, `Obsidian Mercury`, `Neon Cyan` with 300 ms crossfade), all 6 lifecycle states (`Hidden` → `Appearing` → `Listening` → `Speaking` → `Processing` → `Dismissing`), `webglcontextlost`/`restored` recovery, Canvas2D fallback, and zero-CPU `rAF` suspension.
- [x] **2.4 Floating Live Caption Pill (`apps/desktop/src/overlay/`)**
  - Build imperative `TelemetryStore` (zero React 60 Hz re-renders) + glassmorphic caption pill (`backdrop-filter` isolated to pill node only).
  - Implement UAX #9 first-strong RTL/LTR detection, `unicode-bidi: plaintext` + `<bdi>` isolation, `\u200C`-safe word-entry animation, script-aware Draft styling (NO CSS italic on Persian), and silence auto-fade.
- [x] **2.5 Phase 2 Verification Gate**
  - Verify `overlay.html` gzip bundle `< 40 KB`, 60 fps telemetry reactivity with live mic + `MockSttEngine`, `< 5%` active CPU/GPU, `0.0%` CPU when hidden, crisp transparent edges over white & dark windows, and mixed Persian/English BiDi + ZWNJ rendering.

---

## Phase 3: Main Desktop Studio UI, Animations, History & System Tray

- [x] **3.1 Obsidian Design System, Shell & Motion Choreography (`apps/desktop/src/studio/`)**
  - Implement dark obsidian token theme, `216 px` collapsible sidebar rail with `layoutId` spring active indicator, `<LazyMotion features={domAnimation}>`, `<MotionConfig reducedMotion="user">`, and bottom telemetry status pill.
  - Lazy-load secondary views (`History`, `Model & Audio`, `Overlay & Shortcuts`) via `React.lazy()`.
- [x] **3.2 Live Studio View (Home)**
  - Mount shared `LiquidRingEngine` stage (`320 × 320 px`) with interactive idle `"Click to splash · Hold to pull"` pointer physics and seamless handoff to 60 Hz dictation mode (enforcing Single-Active-Canvas across Overlay & Studio).
  - Implement mic toggle bar with hotkey keycap, imperative 60 Hz level bar, latency badge, language/injection pills, editable auto-RTL/LTR Committed/Draft transcript workbench, Copy, Clear, and Save.
- [x] **3.3 Persistent SQLite FTS5 History Backend & View**
  - Implement `rusqlite` WAL database + FTS5 table with Persian character/digit folding (`ي→ی`, `ك→ک`, `٠-٩→۰-۹`) and IPC commands (`list_history`, `save_history_item`, `delete_history_item`, `restore_history_item`, `export_history`).
  - Implement History view with 80 ms debounced instant search, language filters, date grouping, `@tanstack/react-virtual` virtualized list, undoable delete (`restore_history_item`), and `.txt`/`.md`/`.json` export.
- [x] **3.4 Model & Audio View + Overlay & Shortcuts View**
  - Build Model & Audio view: model pack cards (`list_models`, `load_model`, `unload_model`, `import_model`), `cpal` mic selector + live 60 Hz VU meter (`start_mic_test`) with interactive VAD threshold marker, RNNoise toggle, language & Persian ZWNJ toggles (with live preview).
  - Build Overlay & Shortcuts view: global hotkey recorder + Wayland portal/CLI status, visual anchor preset selector + drag-unlock toggle, size/opacity/caption-fade controls, live theme swatches & reactivity slider, Linux renderer compatibility toggle, `forceTerminalPaste` toggle, and Injection Mode cards (`auto_type` / `clipboard_safe` / `overlay_only`), synchronizing settings across both windows via `vtot://config-updated`.
- [x] **3.5 System Tray, Single Instance & Close-to-Tray RAM Discipline**
  - Implement state-colored `TrayIconBuilder` menu (`Start/Stop Dictation`, `Open Studio`, `Injection Mode`, `Microphone`, `Quit`).
  - Enforce `tauri-plugin-single-instance` and destroy-Studio-WebView on close-to-tray so background overhead stays `36–50 MB`.
- [x] **3.6 Phase 3 Verification Gate**
  - Verify `index.html` `< 180 KB` gz, SQLite FTS5 Persian folding unit tests, peak RAM `< 100 MB` (both windows open), idle CPU `< 1%` in tray, zero external network requests, and full keyboard/reduced-motion accessibility.

---

## Phase 4: `TinyAsrEngine` (`fa.tzf.gz`) Adapter, Global Hotkeys & OS Live Injection

- [x] **4.1 `TinyAsrEngine` Integration (`crates/voice-core/src/stt/tinyasr_engine.rs`)**
  - Wire `tinyasr` crate behind `tinyasr-engine` feature; implement transparent `.tzf.gz` decompression (`flate2`) + `TZF7` header validation + SHA-256 disk cache in `$APP_CACHE/models/`.
  - Integrate companion `silero_vad.onnx` loader with explicit `SttError::MissingVadModel` guidance and `(physical_cores / 2).clamp(1, 4)` thread budget.
  - Map `tinyasr::Event::{Partial, Commit, Replace, Language, Eou}` into `RawSttEvent` and wire multi-pack hot-swapping (`fa.tzf.gz` + optional English `.tzf.gz`).
- [x] **4.2 Cross-Platform Global Hotkey Manager (`apps/desktop/src-tauri/src/hotkeys/`)**
  - Implement Windows & Linux X11 `tauri-plugin-global-shortcut` with Toggle & Push-to-Talk debounce (`Alt+Space` default).
  - Implement Linux Wayland `ashpd` (`org.freedesktop.portal.GlobalShortcuts`) integration + `$XDG_RUNTIME_DIR/vtot.sock` local IPC server and `vtot --toggle | --start | --stop` CLI trigger.
- [x] **4.3 Cross-Platform Sequential OS Text Injector (`apps/desktop/src-tauri/src/injector/`)**
  - Implement Thread 4 sequential `injector-worker` with 5-step atomic Clipboard-Swap protocol (binary/file-drop protection, Windows exclusion formats + Linux `x-kde-passwordManagerHint`, 150 ms modifier-release guard, configurable settle delay, sequence/hash-guarded restore).
  - Implement **Windows** backend: Win32 `SendInput` (`KEYEVENTF_UNICODE` UTF-16 + surrogates), terminal process detection (`Shift+Insert` / `Ctrl+Shift+V`), Clipboard-Swap fallback, and UIPI admin-window detection emitting `vtot://injection-notice`.
  - Implement **Linux X11** backend: `x11rb` `_NET_ACTIVE_WINDOW`/`WM_CLASS` terminal detection (`Ctrl+Shift+V` vs `Ctrl+V`) + Clipboard-Swap + XTest paste.
  - Implement **Linux Wayland** 4-tier auto-probing backend: `wtype` → Clipboard-Swap + `ydotool` paste → `libei`/RemoteDesktop portal → Clipboard-Only toast + GNOME unfocused-clipboard diagnostic via `vtot://injection-notice`.
- [x] **4.4 Phase 4 End-to-End Verification Gate**
  - Benchmark `fa.tzf.gz` cold & cached load times, steady-state RAM footprint (~46 MB model + `< 100 MB` app overhead), and end-to-end spoken-to-draft latency `< 300 ms`.
  - Verify live Persian (with ZWNJ `می‌شود`, `خانه‌ها`) + English dictation injection in browser inputs, code editors, and terminals on Linux and Windows, confirming clipboard contents are restored cleanly after every utterance.
