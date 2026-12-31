# Specification: Architecture, Monorepo Workspace, FFI & IPC Contract

## Purpose

This specification defines the Cargo workspace topology, crate boundaries, mobile FFI boundary (`crates/voice-ffi`), Tauri v2 desktop bridge (`apps/desktop`), typed IPC contract, and cross-platform capability isolation rules.

---

## Requirements

### Requirement: Monorepo Workspace Layout
The repository SHALL be organized as a Cargo workspace separating UI-agnostic voice processing, mobile FFI bindings, and the Tauri v2 desktop application.

```text
VtoT/
├── Cargo.toml                        # Workspace root (resolver = "2")
├── openspec/                         # Spec-Driven Development source of truth
│   ├── project.md
│   ├── specs/
│   │   ├── architecture/spec.md
│   │   ├── audio-pipeline/spec.md
│   │   ├── streaming-stt/spec.md
│   │   ├── liquid-overlay/spec.md
│   │   └── desktop-ui/spec.md
│   └── changes/
│       └── bootstrap-mvp/
│           ├── proposal.md
│           ├── design.md
│           └── tasks.md
├── crates/
│   ├── voice-core/                   # Pure Rust audio, DSP, VAD, STT, stabilizer, post-processor
│   └── voice-ffi/                    # UniFFI mobile boundary scaffold (Android / iOS)
└── apps/
    └── desktop/                      # Tauri v2 desktop app (Linux & Windows)
        ├── package.json
        ├── index.html                # Main Studio entry
        ├── overlay.html              # Slim Overlay entry
        ├── src/                      # Shared TS engine, Overlay UI, Studio UI
        └── src-tauri/                # Rust Tauri backend, OS text injector, hotkeys, tray, SQLite
```

#### Scenario: Core Crate Purity & Dependency Isolation
- **GIVEN** the `crates/voice-core/Cargo.toml` manifest
- **WHEN** its dependency tree is inspected
- **THEN** it SHALL contain zero UI, windowing, Tauri, GTK, Win32, X11, Wayland, or clipboard dependencies
- **AND** OS microphone capture via `cpal` SHALL be gated behind the Cargo feature `cpal-capture` (enabled by default for desktop, disableable for mobile targets).

---

### Requirement: Mobile-Ready FFI Boundary (`crates/voice-ffi`)
The `crates/voice-ffi` crate SHALL expose a flat, idiomatic `UniFFI` proc-macro boundary wrapping `voice-core` without generic types, lifetime parameters, or untyped JSON blobs across the FFI border.

#### Canonical FFI Types & Methods
- **Records (`#[derive(uniffi::Record)]`):** `VoiceCoreConfig`, `AudioTelemetryDto`, `TranscriptDeltaDto`, `PostProcConfigDto`, `ModelInfoDto`.
- **Enums (`#[derive(uniffi::Enum)]` / `#[derive(uniffi::Error)]`):** `PipelineStateDto`, `DictationModeDto`, `VoiceCoreErrorDto`.
- **Callback Interface (`#[uniffi::export(callback_interface)] pub trait VoiceEventListener: Send + Sync`):**
  - `on_telemetry(&self, telemetry: AudioTelemetryDto)`
  - `on_transcript(&self, delta: TranscriptDeltaDto)`
  - `on_state_changed(&self, state: PipelineStateDto)`
  - `on_error(&self, error: VoiceCoreErrorDto)`
- **Handle Object (`#[derive(uniffi::Object)] pub struct VoiceEngineHandle`):**
  - `new(config: VoiceCoreConfig, listener: Box<dyn VoiceEventListener>) -> Result<Arc<Self>, VoiceCoreErrorDto>`
  - `start_session(&self, mode: DictationModeDto) -> Result<(), VoiceCoreErrorDto>`
  - `stop_session(&self) -> Result<(), VoiceCoreErrorDto>`
  - `cancel_session(&self) -> Result<(), VoiceCoreErrorDto>`
  - `push_external_pcm(&self, samples: Vec<f32>, sample_rate_hz: u32, channels: u16) -> Result<(), VoiceCoreErrorDto>`
  - `update_postproc_config(&self, config: PostProcConfigDto) -> Result<(), VoiceCoreErrorDto>`
  - `shutdown(&self)`

#### Scenario: External Mobile Audio Ingestion
- **GIVEN** an Android (Oboe/`AudioRecord`) or iOS (`AVAudioEngine`) host owning native Bluetooth/audio-session routing
- **WHEN** the host calls `VoiceEngineHandle::push_external_pcm(samples, sample_rate_hz, channels)`
- **THEN** `voice-core` SHALL route those samples through the exact same DSP, RNNoise, 300 ms pre-roll, VAD, 60 Hz telemetry, STT, stabilizer, and Persian post-processor pipeline as desktop `cpal` capture.

---

### Requirement: Typed Tauri v2 IPC Contract (`apps/desktop`)
All communication between `apps/desktop/src-tauri` and the TypeScript frontend SHALL use strictly typed commands, events, and a dedicated Tauri v2 `Channel` for high-frequency telemetry.

#### Canonical Shared DTOs
```rust
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PipelineStateDto {
    Idle,
    Listening,
    Speaking,
    Processing,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTelemetryDto {
    pub timestamp_ms: u64,
    pub rms: f32,            // [0.0, 1.0] EMA-smoothed normalized level
    pub low: f32,            // [0.0, 1.0] 60–300 Hz band energy
    pub mid: f32,            // [0.0, 1.0] 300–2000 Hz band energy
    pub high: f32,           // [0.0, 1.0] 2000–7500 Hz band energy
    pub vad_active: bool,
    pub clipped: bool,
    pub rnnoise_active: bool,
    pub state: PipelineStateDto,
    pub latency_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptDeltaDto {
    pub session_id: String,
    pub utterance_id: u64,
    pub committed_delta: Option<String>, // Newly finalized text ready to inject
    pub full_committed: String,          // Full committed text for current session
    pub draft_open: String,              // Re-decoded higher-stability draft tail
    pub draft_tail: String,              // Lowest-latency tentative streaming words
    pub detected_language: Option<String>,
    pub is_replace: bool,                // True when final full-context Replace occurred (Studio/History only)
    pub latency_ms: u32,
}
```

#### Canonical Tauri Commands (`invoke`)
| Command | Signature | Purpose |
| :--- | :--- | :--- |
| `subscribe_telemetry` | `(on_event: Channel<AudioTelemetryDto>) -> Result<(), AppError>` | Attaches a targeted 60 Hz telemetry stream for the calling window |
| `start_dictation` | `(source: DictationSource) -> Result<(), AppError>` | Starts capture & streaming session (`hotkey`, `tray`, `studio`, `cli`) |
| `stop_dictation` | `() -> Result<(), AppError>` | Stops capture, triggers `finish()` finalization, flushes pending commit |
| `cancel_dictation` | `() -> Result<(), AppError>` | Aborts active session immediately without injecting tentative draft |
| `get_engine_status` | `() -> EngineStatusDto` | Returns loaded backend (`tinyasr` / `mock`), active model pack, RAM estimate, state |
| `list_models` / `load_model` / `unload_model` / `import_model` | `(model_id / path) -> Result<ModelInfoDto, AppError>` | Manages local `.tzf.gz`/`.tzf` and `silero_vad.onnx` packs (including explicit RAM release via `unload_model`) |
| `list_audio_devices` / `set_audio_device` | `(device_id: Option<String>) -> Result<(), AppError>` | Lists and selects `cpal` input devices (`None` = system default) |
| `start_mic_test` / `stop_mic_test` | `() -> Result<(), AppError>` | Runs DSP + 60 Hz telemetry without waking STT inference (for Model & Audio meter) |
| `get_config` / `update_config` | `(patch: AppConfigPatch) -> Result<AppConfig, AppError>` | Reads and atomically persists typed user settings |
| `get_platform_capabilities` | `() -> PlatformCapabilitiesDto` | Reports OS, display server (`windows`/`x11`/`wayland`), active injector tier, hotkey portal status |
| `list_history` / `save_history_item` / `delete_history_item` / `restore_history_item` / `export_history` | `(query / item / id) -> Result<...>` | Queries, saves, soft-deletes/restores (undo toast), and exports FTS5 SQLite transcript history |
| `set_overlay_drag_mode` | `(unlocked: bool) -> Result<(), AppError>` | Toggles overlay cursor-event pass-through for manual screen repositioning |

#### Canonical Tauri Events (`vtot://` namespace)
- `vtot://state-changed` — `PipelineStateDto` (emitted on state transitions)
- `vtot://transcript-update` — `TranscriptDeltaDto` (emitted on `Partial`, `Commit`, or `Replace`, `<= 15 Hz` throttled for partial UI frames)
- `vtot://injection-notice` — `{ kind: "uipi_blocked" | "wayland_clipboard_only" | "wayland_clipboard_blocked" | "clipboard_preserved_binary" | "divergence_info", message: String }`
- `vtot://config-updated` — `AppConfig` (synchronizes Overlay & Studio windows immediately)
- `vtot://overlay-lifecycle` — `{ action: "appear" | "dismiss" }` (coordinates smooth WebGL2 entrance/exit before OS window hide)

#### Scenario: High-Frequency Telemetry Backpressure Isolation
- **GIVEN** the audio DSP thread is generating `AudioTelemetryDto` at 60 Hz
- **WHEN** both Overlay and Studio windows are hidden (idle in tray)
- **THEN** no Tauri IPC serialization SHALL occur
- **AND** when a window is visible, telemetry SHALL stream over a targeted `tauri::ipc::Channel<AudioTelemetryDto>` backed by a lossy latest-value mailbox so a stalled WebView NEVER blocks or slows audio capture.

---

### Requirement: Least-Privilege Tauri v2 Window Capabilities & Single Instance
The desktop application SHALL enforce split least-privilege capability profiles for `overlay` vs `studio` windows and enforce single-instance execution via `tauri-plugin-single-instance`.

#### Scenario: Secondary Launch or CLI Hotkey Trigger
- **GIVEN** VtoT is already running in the system tray
- **WHEN** the user executes `vtot` with no flags
- **THEN** the existing instance SHALL raise and focus the `studio` window instead of spawning a duplicate process
- **AND WHEN** the user executes `vtot --toggle` (or `--start` / `--stop`) on Linux
- **THEN** the CLI SHALL forward the command over `$XDG_RUNTIME_DIR/vtot.sock` in `< 5 ms` without opening the Studio window.

### Requirement: Lock-Free Main-Thread-Safe Desktop Event & Telemetry Pumping
The Tauri backend SHALL track `studio` focus and window visibility via lock-free `AtomicBool` flags (zero synchronous GTK/Win32 main-thread queries on 60 Hz telemetry or transcript delivery), execute blocking history/model/audio commands asynchronously off the main thread, diff tray icon/menu updates, and emit `btype://transcript-update` to the overlay only when `overlay.show_caption` is enabled.

#### Scenario: 60 Hz Telemetry Pump Performs Zero Main-Thread Window Queries
- **GIVEN** active dictation streaming 60 Hz `AudioTelemetry` frames
- **WHEN** `vtot-telemetry-pump` dispatches frames to subscribed channels
- **THEN** it SHALL inspect atomic visibility state rather than invoking `WebviewWindow::is_visible()` on the UI main thread.

### Requirement: Non-Spinning FFI Event Dispatch & Safe Drop Cleanup
`VoiceEngineHandle` in `crates/voice-ffi` SHALL dispatch pipeline telemetry and events via blocking `crossbeam_channel::select!` (zero idle timer spin) and implement `Drop` to terminate and join its event pump thread cleanly.

#### Scenario: Dropping `VoiceEngineHandle` Leaks Zero Threads
- **GIVEN** a `VoiceEngineHandle` constructed over `CorePipeline`
- **WHEN** the handle is dropped without an explicit `shutdown()` call
- **THEN** its background event pump thread SHALL terminate and join cleanly without spinning.

### Requirement: Formatting Preview & Autostart Tauri Commands
The desktop IPC contract SHALL expose `preview_postproc`, `get_autostart_enabled`, and `set_autostart_enabled` commands with strict TypeScript DTO mirrors and backwards-compatible `config.json` defaults for all new typography and decoding settings.

#### Scenario: Existing v2 Configuration Migrates Seamlessly With New Defaults
- **GIVEN** an existing `~/.config/btype/config.json` saved by v1.0.0 without new typography or decode-profile keys
- **WHEN** Btype v1.1.0 loads the configuration
- **THEN** deserialization SHALL preserve all existing user preferences and populate every new typography and decode-profile field with safe defaults.

### Requirement: Shortcut Diagnostics, Capture Pause & Live Test IPC Contract
The desktop Tauri v2 IPC contract SHALL expose strictly typed commands and events for shortcut registration health, recording pause/resume, and real-backend shortcut verification, plus backwards-compatible `shortcuts.setupCompleted` and `shortcuts.verifiedAtMs` fields in `config.json`.

#### Canonical Shortcut IPC Commands & Events
- `get_shortcut_status() -> ShortcutStatusDto`: returns `{ registered, backend, activeShortcut, mode, error, remediation, evdevAccessible, waylandPortalStatus }`.
- `set_shortcut_capture_paused(paused: bool) -> Result<(), AppError>`: temporarily suspends global shortcut dispatch while the Studio recorder is listening for a new key binding.
- `start_shortcut_test() -> Result<ShortcutStatusDto, AppError>`: enables real-backend test verification mode so pressing/holding the configured global shortcut emits `btype://shortcut-test-event` instead of starting microphone capture.
- `stop_shortcut_test() -> Result<(), AppError>`: exits test verification mode and restores normal dictation dispatch.
- Event `btype://shortcut-status` — `ShortcutStatusDto` (emitted whenever shortcuts are re-registered).
- Event `btype://shortcut-test-event` — `ShortcutTestEventDto` (`{ phase: "pressed" | "released" | "verified", shortcut, mode, backend, holdMs }`).

#### Scenario: Existing Configuration Loads Cleanly With Shortcut Setup Fields
- **GIVEN** an existing `config.json` from Btype v1.1.0 without `setupCompleted` or `verifiedAtMs` under `shortcuts`
- **WHEN** Btype loads the configuration
- **THEN** deserialization SHALL succeed preserving all existing shortcut bindings and defaulting `setupCompleted` to `false` and `verifiedAtMs` to `null`.

#### Scenario: Pausing Capture Prevents Dictation From Firing While Rebinding
- **GIVEN** a global shortcut (`Alt+Space` or `AltRight`) is currently registered and active
- **WHEN** Studio calls `set_shortcut_capture_paused(true)` while recording a new shortcut
- **THEN** pressing the existing shortcut SHALL NOT trigger `start_dictation`
- **AND** calling `set_shortcut_capture_paused(false)` SHALL immediately restore normal global triggering.

### Requirement: Typed Auto-Updater IPC Contract & Configuration
The desktop Tauri v2 IPC contract SHALL expose `check_for_updates`, `install_update`, and `get_update_status` commands, emit `btype://update-progress` during downloads and installs, and persist `updates.autoCheck` (default `true`) in `config.json` with full backwards compatibility.

#### Scenario: Legacy v2 Configuration Loads With Default Auto-Check Enabled
- **GIVEN** an existing `config.json` without an `updates` section
- **WHEN** Btype v1.2.0 loads configuration
- **THEN** `config.updates.autoCheck` SHALL default to `true` without resetting any existing user preferences.
