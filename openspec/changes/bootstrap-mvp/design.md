# Technical Design: `bootstrap-mvp`

## 1. System Architecture Overview

```mermaid
flowchart LR
    subgraph VoiceCore["crates/voice-core (Pure Rust, UI-Agnostic)"]
        T1["Thread 1: cpal RT Capture\n(0 allocs, stack downmix)"]
        RB1(("HeapRb #1\n500-1024ms"))
        T2["Thread 2: DSP + Fast VAD\n48kHz RNNoise -> Sinc 3:1 -> 16kHz\n60Hz HPF + 300ms Pre-Roll + 512-FFT"]
        RB2(("HeapRb #2\n4.1s @ 16kHz"))
        T3["Thread 3: SttWorker\nSttEngine (TinyASR / Mock)\nPrefix-Lock + Persian PostProc"]
        T1 -->|"wait-free push"| RB1
        RB1 -->|"skip stale over 250ms"| T2
        T2 -->|"wake min 512 samples"| RB2
        RB2 --> T3
    end

    subgraph FFI["crates/voice-ffi"]
        UniFFI["UniFFI Surface\nVoiceEngineHandle\npush_external_pcm()"]
    end

    subgraph Desktop["apps/desktop (Tauri v2)"]
        T4["Thread 4: Coordinator & Injector\nSQLite FTS5 + Hotkeys + Tray\nSequential OS Injector"]
        Overlay["overlay.html (max 40KB gz)\nWebGL2 Liquid Ring + Caption Pill"]
        Studio["index.html (max 180KB gz)\n4-View Dark Obsidian Studio"]
    end

    T2 -.->|"60Hz lossy Channel (AudioTelemetryDto)"| Overlay
    T2 -.->|"60Hz lossy Channel (when open)"| Studio
    T3 -->|"bounded crossbeam (cap 256)"| T4
    T4 -->|"vtot://transcript-update"| Overlay
    T4 -->|"vtot://transcript-update"| Studio
    T4 -->|"Auto-Type / 5-Step Clipboard-Swap"| OS["Active OS Cursor\n(Win32 / X11 / Wayland)"]
    UniFFI -.-> VoiceCore
```

---

## 2. Key Architectural Decisions (ADRs)

### ADR-001: 48 kHz RNNoise Before Anti-Aliased 3:1 Sinc Decimation
- **Context:** `nnnoiseless` (RNNoise) neural weights are strictly trained for **48,000 Hz** in exact **480-sample (10 ms)** frames and expect `i16`-scaled `f32 ∈ [-32768.0, 32767.0]`. Conversely, `tinyasr` requires **16,000 Hz** normalized `f32 ∈ [-1.0, 1.0]`. Meanwhile, `rubato::FastFixedIn` performs polynomial interpolation without an anti-aliasing low-pass filter, folding 8–24 kHz sibilants and fan noise into speech formants.
- **Decision:** Run `sr_in → 48 kHz` (`SincFixedIn`, zero-cost passthrough at native 48 kHz) → scale `×32768` → `nnnoiseless::DenoiseState::process_frame` (with 1-frame zero warm-up) → scale `÷32768` → `rubato::SincFixedIn` (`chunk_size = 480`, `sinc_len = 64`, `f_cutoff = 0.90`, `BlackmanHarris2`, group delay `0.67 ms`) → 60 Hz 2nd-order Butterworth HPF. Auto-bypass RNNoise when `sr_in < 24,000 Hz` (e.g., Bluetooth HFP 16 kHz).
- **Consequence:** Total DSP latency stays `~21–22 ms` with crisp Persian sibilants (`س`/`ش`/`چ`) and zero aliasing or RNNoise muting bugs.

### ADR-002: Avoiding Duplicate Silero VAD ONNX Instances
- **Context:** `tinyasr::Session` embeds and evaluates `silero_vad.onnx` alongside its End-of-Utterance (`Eou`) head. Spawning a second Silero ONNX session in Thread 2 would double VAD CPU/RAM overhead and introduce mismatched speech boundaries.
- **Decision:** Thread 2 executes a `< 50 µs` fast energy + `rnnoise_vad` gate (driving 60 Hz UI `vad_active` telemetry and 300 ms pre-roll trigger during standby), while Thread 3 delegates authoritative neural segmentation & `Eou` detection to `TinyAsrEngine`'s built-in Silero VAD.

### ADR-003: Lifetime-Safe `SttEngine::create_session<'a>(&'a self)` for `tinyasr`
- **Context:** `tinyasr::Session<'a>` borrows `&'a tinyasr::Models`. Storing both in a single struct naively would require `unsafe` self-referential code.
- **Decision:** Thread 3 holds `Arc<dyn SttEngine>` outside the session loop and opens `let mut session = engine.create_session(&cfg)?;` inside a local block per recording session. `TinyAsrEngine` caches decompressed `fa.tzf` (validated via `TZF7` magic + SHA-256) under `$APP_CACHE/models/` to eliminate ~35 MB gunzip overhead on warm starts, and caps inference threads at `(physical_cores / 2).clamp(1, 4)`.

### ADR-004: Append-Only OS Cursor Injection with Persian Prefix Holdback Guard
- **Context:** Synthetic Backspace corrections fail unpredictably across external OS apps (user cursor movement, differing grapheme deletion for Persian + `\u200C`, terminal quirks). Simultaneously, naive live word-by-word injection breaks Persian prefixes (`می` + `روم` → `می‌روم`) and 2-word voice commands (`خط` + `جدید` → `\n`).
- **Decision:**
  - External OS injection is strictly **append-only** (`Replace` updates Studio/History only, never external OS cursors).
  - `LivePrefixLock` requires 2 consecutive byte-identical `Partial.open` frames (`lag_words = 1`) AND holds back trailing `"می"`, `"نمی"`, and multi-word command prefixes until the next word stabilizes.
  - `Clipboard-Safe` defaults to `UtteranceCommit` (injecting cleanly on `Commit`/`finish()` while streaming full live `Partial` to the overlay) with optional `LivePrefixLock` + 300 ms batch coalescing.

### ADR-005: CPU SoA Physics (`Float32Array`) + 2-Pass WebGL2 Metaball Rendering
- **Context:** WebGL2 ping-pong transform-feedback physics introduces float-FBO portability pitfalls across Mesa/WebKitGTK/WebView2 and prevents instant pointer interaction without stalling `gl.readPixels`.
- **Decision:** Simulate `MAX_PARTICLES = 144` (`88` ring + `16` filament bridge + `40` droplet pool) in pre-allocated JS `Float32Array`s using a 16×16 spatial hash (`0.08–0.18 ms/frame`, zero GC). Render in exactly 2 draw calls:
  1. **Pass 1 (Half-Res FBO):** Instanced Wyvill cubic-quartic metaball splats (`w = (1 - q)^3`) packing strictly non-negative `(w, w*(0.5+0.5*vx), w*(0.5+0.5*vy), w*exc) * uFieldScale` (`RGBA16F` primary, seamless `RGBA8` fallback).
  2. **Pass 2 (Full-Res Screen Triangle):** Early-out on `phi < tau - 0.14`, `fwidth` AA edge, `∇φ` dome normal, Beer-Lambert crimson meniscus ramp, dual-phase Vlachos flow-advected internal micro-grain shimmer, dual-light wet specular + Schlick Fresnel, premultiplied alpha output.
- **Consequence:** Stays well under `< 5%` integrated GPU/CPU at 60 fps (`< 1.5 MB` VRAM) and halts `rAF` completely (`0.0%`) when hidden.

### ADR-006: Multi-Entry Vite Split & Studio Close-to-Tray WebView Release
- **Context:** Two heavy React WebViews running simultaneously can easily exceed the `< 100 MB` app overhead RAM ceiling.
- **Decision:** Split Vite into `overlay.html` (`< 40 KB` gz — `LiquidRingEngine` + lightweight Caption Pill only, `~22–32 MB` RSS) and `index.html` (`< 180 KB` gz, lazy-loaded tabs, `~35–48 MB` RSS). Closing Studio destroys the Studio WebView while keeping the Rust core (`14–18 MB`) and Tray alive (`36–50 MB` typical tray + active overlay; `71–98 MB` peak dual-window).

### ADR-007: Linux NVIDIA vs. Mesa DMABuf & Wayland Layer-Shell/Portal Ergonomics
- **Context:** Unconditionally forcing `WEBKIT_DISABLE_DMABUF_RENDERER=1` fixes NVIDIA + Wayland crashes but breaks Mesa transparent damage-rect compositing. Similarly, `tauri-plugin-global-shortcut` and `xdg_toplevel::set_position` do not function on pure Wayland.
- **Decision:** Auto-enable `WEBKIT_DISABLE_DMABUF_RENDERER=1` ONLY when proprietary NVIDIA (`/sys/module/nvidia`) or user Compatibility Mode is detected (overridable via `VTOT_DMABUF_MODE`). Use `ashpd` (`org.freedesktop.portal.GlobalShortcuts`) + `$XDG_RUNTIME_DIR/vtot.sock` (`vtot --toggle`) for Wayland shortcuts and optional `gtk-layer-shell` (`Layer::Overlay`, `KeyboardMode::None`) for pinned Wayland overlay placement.

---

## 3. Data Schemas & Persistence

### 3.1 SQLite History Schema (`$APP_DATA/history.db`, WAL Mode)

```sql
CREATE TABLE IF NOT EXISTS transcripts (
    id              TEXT PRIMARY KEY,          -- UUIDv7 (time-sortable)
    created_at_ms   INTEGER NOT NULL,
    duration_ms     INTEGER NOT NULL,
    language        TEXT NOT NULL,             -- 'fa' | 'en' | 'mixed'
    model_id        TEXT NOT NULL,             -- e.g. 'tinyasr-fa-tzf7'
    injection_mode  TEXT NOT NULL,             -- 'auto_type' | 'clipboard_safe' | 'overlay_only'
    raw_text        TEXT NOT NULL,
    formatted_text  TEXT NOT NULL,
    search_folded   TEXT NOT NULL,             -- Arabic ي/ك -> Persian ی/ک + digit-folded
    word_count      INTEGER NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS transcripts_fts USING fts5(
    search_folded,
    formatted_text,
    content='transcripts',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE INDEX IF NOT EXISTS idx_transcripts_created ON transcripts(created_at_ms DESC);
```

### 3.2 User Configuration Schema (`$APP_CONFIG/config.json`)

```json
{
  "version": 1,
  "audio": {
    "deviceId": null,
    "rnnoiseEnabled": true,
    "vadSensitivity": 0.5,
    "vadHangoverMs": 400,
    "autoStopSilenceMs": 0
  },
  "stt": {
    "activeModelId": "tinyasr-fa-tzf7",
    "languageMode": "fa",
    "threads": 0,
    "zwnjEnabled": true,
    "zwnjAstAfterHe": true,
    "digitPolicy": "preserve_model",
    "voiceCommandsEnabled": true
  },
  "overlay": {
    "theme": "crimson_liquid",
    "sizePreset": "standard",
    "anchor": "bottom_center",
    "customAnchor": null,
    "opacity": 0.96,
    "reactivity": 1.0,
    "showCaption": true,
    "captionFadeDelayMs": 3500,
    "rendererCompatibilityMode": false
  },
  "shortcuts": {
    "toggleDictation": "Alt+Space",
    "pushToTalk": null,
    "mode": "toggle"
  },
  "injection": {
    "mode": "clipboard_safe",
    "commitGranularity": "auto",
    "forceTerminalPaste": false,
    "clipboardRestoreDelayMs": null
  }
}
```
> *Note:* `injection.commitGranularity` accepts `"auto" | "live_prefix_lock" | "utterance_commit"`. `injection.clipboardRestoreDelayMs: null` resolves to the platform default (`120 ms` on Windows/X11, `180 ms` on Wayland; explicit override range `60–400 ms`). `audio.vadSensitivity` (`0.0–1.0`) maps linearly to `configured_dbfs = -58.0 + (1.0 - sensitivity) * 26.0` (`0.5 → -45.0 dBFS`).

---

## 4. Phased Verification Strategy

| Phase | Verification Gate |
| :--- | :--- |
| **Phase 1** | `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p voice-core` (DSP, RNNoise scaling, pre-roll, FFT bands, stabilizers, Persian ZWNJ/commands, `MockSttEngine`), `cargo check -p voice-ffi` |
| **Phase 2** | `overlay.html` `< 40 KB` gz, 60 fps WebGL2 frame budget (`physics < 0.5 ms`, 2 draw calls), visual verification of Crimson Liquid + themes + RTL/LTR pill, `0%` CPU in `Hidden` state |
| **Phase 3** | `index.html` `< 180 KB` gz, SQLite FTS5 Persian search unit tests, Studio close-to-tray RAM release (`< 100 MB` peak), zero network requests under offline CSP |
| **Phase 4** | Real `fa.tzf.gz` + `silero_vad.onnx` streaming latency `< 300 ms`, live Persian ZWNJ + English injection across target OS windows & terminals, UIPI / Wayland fallback diagnostics verified |
