# Specification: Main Desktop Studio UI, System Tray, Global Shortcuts & OS Text Injection

## Purpose

This specification defines the graphite desktop Studio application (`apps/desktop`), its 6 compact navigation views (with model selection UI removed), Motion/Framer Motion choreography, local SQLite FTS5 history store, background System Tray behavior, cross-platform global hotkey strategy (Windows, Linux X11, Linux Wayland), and zero-clipboard / Unicode/Persian-safe OS live text injection.

---

## Requirements

### Requirement: Matte Graphite Design System, Dark/Light Themes, Bilingual RTL/LTR & Offline Typography
The Main Studio window (`index.html`, default `960 × 640 px`, min `820 × 540 px`) SHALL present an ultra-quiet, hairline-divided matte graphite console (`Dark`, `Light`, or `System` theme; English LTR default with full Persian RTL switchable in Settings) aligned with the Crimson Liquid overlay and operate 100% offline.

#### Visual & Asset Contract
- **Surface Hierarchy (Dark default):** Rail `#0C0C0E`, Canvas `#111113`, Surface `#17171A`, Raised/Active `#202024`, Elevated `#27272C`, hairline borders `1px solid rgba(237,237,240,0.08..0.16)`, WCAG AA text roles (`#EDEDEF` / `#A1A1AA` / `#90909B`, all ≥ 5.0:1).
- **Surface Hierarchy (Light):** Rail `#F0F0F2`, Canvas `#F7F7F8`, Surface `#FFFFFF`, Raised `#F2F2F5`, hairline borders `1px solid rgba(20,20,24,0.09..0.18)`, WCAG AA text roles (`#141418` / `#4C4C56` / `#5D5D68`).
- **Accent Discipline:** Crimson (`#D90429` dark / `#C40425` light) is reserved strictly for active dictation state, the primary dictation CTA, and the Liquid Ring. Passive settings controls (switches, sliders, active selectors) use neutral high-contrast monochrome ink/graphite.
- **100% Offline Bundled Fonts (`src/assets/fonts/*.woff2`):**
  - `Onest` Variable (Latin LTR UI chrome & English transcripts)
  - `Vazirmatn` Variable (Persian/Arabic RTL UI chrome & transcripts; strictly zero CSS `italic` and zero `letter-spacing`)
  - `JetBrains Mono` (latency `ms`, timestamps, durations, hotkey keycaps with `tabular-nums`)
  - Zero external Google Fonts / CDN requests (enforced by strict offline Tauri CSP).
- **Motion Choreography (`motion/react` via `LazyMotion` + `domAnimation`):**
  - Calm eased transitions (`140 ms`, `cubic-bezier(0.22, 1, 0.36, 1)`) for view changes and micro-interactions.
  - Global `<MotionConfig reducedMotion="user">`.

#### Scenario: Offline Typography & Reduced-Motion Compliance
- **GIVEN** the host machine has zero internet connectivity and `prefers-reduced-motion: reduce` is enabled in the OS
- **WHEN** the Studio window opens
- **THEN** `Onest`, `Vazirmatn`, and `JetBrains Mono` SHALL load strictly from bundled local `.woff2` assets with zero outbound network requests (enforced by Tauri CSP)
- **AND** view transitions and micro-interactions SHALL replace translation motion with instant/opacity-only transitions.

---

### Requirement: Six Compact Sidebar Studio Views (Zero Model Picker UI)
A `208 px` navigation rail (collapsing to `64 px` icon rail `< 840 px`) with a calm readiness footer (status dot, `On-device` / `محلی` label, active shortcut keycap — zero model picker or RAM clutter) SHALL navigate between six views (with Settings views lazy-loaded):

1. **Studio (Home):**
   - **Interactive WebGL2 Liquid Ring Stage (`212 × 212 px` inside `248 px` stage):** Shares `LiquidRingEngine`; when idle, supports pointer physics (**click-to-splash** and **hold-to-pull** elastic viscous tendrils); seamlessly transitions to 60 Hz audio-reactive mode when dictation starts, with quiet caption below the ring when active in the floating overlay.
   - **Single-Row Control Strip:** Prominent crimson dictation toggle displaying bound hotkey keycap, cancel action during active dictation, direct-DOM 60 Hz input meter (zero React re-renders), real-time latency readout (`ms`), quick language (`FA` / `EN` / `Auto`) & injection mode cycle button.
   - **Live Streaming Transcript Workbench:** Editable transcript canvas with automatic per-paragraph UAX #9 RTL/LTR direction, crisp Committed text vs non-italic dotted Draft text, and one-click **Edit**, **Copy**, **Save**, and isolated **Clear** controls.
2. **History:**
   - Local SQLite persistence (`rusqlite` + FTS5) storing `id`, `created_at_ms`, `duration_ms`, `language`, `model_id`, `injection_mode`, `raw_text`, `formatted_text`, `search_folded`, `word_count`.
   - Instant debounced search (`80 ms`) with **Persian character folding** (`ي→ی`, `ك→ک`, Arabic/Persian digit folding), language filter chips (`All`, `FA`, `EN`, `Mixed`), date groupings (`Today`, `Yesterday`, `Earlier`), virtualized flat hairline-divided tabular list (`@tanstack/react-virtual`), inline hover **Copy** / **Delete** (with undo toast), unified **Export** dropdown (`.txt`, `.md`, `.json`), and a hairline-separated **Details** inspector (omitting internal model IDs).
3. **Audio & Text:**
   - **Microphone & Detection:** `cpal` microphone selector with hot-plug refresh, live 60 Hz imperative VU level bar (`start_mic_test`) with interactive **VAD Sensitivity** slider, **Pause Tolerance** (`vadHangoverMs`, `150–1500 ms`), **Auto-stop on Silence** (`autoStopSilenceMs`, `Off/2s/3s/5s/8s`), **Neural Noise Suppression (RNNoise)** toggle (with auto-bypass indicator on `< 24 kHz` mics), and **Start & Stop Sound Cues** toggle (`soundCuesEnabled`).
   - **Language & Persian Typography:** Dictation language, numeral policy (`Native`, `Persian ۰–۹`, `Latin 0–9`), **Persian ZWNJ Normalization** toggle with live preview, silent-ه «است» guard toggle, **Voice Punctuation & Commands** toggle with collapsible reference table, and **Custom Replacements** add/remove dictionary (`stt.customReplacements`).
   - Zero model-pack management or model selection UI; the backend engine auto-loads silently.
4. **Overlay:**
   - Live interactive mini WebGL2 Liquid Ring + caption preview strip.
   - **Liquid Style:** Flush hairline-divided 3-column **Ring Finish** selector (`Crimson Liquid`, `Obsidian Mercury`, `Cyan Pulse`), **Ring Size** (`Compact 102px`, `Standard 220px`, `Large 280px`), **Opacity** (`35%–100%`), and **Audio Reactivity** (`0.25×–2.0×`) sliders.
   - **Position & Captions:** Mini-monitor screen anchor map (`top_center`, `bottom_left`, `bottom_center`, `bottom_right`, `custom`) + **Unlock & Drag on Screen**, **Floating Live Caption** toggle + auto-fade delay slider, and **Linux Renderer Compatibility Mode** toggle.
5. **Shortcuts & Typing:**
   - **Global Shortcuts:** Trigger mode (`Toggle` / `Push-to-Talk`), interactive hotkey recorders (`AltRight` support) with conflict detection, humanized Wayland portal status, and copyable CLI trigger (`vtot --toggle`).
   - **Text Output:** Flush hairline-divided 3-column **Injection Method** selector (`Auto-Type` default, `Clipboard-Safe`, `Overlay-Only`), **Streaming Cadence** (`Auto`, `Live prefix lock`, `Utterance commit`), **Append Trailing Space** toggle, **Auto-Copy Finished Transcript** toggle, **Force Terminal Paste (`Ctrl+Shift+V`)** toggle, **Clipboard Restore Delay** slider (`60–400 ms` or platform default), and 2-column **System Environment** readout.
6. **General:**
   - **Interface:** Appearance (`Dark` / `Light` / `System`), Interface language (`English` / `فارسی` full RTL), **Start Minimized to Tray** toggle.
   - **Performance:** Processing threads (`Auto`, `Low (1)`, `Balanced (2)`, `Fast (4)`).
   - **Privacy & History:** **Save Transcript History** toggle, **Auto-delete Retention** (`Keep forever`, `7`, `30`, `90` days).
   - **Data & Reset (isolated destructive group):** Inline two-step confirmations for **Clear All History** and **Reset Settings**.

#### Scenario: Strict `< 100 MB` App Overhead RAM Discipline
- **GIVEN** the desktop app is compiled with multi-entry Vite bundles (`overlay.html` `< 40 KB` gz, `index.html` lazy-loaded `< 180 KB` gz)
- **WHEN** the user closes the Studio window to the System Tray
- **THEN** the Studio WebView SHALL be released/destroyed on close (re-instantiated cleanly when reopened from tray), keeping background tray + active overlay overhead at `36–50 MB` and peak dual-window overhead strictly `< 100 MB` (excluding ASR model weights).

---

### Requirement: Background System Tray & Cross-Platform Global Hotkeys
VtoT SHALL run silently in the system tray with minimal idle footprint (`< 1%` CPU) and respond reliably to the configurable global shortcut (Linux default **hold Right Alt**, toggle shortcut **Alt+Space**).

#### System Tray Contract
- State-aware tray icon (`Idle`, `Listening/Speaking`, `Processing`, `Error`).
- Context menu: **Start / Stop Dictation** (showing active shortcut), **Open Studio**, **Injection Mode** submenu, **Microphone** quick-select, **Quit**.
- Closing Studio hides/releases to tray (`CloseRequested` prevented); **Quit** cleanly shuts down capture, flushes active SQLite writes, restores any pending clipboard snapshot, and exits.

#### Cross-Platform Hotkey Strategy
1. **Windows & Linux X11:** `tauri-plugin-global-shortcut` handling `Pressed` and `Released` (with 30 ms release debounce / detectable auto-repeat suppression for Push-to-Talk).
2. **Linux Wayland:**
   - Primary: Native `org.freedesktop.portal.GlobalShortcuts` D-Bus portal (`ashpd`) supporting KDE Plasma, Hyprland, and GNOME 48+ with OS consent dialog.
   - Universal Fallback: `$XDG_RUNTIME_DIR/vtot.sock` Unix domain socket triggered by `vtot --toggle | --start | --stop` (`< 5 ms` latency) for Sway and older GNOME compositors.

#### Scenario: Linux global push-to-talk without opening Studio
- **GIVEN** VtoT is running in the tray (via `--background` or close-to-tray), with an accessible keyboard and an external input focused
- **WHEN** the user holds Right Alt for at least 70 ms in an unlocked session
- **THEN** the bottom-center ring SHALL appear without taking focus with captions disabled by default. Stable LivePrefixLock deltas SHALL be typed incrementally into the active external field during capture unless in overlay-only mode. Only the Right Alt state is inspected, with no keyboard event storage.
- **WHEN** the user releases the key
- **THEN** capture SHALL stop, the recognizer SHALL flush and send only the remaining suffix. Already inserted words SHALL NOT be replayed. History SHALL save and the ring SHALL dissolve.
- **AND** GNOME Wayland uses the shared XWayland selection via xclip when available to preserve input focus, otherwise allowing focus to return after clipboard verification. Single-format PNG, JPEG or WebP up to 32 MiB may be swapped with a byte-preserving snapshot and conditional restore. File selections SHALL be preserved.

---

### Requirement: Cross-Platform Unicode & Persian-Safe OS Text Injection
All OS text injection SHALL run sequentially on Thread 4 (`injector-worker`) so rapid streaming deltas never race or corrupt the clipboard.

#### Platform Injection Matrix
| Platform | `Auto-Type` Primary | Automatic Fallback | Terminal Paste Handling |
| :--- | :--- | :--- | :--- |
| **Windows 10/11** | Win32 `SendInput` (`KEYEVENTF_UNICODE`, full UTF-16 BMP + surrogate pairs for Persian, ZWNJ, Latin, emoji) | **Clipboard-Swap (`Ctrl+V`)** for bursts `> 32 chars`, multi-line `\n`, or hostile apps | Inspect foreground `HWND` process name; route terminals (`WindowsTerminal.exe`, `cmd.exe`, `pwsh.exe`, `alacritty.exe`, `wezterm-gui.exe`, etc.) to `Shift+Insert` / `Ctrl+Shift+V` |
| **Linux X11** | **IBus direct `commit_text()`** (zero-clipboard native Persian+ZWNJ+English when `ibus-daemon` is running); fallback **Clipboard-Swap + XTest** | Clipboard-Only toast if XTest denied | Pure-Rust `x11rb` query `_NET_ACTIVE_WINDOW` → `WM_CLASS`; terminals receive **`Ctrl+Shift+V`** on clipboard fallback, all others **`Ctrl+V`** |
| **Linux Wayland** | 5-tier auto-probed chain:<br>1. `wtype` (`zwp_virtual_keyboard_v1`, wlroots compositors, zero clipboard)<br>2. **IBus direct `commit_text()`** (GNOME Wayland & IBus sessions, zero clipboard, native Persian+ZWNJ+English via dynamic `vtot-input` engine with automatic prior-engine restore)<br>3. **Clipboard-Swap (`arboard` with `x-kde-passwordManagerHint` / `wl-copy`) + `ydotool`** (NEVER `ydotool type` for Persian)<br>4. `libei` / `RemoteDesktop` portal<br>5. **Clipboard-Only** graceful degradation + toast | Same chain in order; in explicit `Clipboard-Safe` mode, `Auto` granularity resolves to `UtteranceCommit` to avoid word-by-word clipboard churn | Query compositor active class where available (Hyprland `hyprctl`, Sway `swaymsg`); fallback to `Ctrl+V` + manual terminal paste toggle |

#### Mandatory 5-Step Clipboard-Swap Safety Protocol
1. **Snapshot & Binary Protection:** Snapshot current clipboard; if it contains non-restorable binary/file-drop data (`CF_HDROP` / `text/uri-list`), NEVER clobber silently — fall back to `SendInput` (Windows) or abort & emit `clipboard_preserved_binary`. Record sequence/hash.
2. **Write + History-Pollution Exclusion:** Write UTF-8/UTF-16 payload with OS clipboard-manager exclusion markers:
   - Windows: `ExcludeClipboardContentFromMonitorProcessing = 1`, `CanIncludeInClipboardHistory = 0`, `CanUploadToCloudClipboard = 0` (with 5× 10 ms `OpenClipboard` retry).
   - Linux: include MIME `x-kde-passwordManagerHint = "secret"` (honored by Klipper, CopyQ, GPaste, `cliphist`).
3. **Focus & Modifier Release Guard:** Wait up to `150 ms` until hotkey modifiers (`Alt`/`Ctrl`/`Super`) are physically released; verify focus has not unexpectedly jumped to VtoT's own window; fire paste chord.
4. **Target-App Settle Delay:** Wait `clipboard_restore_delay_ms` (default `120 ms` Windows/X11, `180 ms` Wayland; configurable `60–400 ms`) so async receivers (Electron/browsers/Wayland) complete reading before restoration.
5. **Conditional Safe Restore:** Re-check clipboard sequence/hash; if unmodified externally, restore original snapshot (with exclusion hints); if the user copied something new during the settle window, abort restore.

#### Scenario: Elevated Windows Target (UIPI) Graceful Degradation
- **GIVEN** the user dictates on Windows while focus is inside an Administrator-elevated PowerShell or installer window
- **WHEN** `SendInput` returns `0` due to Windows UIPI privilege isolation
- **THEN** Thread 4 SHALL detect `sent < expected`, copy the finalized text to the clipboard, and emit `vtot://injection-notice` (`kind: "uipi_blocked"`) so the user sees *"Admin window detected — text copied, press Ctrl+V"* without losing any dictated words.

#### Scenario: Linux WebKitGTK Transparency & NVIDIA Safeguard
- **GIVEN** VtoT starts on Linux
- **WHEN** `apps/desktop/src-tauri` initializes before WebView creation
- **THEN** it SHALL inspect `VTOT_DMABUF_MODE` (`auto|force-on|force-off`) and GPU driver (`/sys/module/nvidia`), applying `WEBKIT_DISABLE_DMABUF_RENDERER=1` automatically ONLY when proprietary NVIDIA quirk mitigation (or explicit user Compatibility Mode) is required, preserving smooth transparent compositing on Intel/AMD Mesa.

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

### Requirement: Power-User Writing Controls, Live Sandbox, Starter Packs & OS Autostart
Studio SHALL expose writing style profiles, grouped Persian and English typography toggles, an expanded 20+ voice-command reference, a live Rust-backed formatting sandbox, replacement starter packs with JSON export/import, live Studio metrics and re-format controls, OS Launch-at-Login management, decoding speed/accuracy profiles, config JSON export/import, and a Tray Writing Style submenu in English (LTR) and Persian (RTL).

#### Scenario: Live Formatting Sandbox Evaluates Active Rules via Rust Core
- **GIVEN** the user opens Audio & Text settings and enters a Persian/English test sentence in the live formatting sandbox
- **WHEN** the user toggles Persian Compounds or English Contractions
- **THEN** Studio SHALL invoke `preview_postproc` and display the exact formatted output from `PersianPostProcessor` immediately.

#### Scenario: Launch at System Login Synchronizes Native Autostart Entry
- **GIVEN** the user toggles Launch at Login in General settings on Linux or Windows
- **WHEN** `set_autostart_enabled` executes
- **THEN** the backend SHALL create or remove the native user-level autostart entry (`~/.config/autostart/btype.desktop` on Linux or `HKCU\...\Run\Btype` on Windows) without requiring administrator privileges.

### Requirement: Generalized Cross-Platform Global Shortcut Registration & Live Diagnostics
The desktop backend SHALL register and verify user-configured Toggle and Push-to-Talk global shortcuts (modifier+key combos and standalone keys like `AltRight`, `ControlRight`, `ShiftRight`, `CapsLock`, `F1`–`F12`) across Linux (Wayland & X11) and Windows without silently discarding failures. Linux SHALL use generalized `evdev` bitmap monitoring on Wayland and for standalone keys; Windows SHALL pair `RegisterHotKey` with targeted `GetAsyncKeyState` polling (zero `WH_KEYBOARD_LL` hooks), surfacing real status via `ShortcutStatusDto`.

#### Scenario: User Configures Custom Combo on Linux Wayland
- **GIVEN** Btype is running on Linux Wayland with readable `/dev/input` keyboard access
- **WHEN** the user sets Toggle dictation to `Ctrl+Shift+Space` (or Push-to-Talk to `ControlRight`)
- **THEN** the generalized `evdev` monitor SHALL register the binding without requiring `AltRight`
- **AND** `get_shortcut_status` SHALL report `registered: true` with `backend: "linux_evdev"`.

#### Scenario: Shortcut Registration Conflict Surfaces Real Error on Windows
- **GIVEN** Btype is running on Windows and another application already holds `Alt+Space`
- **WHEN** the user assigns `Alt+Space` as a Toggle shortcut
- **THEN** the backend SHALL NOT silently swallow the `RegisterHotKey` error
- **AND** `get_shortcut_status` and `btype://shortcut-status` SHALL report `registered: false` with a clear conflict reason so the UI guides the user to pick another shortcut.

---

### Requirement: First-Launch Shortcut Setup & Live Verification Dialog
Upon launching Studio when `shortcuts.setupCompleted` is `false`, Studio SHALL display a matte-graphite bilingual (English LTR & Persian RTL) **Shortcut Setup & Live Verification Dialog** that lets the user choose their activation mode (`Push-to-Talk` or `Toggle`), record or select a shortcut while global triggers are paused, and verify it live through the real OS global shortcut engine without starting audio capture.

#### Scenario: First-Launch Shortcut Selection and Live Global Verification
- **GIVEN** Studio opens for the first time (`shortcuts.setupCompleted === false`)
- **WHEN** the user selects `Toggle` or `Push-to-Talk`, records a shortcut (or chooses a preset), and activates live verification (`start_shortcut_test`)
- **THEN** the real OS global shortcut backend SHALL intercept the user's physical key press (and key hold + release for Push-to-Talk) and emit `btype://shortcut-test-event` without opening the microphone
- **AND** upon verification, Studio SHALL show an explicit verified confirmation and persist `shortcuts.setupCompleted = true` and `shortcuts.verifiedAtMs` when the user finishes setup.

#### Scenario: Re-Running Shortcut Verification From Shortcuts Settings
- **GIVEN** the user has already completed initial shortcut setup
- **WHEN** the user opens **Shortcuts & Typing** settings
- **THEN** Studio SHALL display the current shortcut registration status (active backend, verified badge, or remediation notice) and provide a button to re-open the Shortcut Setup & Live Verification Dialog at any time.

---

### Requirement: Windows Publisher Identity & Authenticode Code-Signing Release Pipeline
The Windows build configuration and GitHub release workflow SHALL embed explicit publisher metadata (`AzadiyanDev`), maintain per-user NSIS installation (`currentUser`, no UAC elevation prompt), generate `SHA256SUMS.txt` checksums, and automatically Authenticode-sign and verify (`signtool verify /pa /v`) both `btype.exe` and Windows installers (`.exe`, `.msi`) with SHA-256 and RFC 3161 timestamping whenever Azure Trusted Signing or PKCS#12 certificate secrets are configured.

#### Scenario: Signed Windows Release Build With Configured Credentials
- **GIVEN** the GitHub Actions release workflow runs on `windows-latest` with Azure Trusted Signing or `WINDOWS_CERTIFICATE_BASE64` secrets configured
- **WHEN** Tauri builds the NSIS `.exe` and WiX `.msi` installers
- **THEN** `scripts/sign-windows.ps1` SHALL sign both the application executable and every generated installer with SHA-256 and an RFC 3161 timestamp server and pass `signtool verify /pa /v`
- **AND** when signing secrets are absent, the workflow SHALL still build cleanly, publish `SHA256SUMS.txt`, and record unsigned build status in the CI log.

### Requirement: Universal In-App Auto-Updater Across Windows and Linux Packages
Studio SHALL check GitHub Releases for newer Btype versions (automatically on startup when `updates.autoCheck` is enabled and manually from General settings), display version info, release notes, and live download progress in English (LTR) and Persian (RTL), verify SHA-256 checksums when published, and apply updates seamlessly for Windows NSIS/MSI, Linux AppImage, Fedora/RHEL `.rpm`, and Ubuntu/Debian `.deb` installations.

#### Scenario: Update Available Banner and One-Click Install
- **GIVEN** a newer semantic release exists on GitHub Releases with a matching asset for the host installation kind
- **WHEN** `check_for_updates` completes
- **THEN** Studio SHALL display a non-intrusive update banner with the new version and a one-click Update button
- **AND WHEN** the user clicks Update, `install_update` SHALL stream download progress via `btype://update-progress`, verify SHA-256 against release checksums if available, install via the platform-native mechanism, and relaunch Btype automatically.

#### Scenario: Voice Dictation Remains 100% Offline When Updates Are Disabled or Unreachable
- **GIVEN** the host has no internet access or `updates.autoCheck` is disabled
- **WHEN** Btype launches
- **THEN** startup and dictation SHALL proceed without delay or blocking errors, with zero audio or transcript network activity.

---

### Requirement: Unbuffered Real-Time Push-to-Talk Streaming Injection on Linux Wayland
During Push-to-Talk dictation in `Auto-Type` mode on Linux Wayland, stabilized `LivePrefixLock` deltas SHALL inject live while the user is speaking rather than buffering until key release, clearing held Alt modifier state on the virtual keyboard before synthetic paste chords when falling back to Tier-2 `ydotool`.

#### Scenario: Live Word-by-Word Typing in Electron Apps While Holding Right Alt
- **GIVEN** the user holds Right Alt on GNOME Wayland with an Electron/Chromium text input focused where IBus returns `no_focus`
- **WHEN** `LivePrefixLock` emits committed word deltas mid-sentence
- **THEN** Tier-2 `ydotool` SHALL paste each stabilized delta immediately in real time (without waiting for Right Alt release), preserving session-scoped clipboard restoration at dictation end.
