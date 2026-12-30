## ADDED Requirements

### Requirement: Session-Pinned IBus & Coalesced Modifier-Safe Injection
Thread 4 (`vtot-injector-worker`) SHALL pre-warm and pin the Linux IBus helper (`btype-input`) across the full dictation session via `begin`/`commit`/`end` commands with a per-session negative cache and bounded read timeout, coalesce queued `InjectionRequest` deltas into atomic writes, guarantee non-dropping `EndDictation`, eliminate `xclip`/`wl-paste` focus steals on GNOME XWayland, and prevent held Push-to-Talk modifiers (`Right Alt`) from corrupting synthetic paste chords.

#### Scenario: Mid-Speech Pauses Keep IBus Direct Typing Active Without Stalling
- **GIVEN** Linux GNOME Wayland or X11 with `ibus-daemon` running during an active dictation session
- **WHEN** the user pauses for 1.2 seconds mid-sentence and resumes speaking while holding Right Alt
- **THEN** `btype-input` SHALL remain active without a 450 ms idle teardown or 260 ms re-activation stall, committing resumed words in `< 10 ms`.

#### Scenario: Backlogged Deltas Coalesce Into a Single Atomic Injection
- **GIVEN** multiple committed deltas arrive in `InjectorWorker` while an injection is running
- **WHEN** the worker completes the current job
- **THEN** it SHALL merge all immediately queued compatible deltas into one text payload before executing a single injection cycle.

#### Scenario: Held Push-to-Talk Modifier Does Not Corrupt Tier-2 Wayland Paste
- **GIVEN** a focused Wayland application rejects IBus direct input while the user physically holds Right Alt
- **WHEN** committed deltas fall back to Tier-2 `ydotool` paste
- **THEN** Thread 4 SHALL coalesce pending Tier-2 deltas and paste them cleanly in one atomic swap immediately upon key release rather than firing a corrupted `Ctrl+Alt+V`.

### Requirement: Responsive Non-Blocking Studio State & Persistence
The Studio frontend SHALL isolate high-frequency `transcript-update` state outside root `StudioApp`, debounce range-slider `updateConfig` persistence with monotonic response sequencing, paginate transcript history with cached date and BiDi formatting, and record shortcuts via layout-independent `KeyboardEvent.code`.

#### Scenario: Slider Dragging Does Not Trigger Per-Pixel Disk Fsync Storms
- **GIVEN** the user continuously drags an Overlay or Audio range slider
- **WHEN** slider `onChange` fires rapidly
- **THEN** visual feedback SHALL update immediately while `update_config` IPC persistence is debounced and sequenced so out-of-order responses never revert newer slider positions.
