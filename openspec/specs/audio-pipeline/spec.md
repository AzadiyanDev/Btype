# Specification: Real-Time Audio Capture, DSP, VAD & 60 Hz Telemetry Pipeline

## Purpose

This specification defines the lock-free, low-latency audio ingestion and signal-processing stages inside `crates/voice-core` (Threads 1 and 2 of the 4-thread real-time pipeline), ensuring zero heap allocations on the OS audio callback, clean 48 kHz neural noise suppression, anti-aliased 16 kHz resampling, zero-clipping 300 ms pre-roll, hybrid VAD gating, and deterministic 60 Hz audio telemetry.

---

## Requirements

### Requirement: Lock-Free Real-Time Audio Capture (Thread 1)
The capture thread (`cpal` callback when `cpal-capture` is enabled) SHALL ingest raw microphone frames in any OS sample format (`F32`, `I16`, `U16`, `I32`) and channel count, normalize to mono `f32 ∈ [-1.0, 1.0]`, and push samples into a lock-free SPSC ring buffer (`ringbuf::HeapRb<f32>`).

#### Hard Real-Time Invariants
- **Zero heap allocations** inside the audio callback (multi-channel downmixing uses a fixed stack buffer `[f32; 1024]`).
- **Zero locks, mutexes, blocking syscalls, panics, or logging** inside the audio callback.
- **Ring Buffer #1 Sizing:** `capacity = (sr_in / 2).next_power_of_two().max(16_384)` (500–1024 ms capacity; e.g., `32,768` samples = 128 KiB at 48 kHz).
- **Wait-Free Overflow Semantics:**
  - Producer (Thread 1) executes wait-free `push_slice`; if fewer samples fit, excess newest samples are dropped and counted via `producer_dropped_samples: AtomicU64` (`Ordering::Relaxed`).
  - Consumer (Thread 2), upon waking with backlog `> sr_in / 4` (> 250 ms), executes `cons.skip(excess)` down to `<= 40 ms` backlog (drop-oldest staleness recovery) and increments `consumer_stale_dropped_samples: AtomicU64`.
- **Wait-Free Wakeup:** Thread 2 parks behind an atomic flag (`consumer_parked: AtomicBool`); Thread 1 triggers a wake signal ONLY when `consumer_parked.swap(false, Ordering::AcqRel) == true`.

#### Scenario: Audio Device Hot-Plug or Bluetooth Profile Switch
- **GIVEN** an active dictation session on a 48 kHz Bluetooth headset
- **WHEN** the OS switches profiles (e.g., A2DP 48 kHz → HFP 16 kHz) or disconnects the microphone and `cpal` invokes its stream error callback
- **THEN** the callback SHALL set an atomic fault flag and emit a non-blocking `DeviceFault` control signal
- **AND** the pipeline supervisor SHALL tear down and re-open the default input stream cleanly, resetting resampler and filter state without crashing.

---

### Requirement: Order-Correct DSP Chain — 48 kHz RNNoise + Anti-Aliased 16 kHz Resampling (Thread 2)
The DSP worker thread SHALL convert incoming mono `f32` audio into clean **16,000 Hz mono `f32`** PCM with total DSP latency `<= 25 ms`, obeying strict sample-rate and amplitude invariants for `nnnoiseless` (RNNoise) and `rubato`.

#### Mandatory DSP Stage Ordering
1. **When `rnnoise_enabled == true` AND `sr_in >= 24_000`:**
   - **Stage A (`sr_in → 48,000 Hz`):**
     - If `sr_in == 48_000`: zero-cost passthrough.
     - Otherwise (e.g., 44.1 kHz, 96 kHz): `rubato::SincFixedIn<f32>` (`sinc_len = 64`, `f_cutoff = 0.92`, `WindowFunction::BlackmanHarris2`, `oversampling_factor = 128`, `InterpolationType::Linear`) writing into pre-allocated buffers (`process_into_buffer`) and feeding a fixed 480-sample FIFO.
   - **Stage B (RNNoise @ 48,000 Hz):**
     - Consume exact **`DenoiseState::FRAME_SIZE = 480`** (10.0 ms) frames.
     - **Amplitude Scaling Invariant:** Pre-scale input by `× 32768.0` (clamped `[-32768.0, 32767.0]`) before `DenoiseState::process_frame`, and post-scale output by `÷ 32768.0` (clamped `[-1.0, 1.0]`) afterward.
     - **Warm-Up Pop Suppression:** Execute a 1-frame zero warm-up (or discard frame 0 MDCT fade-in) on every session start.
     - Capture the returned `rnnoise_vad: f32 ∈ [0.0, 1.0]` probability for Stage 3 fast gating.
   - **Stage C (Anti-Aliased 3:1 Decimation `48,000 → 16,000 Hz`):**
     - `rubato::SincFixedIn<f32>` (`chunk_size = 480`, `sinc_len = 64`, group delay `0.67 ms`, `f_cutoff = 0.90`, `WindowFunction::BlackmanHarris2`, `oversampling_factor = 64`, `InterpolationType::Linear`).
     - `rubato::FastFixedIn` SHALL NOT be used for downsampling because it lacks an anti-aliasing low-pass filter.
2. **When `rnnoise_enabled == false` OR `sr_in < 24_000` (e.g., 16 kHz HFP mic):**
   - Auto-bypass RNNoise (reporting `rnnoise_active = false` in telemetry) and apply single-stage `SincFixedIn<f32>` directly from `sr_in → 16,000 Hz` (or passthrough if `sr_in == 16,000`).
3. **Stage D (DC Blocker / Subsonic High-Pass @ 16,000 Hz):**
   - Apply a 2nd-order Butterworth HPF at `60 Hz` (`Q = 0.7071`) to strip DC offset, 50/60 Hz mains hum, and desk thumps without attenuating voice fundamentals (`>= 80 Hz`).

#### Scenario: RNNoise Amplitude Scaling Integrity
- **GIVEN** a normalized `-18 dBFS` Persian speech sine/voiced test waveform at 48 kHz with `rnnoise_enabled = true`
- **WHEN** processed through Stage B (`nnnoiseless`)
- **THEN** the pre-scaling (`× 32768.0`) and post-scaling (`÷ 32768.0`) SHALL preserve speech RMS within `±3 dB` and report `rnnoise_vad > 0.5` (never muting speech as sub-floor silence).

#### Scenario: Session Boundary Reset
- **GIVEN** a completed dictation session followed by a new session
- **WHEN** `start_session` executes
- **THEN** Thread 2 SHALL reset `SincFixedIn`, `DenoiseState`, HPF state, pre-roll circular buffer, and EMA telemetry accumulators so zero audio leaks between sessions.

---

### Requirement: 300 ms Pre-Roll Buffer & Hybrid VAD Gating
The DSP thread SHALL maintain a continuous 300 ms circular pre-roll buffer at 16 kHz and use a two-tier VAD strategy that avoids running duplicate Silero ONNX runtimes.

#### Specifications
- **Pre-Roll Circular Buffer:** Fixed pre-allocated `[f32; 4800]` (exact 300.0 ms @ 16 kHz). Continuously written while listening in standby/gated state. Upon `Listening → Speaking` onset, the oldest-to-newest valid samples (`<= 4800`) SHALL be drained into Ring Buffer #2 immediately before the triggering frame, then cleared so zero samples are duplicated.
- **Ring Buffer #2 (Thread 2 → Thread 3):** Lock-free `HeapRb<f32>` of capacity `65,536` samples (4.096 s @ 16 kHz). Thread 3 wakes whenever `>= 512` samples (32.0 ms, matching `silero_vad.onnx`'s native window) are queued.
- **Hybrid VAD Division of Responsibility:**
  - **Thread 2 Fast Gate (`< 50 µs`/frame):** Combines `rnnoise_vad` (when active) with an adaptive RMS dBFS noise-floor detector (`threshold = max(configured_dbfs, noise_floor + 8 dB)`, `400 ms` hangover), where `audio.vadSensitivity ∈ [0.0, 1.0]` maps linearly via `configured_dbfs = -58.0 + (1.0 - vadSensitivity) * 26.0` (default `0.5` → `-45.0 dBFS`; higher sensitivity lowers the dBFS trigger floor). Drives real-time `vad_active` telemetry, standby pre-roll gating (keeping STT thread at 0% CPU during silence when gated), and optional silence auto-stop.
  - **Thread 3 Authoritative Neural VAD:** Delegates speech/silence segmentation and End-of-Utterance (`Eou`) detection to the active `SttEngine`'s built-in Silero VAD (when `capabilities().built_in_vad == true`, as in `TinyAsrEngine`), or a single shared Silero VAD instance when a non-VAD engine is loaded.

#### Scenario: First-Syllable Plosive Preservation
- **GIVEN** the pipeline is in `Listening` standby with continuous 300 ms pre-roll armed
- **WHEN** the speaker begins an utterance with a soft voiceless consonant (e.g., Persian `پ` / `س` / `ش`)
- **THEN** upon VAD onset detection, the preceding 300 ms of buffered 16 kHz audio SHALL precede the trigger frame into Thread 3 without clipping the initial syllable or duplicating samples.

---

### Requirement: 60 Hz Audio Telemetry Extraction
The DSP thread SHALL compute normalized RMS amplitude and 3-band spectral energy at an exact drift-free **60.000 Hz** rate and publish `AudioTelemetryDto` via a non-blocking lossy mailbox.

#### Exact Mathematical Contract
- **Hop Cadence:** Repeating 3-step Bresenham hop schedule `[267, 267, 266]` samples @ 16 kHz (`800 samples / 50 ms = 60.000 Hz` exact).
- **Spectral Analysis (`realfft` 512-pt Real FFT with Periodic Hann Window):**
  - Sliding 512-sample (32 ms) window; bin spacing `Δf = 31.25 Hz` (257 bins `k = 0..=256`).
  - **Low (`60–300 Hz`):** bins `k = 2..=10` (`62.5–312.5 Hz`).
  - **Mid (`300–2000 Hz`):** bins `k = 11..=64` (`343.75–2000.0 Hz`).
  - **High (`2000–7500 Hz`):** bins `k = 65..=240` (`2031.25–7500.0 Hz`).
  - Band energy converted to dBFS (`20 * log10(E_b + 1e-7)`), mapped linearly from `[-60.0, -6.0]` dBFS to `[0.0, 1.0]`, clamped, and perceptually shaped via `x.powf(0.8)`.
- **RMS & Clipping:**
  - Hop RMS mapped linearly from `[-55.0, -6.0]` dBFS to `[0.0, 1.0]`.
  - `clipped = hop.iter().any(|s| s.abs() >= 0.99)`.
- **Asymmetric EMA Smoothing (`dt = 16.67 ms`):**
  - Attack (`target > prev`): `τ_attack = 15 ms` (`α = 0.671`).
  - Release (`target <= prev`): `τ_release = 110 ms` (`α = 0.141`).

#### Scenario: Pure Tone Spectral Band Separation
- **GIVEN** synthetic `-12 dBFS` sine waves injected into Thread 2 at `150 Hz`, `1000 Hz`, and `4500 Hz` respectively
- **WHEN** 60 Hz telemetry frames are collected after EMA settling (`>= 100 ms`)
- **THEN** the `150 Hz` tone SHALL dominate `low` (`> 0.6` while `mid, high < 0.1`), `1000 Hz` SHALL dominate `mid`, and `4500 Hz` SHALL dominate `high`.

### Requirement: Zero-Clip Session Stop & Low-Latency Pipeline Wakeups
`CorePipeline` SHALL drain Ring Buffer #1 and flush `DspChain` on `stop_session()` before invoking `SttSession::finish()`, wake Thread 3 via atomic park/unpark on `640`-sample (`40 ms`) frames, reuse warm DSP/telemetry state across sessions, cache `AudioConfig` via version counter with zero per-frame clones, and deliver all critical `StateChanged`, `Error`, and committed `Transcript` events without silent channel drops.

#### Scenario: Zero-Clip Session Stop Drains Buffered Tail Audio
- **GIVEN** the user speaks up to the instant Push-to-Talk is released
- **WHEN** `CorePipeline::stop_session()` executes
- **THEN** capture SHALL halt first, Thread 2 SHALL drain remaining Ring Buffer #1 samples and flush `DspChain` into Ring Buffer #2, and only afterward SHALL Thread 3 invoke `SttSession::finish()`.

### Requirement: Glitch-Free VAD State Emissions & Built-In VAD Passthrough
Thread 2 SHALL emit `StateChanged(Speaking / Listening)` strictly when `TelemetryExtractor` produced at least one new 60 Hz frame (`frames_emitted > 0`) and SHALL stream 16 kHz audio directly to Thread 3 without `FastVadGate` withholding whenever `capabilities().built_in_vad == true`.

#### Scenario: Speaking Under 48 kHz RNNoise Emits Zero Spurious State Toggles
- **GIVEN** continuous voiced speech at 48 kHz with RNNoise active (`160` samples/tick vs `267` samples/telemetry hop)
- **WHEN** intermediate DSP ticks emit zero new telemetry frames
- **THEN** Thread 2 SHALL NOT emit spurious `StateChanged(Listening)` toggles between telemetry hops.
