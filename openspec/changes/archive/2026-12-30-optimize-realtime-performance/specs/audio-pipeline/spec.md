## ADDED Requirements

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
