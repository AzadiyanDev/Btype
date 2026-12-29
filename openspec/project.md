# VtoT — Project Specification & Engineering Conventions

## 1. Purpose & Core Philosophy

**VtoT** is a next-generation, ultra-fast, ultra-lightweight **Real-Time Offline Voice-to-Text Desktop Application** targeting **Linux (X11 & Wayland)** and **Windows (10/11)** first, with a UI-agnostic Rust core architected from day one for **Android and iOS** mobile builds via `UniFFI`.

- **Live Streaming First:** Rather than "record → stop → wait → transcribe", VtoT performs **continuous, low-latency streaming speech recognition while the user speaks**, streaming tentative draft words to a floating audio-reactive overlay and injecting finalized words directly into the active OS cursor.
- **100% Local & Offline:** All audio capture, DSP, VAD, speech inference, text post-processing, transcription history, and typography assets execute strictly on-device with zero network calls or cloud telemetry.
- **Tiny-Model Efficiency:** Engineered around ultra-lightweight (~35 MB compressed, ~46 MB RAM) quantized local ASR packs (verified initial pack: `fa.tzf.gz` — Telegram `TinyASR` `TZF7` INT4 Zapformer for Persian + inline Latin) so startup and inference feel instantaneous on standard laptops without a dedicated GPU.
- **First-Class Persian (RTL) & English (LTR):** Native bidirectional text support, microsecond Persian typography normalization (idempotent ZWNJ / نیم‌فاصله rules), script-aware typography (`Vazirmatn` + `Inter` + `JetBrains Mono` bundled offline), and Unicode/ZWNJ-safe OS text injection.
- **Signature Visual Identity:** A frameless, transparent, always-on-top **WebGL2 Fluid-Metaball Liquid Ring Overlay** (defaulting to the flagship **Crimson Liquid** aesthetic) driven by 60 Hz real-time audio telemetry, paired with a calm, dark-first desktop studio accessible from the system tray.

---

## 2. Spec-Driven Development (SDD) via OpenSpec

This repository strictly follows **OpenSpec** conventions:

1. `openspec/project.md` — Global tech stack, engineering conventions, budgets, and cross-platform invariants.
2. `openspec/specs/<domain>/spec.md` — Canonical, living domain specifications (`architecture`, `audio-pipeline`, `streaming-stt`, `liquid-overlay`, `desktop-ui`).
3. `openspec/changes/<change-id>/` — Proposed feature/milestone changes containing `proposal.md`, `design.md`, and phased `tasks.md`.

**Mandatory SDD Rules:**
- Normative requirements use RFC 2119 keywords (`MUST`, `SHALL`, `SHOULD`, `MAY`) and verifiable `GIVEN / WHEN / THEN` scenarios.
- No implementation code SHALL contradict an active domain spec; any architectural or contract change MUST update the relevant spec first (or inside the same OpenSpec change proposal).
- Cross-spec identifiers (IPC commands, event channels, telemetry DTO fields, error codes, and CLI flags) MUST stay 100% aligned across all specs.

---

## 3. Tech Stack

| Layer | Technology | Rationale |
| :--- | :--- | :--- |
| **Workspace & Core Language** | Rust (Edition 2021, MSRV 1.80+, Cargo workspace) | Zero-GC real-time audio safety, SIMD inference speed, single codebase for desktop & mobile |
| **Audio Capture** | `cpal` (feature-gated behind `cpal-capture`) | Cross-platform desktop capture (WASAPI on Windows, ALSA/PipeWire/PulseAudio on Linux) |
| **Lock-Free Transport** | `ringbuf` (`HeapRb<f32>`), `crossbeam-channel` | Wait-free SPSC audio transport with zero allocations on OS audio callback |
| **DSP & Resampling** | `rubato` (`SincFixedIn<f32>`), `nnnoiseless` (RNNoise), `realfft` | Anti-aliased resampling, 48 kHz neural noise suppression, 512-pt 3-band 60 Hz FFT telemetry |
| **Primary STT Runtime** | `tinyasr` (pure Rust `TZF7` INT4 Zapformer + bundled Silero VAD) behind pluggable `SttEngine` trait | Native pure-Rust execution of `fa.tzf.gz` (~35.8 MB), built-in Silero VAD + EOU, ~46 MB RAM, zero C++/ONNX runtime bloat |
| **FFI Boundary** | `uniffi` (proc-macro scaffold in `crates/voice-ffi`) | Future zero-friction Kotlin (Android) and Swift (iOS) bindings |
| **Desktop Shell** | Tauri v2 (`apps/desktop/src-tauri`) | Minimal RAM footprint, native system tray, typed IPC `Channel`, multi-window transparency |
| **Desktop Frontend** | React 19 + TypeScript (strict) + Vite + Tailwind CSS v4 + Motion (`motion/react`) + Raw WebGL2 | Slim multi-entry bundle (`overlay.html` + `index.html`), native WebGL2 shader control, zero heavy 3D engine bloat |
| **Local Persistence** | SQLite (via `rusqlite` with FTS5) + JSON config store | Instant offline full-text history search with Persian normalization |

---

## 4. Performance & Quality Budgets

All changes MUST uphold these hard operational ceilings on a standard laptop (4-core CPU, integrated Intel UHD / AMD Radeon / Apple GPU, no discrete GPU):

| Metric | Hard Budget | Measurement Condition |
| :--- | :--- | :--- |
| **Idle CPU** | `< 1.0%` | App running in system tray; overlay hidden; mic closed |
| **Active Overlay CPU + GPU** | `< 5.0%` combined | Liquid Ring overlay visible & animating at 60 fps |
| **App Overhead RAM** | `< 100 MB` peak (`36–50 MB` typical tray + overlay) | Excludes ASR model weights (~46 MB loaded); Studio closed-to-tray releases WebView RAM |
| **Audio Callback Allocations** | `0` heap allocs, `0` mutexes, `0` syscalls in steady state | Thread 1 `cpal` RT callback |
| **DSP Pipeline Latency** | `<= 25 ms` | Capture + RNNoise (48 kHz) + Sinc 3:1 decimation (16 kHz) |
| **Perceived Draft Latency** | `< 300 ms` | Spoken syllable onset to visible `Draft` update in Overlay / Studio |
| **Post-Processor Latency** | `< 100 µs` (`O(n)` single-pass) | Per streaming partial or utterance commit |
| **Bundle Discipline** | `overlay.html < 40 KB` gz; `index.html < 180 KB` gz | Multi-entry Vite split; no Three.js, PixiJS, Electron, or heavy editor frameworks |

---

## 5. Cross-Platform & Accessibility Invariants

1. **Zero UI Coupling in `voice-core`:** `crates/voice-core` MUST NOT depend on Tauri, GTK, Win32, X11, Wayland, or clipboard crates. Mobile builds MUST compile `voice-core` + `voice-ffi` with `--no-default-features --features tinyasr-engine,rnnoise`.
2. **Linux X11 & Wayland First-Class Parity:**
   - Never assume X11-only APIs (`xdotool`, `XTest`, `tauri-plugin-global-shortcut`, `xdg_toplevel::set_position`) work on pure Wayland.
   - Always provide explicit capability probing, Wayland-native paths (`wtype`, `ydotool` clipboard-paste, `ashpd` GlobalShortcuts portal, `gtk-layer-shell`, `$XDG_RUNTIME_DIR/vtot.sock` CLI fallback), and clear non-blocking user diagnostics when a compositor restricts synthetic input.
3. **Windows Ergonomics & Focus Safety:**
   - Floating overlay MUST apply `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` and `"shadow": false` so it NEVER steals keyboard focus or paints a DWM rectangular shadow.
   - UIPI (elevated Admin windows blocking `SendInput`) MUST be detected and gracefully degraded to clipboard copy + toast notification.
4. **RTL / BiDi & Persian Script Fidelity:**
   - Auto-detect paragraph direction via Unicode UAX #9 first-strong character; isolate mixed English/Persian spans with `unicode-bidi: plaintext` and `<bdi>`.
   - NEVER apply CSS `italic` to Persian/Arabic text (breaks cursive glyph joining); distinguish Persian Draft text via reduced opacity + subtle dotted accent underline.
   - NEVER strip or split `\u200C` (ZWNJ) during tokenization or animation.
5. **Motion Accessibility:** Respect `prefers-reduced-motion` and `prefers-reduced-transparency` across both Studio and Overlay windows.

---

## 6. Code & Engineering Conventions

- **Rust:** `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, explicit typed error enums (`thiserror`) in library crates, zero `.unwrap()` / `.expect()` on runtime audio or user-data paths.
- **TypeScript:** Strict mode (`strict: true`, `noUncheckedIndexedAccess: true`), zero `any`, explicit DTO mirrors of Rust IPC types, zero React `useState` updates at 60 Hz (imperative ref/store reads for WebGL2 and VU meters).
- **Binary & IPC Naming:**
  - CLI executable: `vtot` (`vtot --toggle | --start | --stop`)
  - Local control socket (Linux): `$XDG_RUNTIME_DIR/vtot.sock`
  - Tauri event namespace: `vtot://<event-name>`
  - Linux defaults to holding Right Alt for push-to-talk. Toggle mode uses `Alt+Space`.
- **Testing:** Deterministic unit tests in `voice-core` covering ring-buffer overflow, 48→16 kHz DSP/RNNoise scaling, 300 ms pre-roll, 60 Hz FFT band math, Prefix-Lock & Sliding-Window stabilizers, and Persian ZWNJ/BiDi/voice-command rules—runnable in CI with `MockSttEngine` and zero audio hardware.
