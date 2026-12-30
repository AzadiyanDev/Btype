## ADDED Requirements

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
