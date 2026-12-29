# Change Proposal: `bootstrap-mvp` — VtoT Real-Time Offline Voice-to-Text Desktop MVP

## 1. Why

Existing desktop dictation tools largely follow a high-latency batch loop (*record → stop → wait → transcribe*), rely on heavyweight GPU/cloud models, mangle Persian (RTL + ZWNJ / نیم‌فاصله) text during OS keystroke injection, and ship jarring non-native UI chrome.

**VtoT** solves this by combining:
1. A UI-agnostic, mobile-ready **Rust 4-thread real-time audio & streaming STT core** (`crates/voice-core` + `crates/voice-ffi`) engineered around ultra-lightweight (~35 MB) local models.
2. Live **streaming transcription and append-only OS text injection** while speaking, with first-class Persian (RTL + idempotent ZWNJ) and English (LTR) support.
3. A signature, GPU-accelerated **WebGL2 Crimson Liquid Ring Overlay** driven at 60 Hz by real-time audio telemetry, paired with a minimalist dark-first **Tauri v2 Studio** living quietly in the system tray.

---

## 2. Verified Artifacts Inspected Prior to Spec Freeze

Before finalizing this proposal, both user-provided reference artifacts were inspected directly:

1. **Local 35 MB Persian Model (`fa.tzf.gz`, 35,815,690 bytes):**
   - Verified binary header inside gzip stream: **`TZF7`** (Telegram **`TinyASR`** pure-Rust INT4 quantized model pack, `arch = "zapformer"`, 4 encoder stacks `256/384/512/384`, 570 tensors, ~46 MB loaded RAM).
   - Verified vocabulary (`lang.0 = "fa"`): Full Persian alphabet, Persian digits (`۰-۹`), Persian punctuation (`،؛؟`), **native ZWNJ (`\u200C`)**, and **inline ASCII Latin (`a-zA-Z0-9`)**.
   - Runtime match: Pure-Rust `tinyasr` crate (`Files { asr, vad }`, `Models`, `Session::push(&[f32]) -> Vec<Event>` yielding `Partial { open, tail }`, `Commit`, `Replace`, `Language`, `Eou`). Requires companion `silero_vad.onnx`.
2. **Visual Reference Video (`Screencast From 2026-12-29 15-00-19.mp4`):**
   - Verified aesthetic: Glossy, dark-crimson viscous fluid ring/ribbon (`"Blood"` WebGL2 aesthetic) with organic breathing, elastic filament stretching/recoalescence, inward & outward orbiting glossy satellite droplets, deep ruby-to-black 3D meniscus absorption, crisp rose-white wet specular rim highlights, and fine flow-advected internal crimson micro-grain sparkle.

---

## 3. What Changes (Impacted Capabilities)

This bootstrap change establishes the full MVP across all five canonical domain specs:

| Capability Spec | Scope in `bootstrap-mvp` |
| :--- | :--- |
| [architecture/spec.md](../../specs/architecture/spec.md) | Cargo workspace (`voice-core`, `voice-ffi`, `apps/desktop`), UniFFI scaffold with `push_external_pcm`, typed Tauri v2 IPC commands/events/`Channel`, single-instance + `$XDG_RUNTIME_DIR/vtot.sock` CLI bridge |
| [audio-pipeline/spec.md](../../specs/audio-pipeline/spec.md) | `cpal` RT callback → `HeapRb<f32>` → 48 kHz `nnnoiseless` (×32768 scaled) → `rubato::SincFixedIn` 3:1 decimation to 16 kHz → 60 Hz HPF → 300 ms pre-roll → fast VAD gate → 512-pt FFT 60 Hz telemetry |
| [streaming-stt/spec.md](../../specs/streaming-stt/spec.md) | Pluggable `SttEngine`/`SttSession` trait, `MockSttEngine` (Phase 1), `TinyAsrEngine` for `fa.tzf.gz` + `silero_vad.onnx` (Phase 4), `LivePrefixLock` + `UtteranceCommit` + `SlidingWindowStabilizer`, idempotent Persian/English post-processor |
| [liquid-overlay/spec.md](../../specs/liquid-overlay/spec.md) | Frameless transparent overlay (`overlay.html`), 144-particle SoA viscoelastic physics + 2-pass WebGL2 metaball meniscus & dual-phase advected micro-grain shader, 3 themes (`Crimson Liquid` default), 6 visual lifecycle states, RTL/LTR floating caption pill |
| [desktop-ui/spec.md](../../specs/desktop-ui/spec.md) | Dark obsidian Studio (`index.html`), 4 compact views (Live Studio with interactive liquid playground, SQLite FTS5 History, Model & Audio, Overlay & Shortcuts), bundled offline fonts (`Vazirmatn`/`Inter`/`JetBrains Mono`), System Tray, cross-platform hotkeys (`Alt+Space`), Windows + Linux X11/Wayland OS text injection |

---

## 4. Non-Goals (Out of Scope for MVP)

- Compiling or packaging Android/iOS mobile app shells (only the `crates/voice-ffi` UniFFI boundary scaffold & compilation check are in scope for MVP).
- Cloud sync, cloud ASR APIs, user accounts, or online telemetry.
- Speaker diarization, audio file batch import, or custom wake-word spotting.
- macOS native injection/overlay support (architecture remains clean for future macOS addition, but MVP explicitly targets Linux X11/Wayland & Windows 10/11).

---

## 5. Success Criteria

1. `cargo test --workspace` passes with comprehensive unit/integration tests covering ring-buffer overflow, 48→16 kHz DSP & RNNoise scaling, 300 ms pre-roll, 60 Hz 3-band FFT accuracy, `LivePrefixLock` Persian holdback guard, `SlidingWindowStabilizer`, and Persian ZWNJ/BiDi/voice-command idempotency.
2. Overlay renders the Crimson Liquid Ring smoothly at 60 fps (`< 5%` combined CPU/GPU, `0%` when hidden) with transparent edges over dark and light desktop windows and auto-RTL/LTR captions.
3. App overhead stays `< 100 MB` RAM peak (`36–50 MB` typical tray + overlay, excluding ~46 MB model weights) and `< 1%` idle CPU.
4. End-to-end live dictation with `fa.tzf.gz` achieves `< 300 ms` perceived draft latency and injects clean Persian (with intact `\u200C` ZWNJ) and English text into external applications across Windows and Linux (X11/Wayland).

---

## 6. Open Confirmations Requested Before Phase 1 Implementation

1. **Model Pack & Companion Files:** Confirm `TinyASR` (`tinyasr` Rust crate) as the Phase 4 production backend for `fa.tzf.gz`, and let us know:
   - Whether you already have a local copy of `silero_vad.onnx` (required by `tinyasr::Session`) or want VtoT to bundle/download it during setup.
   - Whether you want a second English/multilingual `.tzf.gz` pack (e.g., `en.tzf.gz` / `en-ru-uk.tzf.gz`) configured alongside `fa.tzf.gz`, or Persian + inline Latin via `fa.tzf.gz` first.
2. **Primary Local Linux Test Target:** Confirm your desktop session (X11 vs. Wayland + compositor such as GNOME, KDE, Hyprland, or Sway) so Phase 2 overlay and Phase 4 injection smoke tests prioritize your exact environment.
3. **Workspace Disk Headroom Note:** `/mnt/Projects` currently reports ~956 MB free space; Rust (`target/`) and Node (`node_modules/`) builds for Tauri v2 typically require 3–6 GB (or setting `CARGO_TARGET_DIR` on a partition with more free space) before Phase 1 compilation begins.
