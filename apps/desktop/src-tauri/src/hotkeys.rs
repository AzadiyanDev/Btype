use crate::commands::{DictationSource, PlatformCapabilitiesDto};
use crate::config::ShortcutsSettings;
use crate::error::AppError;
use crate::injector::{detect_display_server, resolve_settle_delay_ms};
#[cfg(target_os = "linux")]
use crate::injector::DisplayServer;
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use voice_core::DictationMode;

pub const EVENT_SHORTCUT_STATUS: &str = "btype://shortcut-status";
pub const EVENT_SHORTCUT_TEST_EVENT: &str = "btype://shortcut-test-event";

const SHORTCUT_DEBOUNCE: Duration = Duration::from_millis(30);
const TOGGLE_POLL_COOLDOWN: Duration = Duration::from_millis(180);
const STANDALONE_MOD_TAP_MAX: Duration = Duration::from_millis(600);
const PTT_MODIFIER_HOLD_THRESHOLD: Duration = Duration::from_millis(55);
const PTT_COMBO_HOLD_THRESHOLD: Duration = Duration::from_millis(25);

static PTT_MODIFIER_HELD: AtomicBool = AtomicBool::new(false);
static SHORTCUT_CAPTURE_PAUSED: AtomicBool = AtomicBool::new(false);
static SHORTCUT_TEST_MODE: AtomicBool = AtomicBool::new(false);
static TEST_SESSION_GEN: AtomicU64 = AtomicU64::new(0);

static REGISTER_MUTEX: OnceLock<Mutex<()>> = OnceLock::new();
static LAST_SHORTCUT_STATUS: OnceLock<RwLock<ShortcutStatusDto>> = OnceLock::new();

fn register_mutex() -> &'static Mutex<()> {
    REGISTER_MUTEX.get_or_init(|| Mutex::new(()))
}

fn status_store() -> &'static RwLock<ShortcutStatusDto> {
    LAST_SHORTCUT_STATUS.get_or_init(|| RwLock::new(ShortcutStatusDto::default()))
}

/// Live health and registration diagnostics for the currently active global shortcut.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatusDto {
    pub registered: bool,
    pub backend: String,
    pub active_shortcut: String,
    pub mode: DictationMode,
    pub error: Option<String>,
    pub remediation: Option<String>,
    pub evdev_accessible: bool,
    pub wayland_portal_status: String,
}

impl Default for ShortcutStatusDto {
    fn default() -> Self {
        Self {
            registered: false,
            backend: "unconfigured".to_string(),
            active_shortcut: String::new(),
            mode: DictationMode::Toggle,
            error: None,
            remediation: None,
            evdev_accessible: false,
            wayland_portal_status: "not_applicable".to_string(),
        }
    }
}

/// Real-backend verification event emitted during interactive shortcut setup & testing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutTestEventDto {
    pub phase: String,
    pub shortcut: String,
    pub mode: DictationMode,
    pub backend: String,
    pub hold_ms: u64,
}

/// Returns `true` while a Push-to-Talk key (e.g. Right Alt or a global PTT combo) is physically
/// held down, allowing OS injectors to avoid emitting corrupted modified paste chords.
pub fn is_ptt_modifier_held() -> bool {
    PTT_MODIFIER_HELD.load(Ordering::Acquire)
}

/// Temporarily pauses or resumes global shortcut triggers while Studio records a keybind.
/// Also unregisters OS-grabbed hotkeys while paused so the user can re-press their current shortcut.
pub fn set_capture_paused_with_app(
    app: &AppHandle,
    shortcuts: &ShortcutsSettings,
    paused: bool,
) {
    let _guard = register_mutex().lock().unwrap_or_else(|e| e.into_inner());
    if paused {
        TEST_SESSION_GEN.fetch_add(1, Ordering::AcqRel);
        SHORTCUT_TEST_MODE.store(false, Ordering::Release);
        SHORTCUT_CAPTURE_PAUSED.store(true, Ordering::Release);
        PTT_MODIFIER_HELD.store(false, Ordering::Release);
        let _ = app.global_shortcut().unregister_all();
    } else {
        SHORTCUT_CAPTURE_PAUSED.store(false, Ordering::Release);
        let _ = register_shortcuts_locked(app, shortcuts);
    }
}

pub fn is_capture_paused() -> bool {
    SHORTCUT_CAPTURE_PAUSED.load(Ordering::Acquire)
}

/// Starts a new monotonic shortcut-test session token.
pub fn begin_test_session() -> u64 {
    TEST_SESSION_GEN.fetch_add(1, Ordering::AcqRel) + 1
}

/// Atomically verifies `token` is still current and capture is not paused, re-registers
/// shortcuts once under `REGISTER_MUTEX`, and arms `SHORTCUT_TEST_MODE`.
pub fn start_test_session_if_current(
    app: &AppHandle,
    shortcuts: &ShortcutsSettings,
    token: u64,
) -> ShortcutStatusDto {
    let _guard = register_mutex().lock().unwrap_or_else(|e| e.into_inner());
    if TEST_SESSION_GEN.load(Ordering::Acquire) != token || is_capture_paused() {
        return current_shortcut_status();
    }
    let status = register_shortcuts_locked(app, shortcuts);
    if TEST_SESSION_GEN.load(Ordering::Acquire) == token && !is_capture_paused() {
        SHORTCUT_TEST_MODE.store(true, Ordering::Release);
    }
    status
}

/// Cancels any active or in-flight shortcut verification session immediately.
pub fn stop_test_mode() {
    TEST_SESSION_GEN.fetch_add(1, Ordering::AcqRel);
    SHORTCUT_TEST_MODE.store(false, Ordering::Release);
    PTT_MODIFIER_HELD.store(false, Ordering::Release);
}

pub fn is_test_mode() -> bool {
    SHORTCUT_TEST_MODE.load(Ordering::Acquire)
}

/// Resets interactive recording/test flags (called when Studio closes so shortcuts never stall).
/// If capture was paused when Studio closed, re-registers OS global hotkeys immediately.
pub fn reset_interactive_modes(app: &AppHandle, shortcuts: &ShortcutsSettings) {
    let _guard = register_mutex().lock().unwrap_or_else(|e| e.into_inner());
    TEST_SESSION_GEN.fetch_add(1, Ordering::AcqRel);
    let was_paused = SHORTCUT_CAPTURE_PAUSED.swap(false, Ordering::AcqRel);
    SHORTCUT_TEST_MODE.store(false, Ordering::Release);
    PTT_MODIFIER_HELD.store(false, Ordering::Release);
    if was_paused {
        let _ = register_shortcuts_locked(app, shortcuts);
    }
}

/// Returns the last known shortcut registration status snapshot.
pub fn current_shortcut_status() -> ShortcutStatusDto {
    status_store()
        .read()
        .map(|s| s.clone())
        .unwrap_or_default()
}

fn update_status(app: &AppHandle, status: ShortcutStatusDto) -> ShortcutStatusDto {
    if let Ok(mut guard) = status_store().write() {
        *guard = status.clone();
    }
    let _ = app.emit(EVENT_SHORTCUT_STATUS, &status);
    status
}

// ============================================================================
// Canonical Cross-Platform Shortcut Parser & Key Mapping
// ============================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModFlags {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_key: bool,
}

impl ModFlags {
    pub fn is_empty(self) -> bool {
        !(self.ctrl || self.alt || self.shift || self.super_key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutKey {
    AltLeft,
    AltRight,
    ControlLeft,
    ControlRight,
    ShiftLeft,
    ShiftRight,
    SuperLeft,
    SuperRight,
    Space,
    CapsLock,
    ScrollLock,
    Pause,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
    Enter,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Backquote,
    Comma,
    Period,
    Slash,
    Letter(u8), // b'A'..=b'Z'
    Digit(u8),  // 0..=9
    Func(u8),   // 1..=12
}

impl ShortcutKey {
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Self::AltLeft
                | Self::AltRight
                | Self::ControlLeft
                | Self::ControlRight
                | Self::ShiftLeft
                | Self::ShiftRight
                | Self::SuperLeft
                | Self::SuperRight
        )
    }

    pub fn is_standalone_trigger_allowed(self) -> bool {
        self.is_modifier()
            || matches!(
                self,
                Self::Func(_)
                    | Self::CapsLock
                    | Self::ScrollLock
                    | Self::Pause
                    | Self::Insert
            )
    }

    pub fn canonical_token(self) -> String {
        match self {
            Self::AltLeft => "AltLeft".to_string(),
            Self::AltRight => "AltRight".to_string(),
            Self::ControlLeft => "ControlLeft".to_string(),
            Self::ControlRight => "ControlRight".to_string(),
            Self::ShiftLeft => "ShiftLeft".to_string(),
            Self::ShiftRight => "ShiftRight".to_string(),
            Self::SuperLeft => "SuperLeft".to_string(),
            Self::SuperRight => "SuperRight".to_string(),
            Self::Space => "Space".to_string(),
            Self::CapsLock => "CapsLock".to_string(),
            Self::ScrollLock => "ScrollLock".to_string(),
            Self::Pause => "Pause".to_string(),
            Self::Insert => "Insert".to_string(),
            Self::Home => "Home".to_string(),
            Self::End => "End".to_string(),
            Self::PageUp => "PageUp".to_string(),
            Self::PageDown => "PageDown".to_string(),
            Self::Tab => "Tab".to_string(),
            Self::Enter => "Enter".to_string(),
            Self::Backspace => "Backspace".to_string(),
            Self::Delete => "Delete".to_string(),
            Self::Up => "Up".to_string(),
            Self::Down => "Down".to_string(),
            Self::Left => "Left".to_string(),
            Self::Right => "Right".to_string(),
            Self::Minus => "Minus".to_string(),
            Self::Equal => "Equal".to_string(),
            Self::BracketLeft => "BracketLeft".to_string(),
            Self::BracketRight => "BracketRight".to_string(),
            Self::Backslash => "Backslash".to_string(),
            Self::Semicolon => "Semicolon".to_string(),
            Self::Quote => "Quote".to_string(),
            Self::Backquote => "Backquote".to_string(),
            Self::Comma => "Comma".to_string(),
            Self::Period => "Period".to_string(),
            Self::Slash => "Slash".to_string(),
            Self::Letter(b) => (b as char).to_string(),
            Self::Digit(d) => d.to_string(),
            Self::Func(n) => format!("F{n}"),
        }
    }

    /// Linux `input-event-codes.h` `EV_KEY` scan code.
    #[cfg(any(target_os = "linux", test))]
    pub fn evdev_code(self) -> usize {
        match self {
            Self::AltLeft => 56,
            Self::AltRight => 100,
            Self::ControlLeft => 29,
            Self::ControlRight => 97,
            Self::ShiftLeft => 42,
            Self::ShiftRight => 54,
            Self::SuperLeft => 125,
            Self::SuperRight => 126,
            Self::Space => 57,
            Self::CapsLock => 58,
            Self::ScrollLock => 70,
            Self::Pause => 119,
            Self::Insert => 110,
            Self::Home => 102,
            Self::End => 107,
            Self::PageUp => 104,
            Self::PageDown => 109,
            Self::Tab => 15,
            Self::Enter => 28,
            Self::Backspace => 14,
            Self::Delete => 111,
            Self::Up => 103,
            Self::Down => 108,
            Self::Left => 105,
            Self::Right => 106,
            Self::Minus => 12,
            Self::Equal => 13,
            Self::BracketLeft => 26,
            Self::BracketRight => 27,
            Self::Backslash => 43,
            Self::Semicolon => 39,
            Self::Quote => 40,
            Self::Backquote => 41,
            Self::Comma => 51,
            Self::Period => 52,
            Self::Slash => 53,
            Self::Digit(0) => 11,
            Self::Digit(d) => (d as usize) + 1, // 1..=9 -> 2..=10
            Self::Func(11) => 87,
            Self::Func(12) => 88,
            Self::Func(n) => 58 + (n as usize), // F1..=F10 -> 59..=68
            Self::Letter(b) => match b {
                b'Q' => 16,
                b'W' => 17,
                b'E' => 18,
                b'R' => 19,
                b'T' => 20,
                b'Y' => 21,
                b'U' => 22,
                b'I' => 23,
                b'O' => 24,
                b'P' => 25,
                b'A' => 30,
                b'S' => 31,
                b'D' => 32,
                b'F' => 33,
                b'G' => 34,
                b'H' => 35,
                b'J' => 36,
                b'K' => 37,
                b'L' => 38,
                b'Z' => 44,
                b'X' => 45,
                b'C' => 46,
                b'V' => 47,
                b'B' => 48,
                b'N' => 49,
                b'M' => 50,
                _ => 57,
            },
        }
    }

    /// Windows Virtual-Key (`VK_*`) code for `GetAsyncKeyState`.
    #[cfg(any(target_os = "windows", test))]
    pub fn win32_vk(self) -> i32 {
        match self {
            Self::AltLeft => 0xA4,      // VK_LMENU
            Self::AltRight => 0xA5,     // VK_RMENU
            Self::ControlLeft => 0xA2,  // VK_LCONTROL
            Self::ControlRight => 0xA3, // VK_RCONTROL
            Self::ShiftLeft => 0xA0,    // VK_LSHIFT
            Self::ShiftRight => 0xA1,   // VK_RSHIFT
            Self::SuperLeft => 0x5B,    // VK_LWIN
            Self::SuperRight => 0x5C,   // VK_RWIN
            Self::Space => 0x20,
            Self::CapsLock => 0x14,
            Self::ScrollLock => 0x91,
            Self::Pause => 0x13,
            Self::Insert => 0x2D,
            Self::Home => 0x24,
            Self::End => 0x23,
            Self::PageUp => 0x21,
            Self::PageDown => 0x22,
            Self::Tab => 0x09,
            Self::Enter => 0x0D,
            Self::Backspace => 0x08,
            Self::Delete => 0x2E,
            Self::Left => 0x25,
            Self::Up => 0x26,
            Self::Right => 0x27,
            Self::Down => 0x28,
            Self::Minus => 0xBD,
            Self::Equal => 0xBB,
            Self::BracketLeft => 0xDB,
            Self::BracketRight => 0xDD,
            Self::Backslash => 0xDC,
            Self::Semicolon => 0xBA,
            Self::Quote => 0xDE,
            Self::Backquote => 0xC0,
            Self::Comma => 0xBC,
            Self::Period => 0xBE,
            Self::Slash => 0xBF,
            Self::Letter(b) => b as i32,
            Self::Digit(d) => (b'0' + d) as i32,
            Self::Func(n) => 0x6F + (n as i32), // F1=0x70..F12=0x7B
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedShortcut {
    pub modifiers: ModFlags,
    pub primary: ShortcutKey,
    pub canonical: String,
}

impl ParsedShortcut {
    pub fn is_standalone_modifier(&self) -> bool {
        self.modifiers.is_empty() && self.primary.is_modifier()
    }

    /// Formats a `tauri-plugin-global-shortcut` (`global-hotkey`) accelerator string,
    /// returning `None` for standalone modifier keys which OS hotkey APIs cannot bind.
    pub fn to_global_hotkey_string(&self) -> Option<String> {
        if self.is_standalone_modifier() {
            return None;
        }
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if self.modifiers.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.modifiers.alt {
            parts.push("Alt".to_string());
        }
        if self.modifiers.shift {
            parts.push("Shift".to_string());
        }
        if self.modifiers.super_key {
            parts.push("Super".to_string());
        }
        parts.push(self.primary.canonical_token());
        Some(parts.join("+"))
    }
}

fn parse_single_key(token: &str) -> Result<ShortcutKey, String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err("empty key token".into());
    }
    let upper = trimmed.to_ascii_uppercase();
    match upper.as_str() {
        "ALTLEFT" | "LEFTALT" => Ok(ShortcutKey::AltLeft),
        "ALTRIGHT" | "RIGHTALT" | "ALTGR" => Ok(ShortcutKey::AltRight),
        "CONTROLLEFT" | "LEFTCTRL" | "LEFTCONTROL" | "CTRLLEFT" => Ok(ShortcutKey::ControlLeft),
        "CONTROLRIGHT" | "RIGHTCTRL" | "RIGHTCONTROL" | "CTRLRIGHT" => {
            Ok(ShortcutKey::ControlRight)
        }
        "SHIFTLEFT" | "LEFTSHIFT" => Ok(ShortcutKey::ShiftLeft),
        "SHIFTRIGHT" | "RIGHTSHIFT" => Ok(ShortcutKey::ShiftRight),
        "METALEFT" | "SUPERLEFT" | "LEFTSUPER" | "LEFTMETA" => Ok(ShortcutKey::SuperLeft),
        "METARIGHT" | "SUPERRIGHT" | "RIGHTSUPER" | "RIGHTMETA" => Ok(ShortcutKey::SuperRight),
        "SPACE" => Ok(ShortcutKey::Space),
        "CAPSLOCK" => Ok(ShortcutKey::CapsLock),
        "SCROLLLOCK" => Ok(ShortcutKey::ScrollLock),
        "PAUSE" | "PAUSEBREAK" => Ok(ShortcutKey::Pause),
        "INSERT" => Ok(ShortcutKey::Insert),
        "HOME" => Ok(ShortcutKey::Home),
        "END" => Ok(ShortcutKey::End),
        "PAGEUP" => Ok(ShortcutKey::PageUp),
        "PAGEDOWN" => Ok(ShortcutKey::PageDown),
        "TAB" => Ok(ShortcutKey::Tab),
        "ENTER" | "RETURN" => Ok(ShortcutKey::Enter),
        "BACKSPACE" => Ok(ShortcutKey::Backspace),
        "DELETE" => Ok(ShortcutKey::Delete),
        "UP" | "ARROWUP" => Ok(ShortcutKey::Up),
        "DOWN" | "ARROWDOWN" => Ok(ShortcutKey::Down),
        "LEFT" | "ARROWLEFT" => Ok(ShortcutKey::Left),
        "RIGHT" | "ARROWRIGHT" => Ok(ShortcutKey::Right),
        "MINUS" | "-" => Ok(ShortcutKey::Minus),
        "EQUAL" | "=" => Ok(ShortcutKey::Equal),
        "BRACKETLEFT" | "[" => Ok(ShortcutKey::BracketLeft),
        "BRACKETRIGHT" | "]" => Ok(ShortcutKey::BracketRight),
        "BACKSLASH" | "\\" => Ok(ShortcutKey::Backslash),
        "SEMICOLON" | ";" => Ok(ShortcutKey::Semicolon),
        "QUOTE" | "'" => Ok(ShortcutKey::Quote),
        "BACKQUOTE" | "`" => Ok(ShortcutKey::Backquote),
        "COMMA" | "," => Ok(ShortcutKey::Comma),
        "PERIOD" | "." => Ok(ShortcutKey::Period),
        "SLASH" | "/" => Ok(ShortcutKey::Slash),
        other => {
            if let Some(rest) = other.strip_prefix("KEY") {
                if rest.len() == 1 && rest.as_bytes()[0].is_ascii_uppercase() {
                    return Ok(ShortcutKey::Letter(rest.as_bytes()[0]));
                }
            }
            if other.len() == 1 && other.as_bytes()[0].is_ascii_uppercase() {
                return Ok(ShortcutKey::Letter(other.as_bytes()[0]));
            }
            if let Some(rest) = other.strip_prefix("DIGIT") {
                if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
                    return Ok(ShortcutKey::Digit(rest.as_bytes()[0] - b'0'));
                }
            }
            if other.len() == 1 && other.as_bytes()[0].is_ascii_digit() {
                return Ok(ShortcutKey::Digit(other.as_bytes()[0] - b'0'));
            }
            if let Some(rest) = other.strip_prefix('F') {
                if let Ok(n) = rest.parse::<u8>() {
                    if (1..=12).contains(&n) {
                        return Ok(ShortcutKey::Func(n));
                    }
                }
            }
            Err(format!("unsupported key '{trimmed}'"))
        }
    }
}

pub fn parse_shortcut(raw: &str) -> Result<ParsedShortcut, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("shortcut cannot be empty".into());
    }

    let tokens: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if tokens.iter().any(|t| t.is_empty()) {
        return Err(format!("invalid shortcut format '{trimmed}'"));
    }

    if tokens.len() == 1 {
        let key = parse_single_key(tokens[0])?;
        if !key.is_standalone_trigger_allowed() {
            return Err(format!(
                "'{trimmed}' requires a modifier (Ctrl, Alt, Shift, or Super)"
            ));
        }
        return Ok(ParsedShortcut {
            modifiers: ModFlags::default(),
            primary: key,
            canonical: key.canonical_token(),
        });
    }

    let mut mods = ModFlags::default();
    let mut primary: Option<ShortcutKey> = None;

    for (idx, token) in tokens.iter().enumerate() {
        let is_last = idx + 1 == tokens.len();
        let upper = token.to_ascii_uppercase();
        if !is_last {
            match upper.as_str() {
                "CTRL" | "CONTROL" | "COMMANDORCONTROL" | "CMDORCTRL" => mods.ctrl = true,
                "ALT" | "OPTION" => mods.alt = true,
                "SHIFT" => mods.shift = true,
                "SUPER" | "META" | "CMD" | "COMMAND" => mods.super_key = true,
                _ => {
                    return Err(format!(
                        "invalid modifier '{token}' in shortcut '{trimmed}'"
                    ))
                }
            }
        } else {
            let key = parse_single_key(token)?;
            if key.is_modifier() {
                return Err(format!(
                    "shortcut '{trimmed}' must end with a non-modifier key"
                ));
            }
            primary = Some(key);
        }
    }

    let primary = primary.ok_or_else(|| format!("missing primary key in '{trimmed}'"))?;
    let mut parts: Vec<String> = Vec::with_capacity(5);
    if mods.ctrl {
        parts.push("Ctrl".to_string());
    }
    if mods.alt {
        parts.push("Alt".to_string());
    }
    if mods.shift {
        parts.push("Shift".to_string());
    }
    if mods.super_key {
        parts.push("Super".to_string());
    }
    parts.push(primary.canonical_token());

    Ok(ParsedShortcut {
        modifiers: mods,
        primary,
        canonical: parts.join("+"),
    })
}

// ============================================================================
// Deterministic Toggle / Push-to-Talk State Machine
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerAction {
    None,
    Toggle,
    StartPtt,
    StopPtt { hold_ms: u64 },
}

#[derive(Debug, Default)]
enum PttState {
    #[default]
    Idle,
    Pending(Instant),
    Active(Instant),
    Ignored,
}

#[derive(Debug, Default)]
pub struct TriggerMachine {
    was_down: bool,
    wait_for_release: bool,
    last_toggle_at: Option<Instant>,
    standalone_toggle_down_since: Option<Instant>,
    standalone_toggle_tainted: bool,
    ptt: PttState,
}

impl TriggerMachine {
    /// Resets state and requires observing a clean key-up (`down == false`) before accepting
    /// a new trigger so keys held over from shortcut recording never false-trigger or self-verify.
    pub fn reset(&mut self) {
        self.was_down = false;
        self.wait_for_release = true;
        self.standalone_toggle_down_since = None;
        self.standalone_toggle_tainted = false;
        self.ptt = PttState::Idle;
    }

    pub fn is_ptt_engaged(&self) -> bool {
        matches!(self.ptt, PttState::Pending(_) | PttState::Active(_))
    }

    pub fn is_ptt_pending(&self) -> bool {
        matches!(self.ptt, PttState::Pending(_))
    }

    pub fn is_ptt_active(&self) -> bool {
        matches!(self.ptt, PttState::Active(_))
    }

    pub fn is_standalone_toggle_pending(&self) -> bool {
        self.standalone_toggle_down_since.is_some()
    }

    pub fn force_ignore_ptt(&mut self) {
        self.ptt = PttState::Ignored;
    }

    pub fn update(
        &mut self,
        mode: DictationMode,
        down: bool,
        other_key_down: bool,
        now: Instant,
        is_standalone_modifier: bool,
        can_start_ptt: impl FnOnce() -> bool,
    ) -> TriggerAction {
        if self.wait_for_release {
            if down {
                return TriggerAction::None;
            }
            self.wait_for_release = false;
        }

        match mode {
            DictationMode::Toggle => {
                self.ptt = PttState::Idle;

                // Standalone modifier in Toggle mode (e.g. Right Ctrl / Right Alt) triggers on
                // a clean tap-release ONLY when no other key was pressed while held, so normal
                // chords like RightCtrl+C or AltGr+@ never misfire dictation.
                if is_standalone_modifier {
                    if down {
                        if !self.was_down {
                            self.standalone_toggle_down_since = Some(now);
                            self.standalone_toggle_tainted = other_key_down;
                        } else if other_key_down {
                            self.standalone_toggle_tainted = true;
                        }
                        self.was_down = true;
                        return TriggerAction::None;
                    }
                    self.was_down = false;
                    if let Some(started) = self.standalone_toggle_down_since.take() {
                        let tainted = self.standalone_toggle_tainted || other_key_down;
                        self.standalone_toggle_tainted = false;
                        let tap_ok = now.duration_since(started) <= STANDALONE_MOD_TAP_MAX;
                        let cooled_down = self
                            .last_toggle_at
                            .map(|t| now.duration_since(t) >= TOGGLE_POLL_COOLDOWN)
                            .unwrap_or(true);
                        if !tainted && tap_ok && cooled_down {
                            self.last_toggle_at = Some(now);
                            return TriggerAction::Toggle;
                        }
                    }
                    return TriggerAction::None;
                }

                self.standalone_toggle_down_since = None;
                self.standalone_toggle_tainted = false;
                let rising = down && !self.was_down;
                self.was_down = down;
                if rising {
                    let cooled_down = self
                        .last_toggle_at
                        .map(|t| now.duration_since(t) >= TOGGLE_POLL_COOLDOWN)
                        .unwrap_or(true);
                    if cooled_down {
                        self.last_toggle_at = Some(now);
                        return TriggerAction::Toggle;
                    }
                }
                TriggerAction::None
            }
            DictationMode::PushToTalk => {
                self.standalone_toggle_down_since = None;
                self.standalone_toggle_tainted = false;
                self.was_down = down;
                if !down {
                    let action = match self.ptt {
                        PttState::Active(started) => TriggerAction::StopPtt {
                            hold_ms: now.duration_since(started).as_millis() as u64,
                        },
                        _ => TriggerAction::None,
                    };
                    self.ptt = PttState::Idle;
                    return action;
                }
                let threshold = if is_standalone_modifier {
                    PTT_MODIFIER_HOLD_THRESHOLD
                } else {
                    PTT_COMBO_HOLD_THRESHOLD
                };
                match self.ptt {
                    PttState::Idle => {
                        self.ptt = PttState::Pending(now);
                        TriggerAction::None
                    }
                    PttState::Pending(since) if now.duration_since(since) >= threshold => {
                        if can_start_ptt() {
                            self.ptt = PttState::Active(now);
                            TriggerAction::StartPtt
                        } else {
                            self.ptt = PttState::Ignored;
                            TriggerAction::None
                        }
                    }
                    _ => TriggerAction::None,
                }
            }
        }
    }
}

fn dispatch_trigger(
    app: &AppHandle,
    action: TriggerAction,
    shortcut: &str,
    mode: DictationMode,
    backend: &str,
) {
    if is_capture_paused() || matches!(action, TriggerAction::None) {
        return;
    }

    if is_test_mode() {
        let payload = match action {
            TriggerAction::Toggle => ShortcutTestEventDto {
                phase: "verified".to_string(),
                shortcut: shortcut.to_string(),
                mode,
                backend: backend.to_string(),
                hold_ms: 0,
            },
            TriggerAction::StartPtt => ShortcutTestEventDto {
                phase: "pressed".to_string(),
                shortcut: shortcut.to_string(),
                mode,
                backend: backend.to_string(),
                hold_ms: 0,
            },
            TriggerAction::StopPtt { hold_ms } => ShortcutTestEventDto {
                phase: "verified".to_string(),
                shortcut: shortcut.to_string(),
                mode,
                backend: backend.to_string(),
                hold_ms,
            },
            TriggerAction::None => return,
        };
        let _ = app.emit(EVENT_SHORTCUT_TEST_EVENT, payload);
        return;
    }

    let state = app.state::<Arc<AppState>>();
    match action {
        TriggerAction::Toggle => {
            let _ = state.toggle_dictation(app, DictationSource::Hotkey);
        }
        TriggerAction::StartPtt => {
            PTT_MODIFIER_HELD.store(true, Ordering::Release);
            if state
                .start_dictation(app, DictationSource::PushToTalk)
                .is_err()
            {
                PTT_MODIFIER_HELD.store(false, Ordering::Release);
            }
        }
        TriggerAction::StopPtt { .. } => {
            PTT_MODIFIER_HELD.store(false, Ordering::Release);
            let _ = state.stop_dictation(app);
        }
        TriggerAction::None => {}
    }
}

// ============================================================================
// Unix CLI Control Socket (`$XDG_RUNTIME_DIR/btype.sock`)
// ============================================================================

/// Returns `$XDG_RUNTIME_DIR/btype.sock` (or `/tmp/btype-$UID.sock` fallback) on Unix.
pub fn control_socket_path() -> PathBuf {
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !runtime_dir.is_empty() {
            return PathBuf::from(runtime_dir).join("btype.sock");
        }
    }
    PathBuf::from(format!("/tmp/btype-{}.sock", current_uid()))
}

fn current_uid() -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self")
            .map(|m| m.uid())
            .unwrap_or(1000)
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// Sends a fast `< 5 ms` CLI control command (`toggle`, `start`, `stop`) to a running instance.
#[cfg(unix)]
pub fn send_cli_socket_command(cmd: &str) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let path = control_socket_path();
    let mut stream = UnixStream::connect(&path).map_err(|e| {
        format!(
            "Btype is not running or socket {} is unreachable ({e})",
            path.display()
        )
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    stream
        .write_all(format!("{cmd}\n").as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("failed to send '{cmd}' to Btype socket: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let _ = reader.read_line(&mut reply);
    if let Some(err) = reply.trim().strip_prefix("err:") {
        return Err(err.trim().to_string());
    }
    Ok(())
}

/// Spawns the Linux/Unix local IPC listener on `$XDG_RUNTIME_DIR/btype.sock` for Wayland hotkeys.
#[cfg(unix)]
pub fn spawn_unix_socket_server(app: AppHandle) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let path = control_socket_path();
    let _ = std::fs::remove_file(&path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let Ok(listener) = UnixListener::bind(&path) else {
        eprintln!(
            "[btype] warning: failed to bind control socket {}",
            path.display()
        );
        return;
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));

    let _ = std::thread::Builder::new()
        .name("btype-cli-sock".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut stream) = conn else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                let mut line = String::new();
                {
                    let mut reader = BufReader::new((&stream).take(64));
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                }
                let cmd = line.trim().to_ascii_lowercase();
                if is_test_mode() && matches!(cmd.as_str(), "toggle" | "start" | "stop") {
                    let _ = app.emit(
                        EVENT_SHORTCUT_TEST_EVENT,
                        ShortcutTestEventDto {
                            phase: "verified".to_string(),
                            shortcut: format!("btype --{cmd}"),
                            mode: DictationMode::Toggle,
                            backend: "cli_socket".to_string(),
                            hold_ms: 0,
                        },
                    );
                    let _ = stream.write_all(b"ok\n");
                    let _ = stream.flush();
                    continue;
                }
                let state = app.state::<Arc<AppState>>();
                let result = match cmd.as_str() {
                    "toggle" => state.toggle_dictation(&app, DictationSource::Cli),
                    "start" => state.start_dictation(&app, DictationSource::Cli),
                    "stop" => state.stop_dictation(&app),
                    "cancel" => state.cancel_dictation(&app),
                    "ping" => Ok(()),
                    _ => Err(AppError::InvalidArgument(format!(
                        "unknown socket command: {cmd}"
                    ))),
                };
                let reply = match result {
                    Ok(()) => "ok\n".to_string(),
                    Err(e) => format!("err: {e}\n"),
                };
                let _ = stream.write_all(reply.as_bytes());
                let _ = stream.flush();
            }
        });
}

#[cfg(unix)]
pub fn cleanup_unix_socket() {
    let _ = std::fs::remove_file(control_socket_path());
}

// ============================================================================
// Debounce Tracker for `tauri-plugin-global-shortcut`
// ============================================================================

#[derive(Default)]
struct DebounceTracker {
    last_pressed: Option<Instant>,
    last_released: Option<Instant>,
}

impl DebounceTracker {
    fn accept(&mut self, state: ShortcutState) -> bool {
        let now = Instant::now();
        match state {
            ShortcutState::Pressed => {
                if self
                    .last_pressed
                    .is_some_and(|t| now.duration_since(t) < SHORTCUT_DEBOUNCE)
                {
                    return false;
                }
                self.last_pressed = Some(now);
                true
            }
            ShortcutState::Released => {
                if self
                    .last_released
                    .is_some_and(|t| now.duration_since(t) < SHORTCUT_DEBOUNCE)
                {
                    return false;
                }
                self.last_released = Some(now);
                true
            }
        }
    }
}

// ============================================================================
// Linux Generalized `evdev` Bitmap Monitor (Wayland + X11, Zero Keylogging)
// ============================================================================

#[cfg(any(target_os = "linux", test))]
pub(crate) fn evdev_bit_is_set(bits: &[u8; 32], code: usize) -> bool {
    let byte_idx = code / 8;
    byte_idx < bits.len() && (bits[byte_idx] & (1 << (code % 8))) != 0
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn matches_evdev_bits(parsed: &ParsedShortcut, bits: &[u8; 32]) -> bool {
    let primary_code = parsed.primary.evdev_code();
    if !evdev_bit_is_set(bits, primary_code) {
        return false;
    }

    let ctrl_down = evdev_bit_is_set(bits, 29) || evdev_bit_is_set(bits, 97);
    let alt_down = evdev_bit_is_set(bits, 56) || evdev_bit_is_set(bits, 100);
    let shift_down = evdev_bit_is_set(bits, 42) || evdev_bit_is_set(bits, 54);
    let super_down = evdev_bit_is_set(bits, 125) || evdev_bit_is_set(bits, 126);

    if parsed.is_standalone_modifier() {
        let primary_is_ctrl = matches!(
            parsed.primary,
            ShortcutKey::ControlLeft | ShortcutKey::ControlRight
        );
        let primary_is_alt = matches!(parsed.primary, ShortcutKey::AltLeft | ShortcutKey::AltRight);
        let primary_is_shift = matches!(
            parsed.primary,
            ShortcutKey::ShiftLeft | ShortcutKey::ShiftRight
        );
        let primary_is_super = matches!(
            parsed.primary,
            ShortcutKey::SuperLeft | ShortcutKey::SuperRight
        );
        if !primary_is_ctrl && ctrl_down {
            return false;
        }
        if !primary_is_alt && alt_down {
            return false;
        }
        if !primary_is_shift && shift_down {
            return false;
        }
        if !primary_is_super && super_down {
            return false;
        }
        return true;
    }

    // Combo or non-modifier key: require exact modifier set so e.g. Ctrl+Alt+Space
    // does not fire Alt+Space.
    ctrl_down == parsed.modifiers.ctrl
        && alt_down == parsed.modifiers.alt
        && shift_down == parsed.modifiers.shift
        && super_down == parsed.modifiers.super_key
}

/// Returns `true` if any key OTHER than the standalone modifier's own evdev bit is held.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn evdev_has_other_key_down(parsed: &ParsedShortcut, bits: &[u8; 32]) -> bool {
    let target = parsed.primary.evdev_code();
    let target_byte = target / 8;
    let target_mask = 1u8 << (target % 8);
    for (idx, &byte) in bits.iter().enumerate() {
        let masked = if idx == target_byte {
            byte & !target_mask
        } else {
            byte
        };
        if masked != 0 {
            return true;
        }
    }
    false
}

#[cfg(target_os = "linux")]
mod linux_evdev {
    use super::*;
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::sync::atomic::AtomicU64;
    use voice_core::PipelineState;

    type KeyBits = [u8; 32];
    const POLL_IDLE: Duration = Duration::from_millis(14);
    const POLL_ACTIVE: Duration = Duration::from_millis(8);
    const POLL_DISABLED: Duration = Duration::from_millis(120);
    const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(2500);

    #[derive(Clone)]
    pub struct EvdevTarget {
        pub shortcut: ParsedShortcut,
        pub mode: DictationMode,
    }

    struct EvdevMonitor {
        target: Arc<RwLock<Option<EvdevTarget>>>,
        generation: Arc<AtomicU64>,
    }

    fn read_key_bits(file: &File, capabilities: bool) -> Option<KeyBits> {
        let mut bits: KeyBits = [0u8; 32];
        let nr = if capabilities { 0x21 } else { 0x18 }; // EVIOCGBIT(EV_KEY), EVIOCGKEY
        let request = libc::_IOR::<KeyBits>(b'E' as u32, nr);
        // SAFETY: fd is borrowed and the writable buffer matches the ioctl's encoded length.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), request, bits.as_mut_ptr()) };
        (result >= 0).then_some(bits)
    }

    fn is_keyboard_device(file: &File) -> bool {
        let Some(caps) = read_key_bits(file, true) else {
            return false;
        };
        // Check KEY_SPACE (57) or KEY_RIGHTALT (100) or KEY_ENTER (28) to filter real keyboards.
        evdev_bit_is_set(&caps, 57) || evdev_bit_is_set(&caps, 100) || evdev_bit_is_set(&caps, 28)
    }

    pub fn keyboards() -> Vec<File> {
        std::fs::read_dir("/dev/input")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"event"))
            .filter_map(|entry| File::open(entry.path()).ok())
            .filter(is_keyboard_device)
            .collect()
    }

    pub fn has_accessible_keyboard() -> bool {
        !keyboards().is_empty()
    }

    fn query_session_unlocked() -> bool {
        if !std::path::Path::new("/run/systemd/seats").exists() {
            return true;
        }
        let Ok(out) = std::process::Command::new("loginctl")
            .args(["show-session", "auto", "-p", "Active", "-p", "LockedHint"])
            .output()
        else {
            return true;
        };
        if !out.status.success() {
            return std::env::var_os("XDG_SESSION_ID")
                .map(|v| v.is_empty())
                .unwrap_or(true);
        }
        let status = String::from_utf8_lossy(&out.stdout);
        let active_ok = !status.lines().any(|l| l == "Active=no");
        let unlocked_ok = !status.lines().any(|l| l == "LockedHint=yes");
        active_ok && unlocked_ok
    }

    /// Configures or disables the generalized `evdev` monitor without spawning duplicate threads.
    /// Returns `true` when at least one readable `/dev/input` keyboard is currently accessible.
    /// When no keyboard is accessible, clears any armed target so fallback paths never double-fire.
    pub fn configure(app: &AppHandle, next_target: Option<EvdevTarget>) -> Result<bool, AppError> {
        let accessible = has_accessible_keyboard();
        let effective_target = if accessible { next_target } else { None };

        if let Some(monitor) = app.try_state::<EvdevMonitor>() {
            if let Ok(mut guard) = monitor.target.write() {
                *guard = effective_target;
            }
            monitor.generation.fetch_add(1, Ordering::AcqRel);
            PTT_MODIFIER_HELD.store(false, Ordering::Release);
            return Ok(accessible);
        }

        if effective_target.is_none() {
            PTT_MODIFIER_HELD.store(false, Ordering::Release);
            return Ok(accessible);
        }

        let target = Arc::new(RwLock::new(effective_target));
        let generation = Arc::new(AtomicU64::new(1));
        let target_bg = Arc::clone(&target);
        let gen_bg = Arc::clone(&generation);
        let handle = app.clone();

        std::thread::Builder::new()
            .name("btype-evdev-hotkeys".into())
            .spawn(move || {
                let state = handle.state::<Arc<AppState>>();
                let mut devices = keyboards();
                let mut machine = TriggerMachine::default();
                let mut seen_gen = gen_bg.load(Ordering::Acquire);
                let mut session_unlocked = query_session_unlocked();
                let mut check_lock = Instant::now() + LOCK_CHECK_INTERVAL;
                let mut rescan = Instant::now() + Duration::from_secs(3);

                while !state.is_quitting() {
                    let cur_gen = gen_bg.load(Ordering::Acquire);
                    if cur_gen != seen_gen {
                        seen_gen = cur_gen;
                        machine.reset();
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        devices = keyboards();
                        rescan = Instant::now() + Duration::from_secs(3);
                    }

                    let active_target = target_bg.read().ok().and_then(|g| g.clone());
                    let Some(binding) = active_target else {
                        if !devices.is_empty() {
                            devices.clear();
                        }
                        machine.reset();
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        std::thread::sleep(POLL_DISABLED);
                        continue;
                    };

                    if is_capture_paused() {
                        machine.reset();
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        std::thread::sleep(Duration::from_millis(25));
                        continue;
                    }

                    let now = Instant::now();
                    if now >= rescan && !machine.is_ptt_engaged() {
                        devices = keyboards();
                        rescan = now + Duration::from_secs(3);
                    }

                    if devices.is_empty() {
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    }

                    // Aggregate key bitmaps across keyboards so external/split keyboards work seamlessly.
                    let mut combined: KeyBits = [0u8; 32];
                    for dev in &devices {
                        if let Some(bits) = read_key_bits(dev, false) {
                            for (dst, src) in combined.iter_mut().zip(bits.iter()) {
                                *dst |= *src;
                            }
                        }
                    }

                    let down = matches_evdev_bits(&binding.shortcut, &combined);
                    let other_key_down = binding.shortcut.is_standalone_modifier()
                        && binding.mode == DictationMode::Toggle
                        && (down || machine.is_standalone_toggle_pending())
                        && evdev_has_other_key_down(&binding.shortcut, &combined);

                    if now >= check_lock && !machine.is_ptt_pending() {
                        let on_edge = (down && !machine.is_ptt_engaged())
                            || (!down && machine.is_ptt_active());
                        if !on_edge {
                            check_lock = now + LOCK_CHECK_INTERVAL;
                            session_unlocked = query_session_unlocked();
                            if !session_unlocked && machine.is_ptt_active() {
                                machine.force_ignore_ptt();
                                PTT_MODIFIER_HELD.store(false, Ordering::Release);
                                if !is_test_mode() {
                                    let _ = state.cancel_dictation(&handle);
                                }
                            }
                        }
                    }

                    if !down {
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                    }

                    let action = machine.update(
                        binding.mode,
                        down,
                        other_key_down,
                        now,
                        binding.shortcut.is_standalone_modifier(),
                        || {
                            if !session_unlocked {
                                return false;
                            }
                            if is_test_mode() {
                                return true;
                            }
                            matches!(
                                state.current_pipeline_state(),
                                PipelineState::Idle | PipelineState::Error
                            )
                        },
                    );

                    if binding.mode == DictationMode::PushToTalk && !is_test_mode() {
                        PTT_MODIFIER_HELD
                            .store(down && machine.is_ptt_engaged(), Ordering::Release);
                    }

                    if session_unlocked || matches!(action, TriggerAction::StopPtt { .. }) {
                        if !session_unlocked && matches!(action, TriggerAction::StopPtt { .. }) {
                            if !is_test_mode() {
                                let _ = state.cancel_dictation(&handle);
                            }
                        } else {
                            dispatch_trigger(
                                &handle,
                                action,
                                &binding.shortcut.canonical,
                                binding.mode,
                                "linux_evdev",
                            );
                        }
                    }

                    let sleep_dur = if machine.is_ptt_engaged() {
                        POLL_ACTIVE
                    } else {
                        POLL_IDLE
                    };
                    std::thread::sleep(sleep_dur);
                }
                PTT_MODIFIER_HELD.store(false, Ordering::Release);
            })
            .map_err(|e| AppError::Shortcut(e.to_string()))?;

        app.manage(EvdevMonitor { target, generation });
        Ok(accessible)
    }
}

// ============================================================================
// Windows Targeted `GetAsyncKeyState` Poller (Zero WH_KEYBOARD_LL Hooks!)
// ============================================================================

#[cfg(any(target_os = "windows", test))]
pub(crate) fn matches_win_keystate(
    parsed: &ParsedShortcut,
    is_down: impl Fn(i32) -> bool,
) -> bool {
    let primary_vk = parsed.primary.win32_vk();
    if !is_down(primary_vk) {
        return false;
    }

    let lctrl = is_down(0xA2);
    let rctrl = is_down(0xA3);
    let ctrl_down = lctrl || rctrl;
    let alt_down = is_down(0xA4) || is_down(0xA5);
    let shift_down = is_down(0xA0) || is_down(0xA1);
    let super_down = is_down(0x5B) || is_down(0x5C);

    if parsed.is_standalone_modifier() {
        let primary_is_ctrl = matches!(
            parsed.primary,
            ShortcutKey::ControlLeft | ShortcutKey::ControlRight
        );
        let primary_is_alt = matches!(parsed.primary, ShortcutKey::AltLeft | ShortcutKey::AltRight);
        let primary_is_shift = matches!(
            parsed.primary,
            ShortcutKey::ShiftLeft | ShortcutKey::ShiftRight
        );
        let primary_is_super = matches!(
            parsed.primary,
            ShortcutKey::SuperLeft | ShortcutKey::SuperRight
        );
        // On Windows international/AltGr layouts, Right Alt synthesizes VK_LCONTROL alongside VK_RMENU.
        let ignore_synthesized_lctrl =
            matches!(parsed.primary, ShortcutKey::AltRight) && lctrl && !rctrl;
        if !primary_is_ctrl && ctrl_down && !ignore_synthesized_lctrl {
            return false;
        }
        if !primary_is_alt && alt_down {
            return false;
        }
        if !primary_is_shift && shift_down {
            return false;
        }
        if !primary_is_super && super_down {
            return false;
        }
        return true;
    }

    ctrl_down == parsed.modifiers.ctrl
        && alt_down == parsed.modifiers.alt
        && shift_down == parsed.modifiers.shift
        && super_down == parsed.modifiers.super_key
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn win_has_other_key_down(
    parsed: &ParsedShortcut,
    is_down: impl Fn(i32) -> bool,
) -> bool {
    let target_vk = parsed.primary.win32_vk();
    let ignore_altgr_lctrl = matches!(parsed.primary, ShortcutKey::AltRight);
    for vk in 0x08..=0xDF {
        if vk == target_vk || matches!(vk, 0x10..=0x12) {
            continue;
        }
        if ignore_altgr_lctrl && vk == 0xA2 {
            continue;
        }
        if is_down(vk) {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
mod windows_poll {
    use super::*;
    use std::sync::atomic::AtomicU64;
    use voice_core::PipelineState;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    const POLL_IDLE: Duration = Duration::from_millis(12);
    const POLL_ACTIVE: Duration = Duration::from_millis(8);
    const POLL_DISABLED: Duration = Duration::from_millis(120);

    #[derive(Clone)]
    pub struct WinTarget {
        pub shortcut: ParsedShortcut,
        pub mode: DictationMode,
    }

    struct WinMonitor {
        target: Arc<RwLock<Option<WinTarget>>>,
        generation: Arc<AtomicU64>,
    }

    fn is_vk_physically_down(vk: i32) -> bool {
        // SAFETY: `GetAsyncKeyState` is a pure read-only Win32 key-state query (zero hooks).
        // Check MSB (`0x8000`) for current physical down state, never `!= 0`.
        unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
    }

    pub fn configure(app: &AppHandle, next_target: Option<WinTarget>) -> Result<(), AppError> {
        if let Some(monitor) = app.try_state::<WinMonitor>() {
            if let Ok(mut guard) = monitor.target.write() {
                *guard = next_target;
            }
            monitor.generation.fetch_add(1, Ordering::AcqRel);
            PTT_MODIFIER_HELD.store(false, Ordering::Release);
            return Ok(());
        }

        if next_target.is_none() {
            PTT_MODIFIER_HELD.store(false, Ordering::Release);
            return Ok(());
        }

        let target = Arc::new(RwLock::new(next_target));
        let generation = Arc::new(AtomicU64::new(1));
        let target_bg = Arc::clone(&target);
        let gen_bg = Arc::clone(&generation);
        let handle = app.clone();

        std::thread::Builder::new()
            .name("btype-win-hotkeys".into())
            .spawn(move || {
                let state = handle.state::<Arc<AppState>>();
                let mut machine = TriggerMachine::default();
                let mut seen_gen = gen_bg.load(Ordering::Acquire);

                while !state.is_quitting() {
                    let cur_gen = gen_bg.load(Ordering::Acquire);
                    if cur_gen != seen_gen {
                        seen_gen = cur_gen;
                        machine.reset();
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                    }

                    let active_target = target_bg.read().ok().and_then(|g| g.clone());
                    let Some(binding) = active_target else {
                        machine.reset();
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        std::thread::sleep(POLL_DISABLED);
                        continue;
                    };

                    if is_capture_paused() {
                        machine.reset();
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                        std::thread::sleep(Duration::from_millis(25));
                        continue;
                    }

                    let now = Instant::now();
                    let down = matches_win_keystate(&binding.shortcut, is_vk_physically_down);
                    let other_key_down = binding.shortcut.is_standalone_modifier()
                        && binding.mode == DictationMode::Toggle
                        && (down || machine.is_standalone_toggle_pending())
                        && win_has_other_key_down(&binding.shortcut, is_vk_physically_down);

                    if !down {
                        PTT_MODIFIER_HELD.store(false, Ordering::Release);
                    }

                    let action = machine.update(
                        binding.mode,
                        down,
                        other_key_down,
                        now,
                        binding.shortcut.is_standalone_modifier(),
                        || {
                            if is_test_mode() {
                                return true;
                            }
                            matches!(
                                state.current_pipeline_state(),
                                PipelineState::Idle | PipelineState::Error
                            )
                        },
                    );

                    if binding.mode == DictationMode::PushToTalk && !is_test_mode() {
                        PTT_MODIFIER_HELD
                            .store(down && machine.is_ptt_engaged(), Ordering::Release);
                    }

                    dispatch_trigger(
                        &handle,
                        action,
                        &binding.shortcut.canonical,
                        binding.mode,
                        "windows_keystate",
                    );

                    let sleep_dur = if machine.is_ptt_engaged() {
                        POLL_ACTIVE
                    } else {
                        POLL_IDLE
                    };
                    std::thread::sleep(sleep_dur);
                }
                PTT_MODIFIER_HELD.store(false, Ordering::Release);
            })
            .map_err(|e| AppError::Shortcut(e.to_string()))?;

        app.manage(WinMonitor { target, generation });
        Ok(())
    }
}

// ============================================================================
// Unified Cross-Platform Shortcut Registration
// ============================================================================

/// Registers the active global shortcut across Linux (Wayland & X11) and Windows,
/// returning and broadcasting an authoritative `ShortcutStatusDto` (never silently failing).
pub fn register_shortcuts(app: &AppHandle, shortcuts: &ShortcutsSettings) -> ShortcutStatusDto {
    let _guard = register_mutex().lock().unwrap_or_else(|e| e.into_inner());
    register_shortcuts_locked(app, shortcuts)
}

fn register_shortcuts_locked(app: &AppHandle, shortcuts: &ShortcutsSettings) -> ShortcutStatusDto {
    PTT_MODIFIER_HELD.store(false, Ordering::Release);
    let manager = app.global_shortcut();
    let _ = manager.unregister_all();

    let mode = shortcuts.mode;
    let active_raw = shortcuts.active_binding().to_string();

    #[cfg(target_os = "linux")]
    let wayland_portal = if detect_display_server() == DisplayServer::Wayland {
        probe_wayland_global_shortcuts_portal().to_string()
    } else {
        "not_applicable".to_string()
    };
    #[cfg(not(target_os = "linux"))]
    let wayland_portal = "not_applicable".to_string();

    #[cfg(target_os = "linux")]
    let evdev_ok = linux_evdev::has_accessible_keyboard();
    #[cfg(not(target_os = "linux"))]
    let evdev_ok = false;

    if active_raw.is_empty() {
        #[cfg(target_os = "linux")]
        let _ = linux_evdev::configure(app, None);
        #[cfg(target_os = "windows")]
        let _ = windows_poll::configure(app, None);
        return update_status(
            app,
            ShortcutStatusDto {
                registered: false,
                backend: "unconfigured".to_string(),
                active_shortcut: String::new(),
                mode,
                error: Some("No shortcut is assigned for the current activation mode.".into()),
                remediation: Some("Choose a shortcut key or combination to enable dictation.".into()),
                evdev_accessible: evdev_ok,
                wayland_portal_status: wayland_portal,
            },
        );
    }

    let parsed = match parse_shortcut(&active_raw) {
        Ok(p) => p,
        Err(err) => {
            #[cfg(target_os = "linux")]
            let _ = linux_evdev::configure(app, None);
            #[cfg(target_os = "windows")]
            let _ = windows_poll::configure(app, None);
            return update_status(
                app,
                ShortcutStatusDto {
                    registered: false,
                    backend: "registration_failed".to_string(),
                    active_shortcut: active_raw,
                    mode,
                    error: Some(format!("Invalid shortcut: {err}")),
                    remediation: Some(
                        "Try a combination like Ctrl+Shift+Space, Alt+Space, or a trigger key like Right Alt or F8."
                            .into(),
                    ),
                    evdev_accessible: evdev_ok,
                    wayland_portal_status: wayland_portal,
                },
            );
        }
    };

    #[cfg(target_os = "linux")]
    {
        let server = detect_display_server();
        let use_evdev = server == DisplayServer::Wayland
            || parsed.is_standalone_modifier()
            || mode == DictationMode::PushToTalk;

        if use_evdev {
            match linux_evdev::configure(
                app,
                Some(linux_evdev::EvdevTarget {
                    shortcut: parsed.clone(),
                    mode,
                }),
            ) {
                Ok(true) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: true,
                            backend: "linux_evdev".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: None,
                            remediation: None,
                            evdev_accessible: true,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
                Ok(false) => {
                    // On pure X11 with a non-modifier combo, fall back to X11 global-shortcut.
                    if server == DisplayServer::X11 {
                        if let Some(accel) = parsed.to_global_hotkey_string() {
                            if register_tauri_global_shortcut(
                                app,
                                &accel,
                                &parsed.canonical,
                                mode,
                                "x11_global_shortcut",
                            )
                            .is_ok()
                            {
                                return update_status(
                                    app,
                                    ShortcutStatusDto {
                                        registered: true,
                                        backend: "x11_global_shortcut".to_string(),
                                        active_shortcut: parsed.canonical,
                                        mode,
                                        error: None,
                                        remediation: None,
                                        evdev_accessible: false,
                                        wayland_portal_status: wayland_portal,
                                    },
                                );
                            }
                        }
                    }

                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: false,
                            backend: "unavailable_evdev_permission".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: Some(
                                "Linux needs read access to /dev/input (input group) to listen for global shortcuts on Wayland."
                                    .into(),
                            ),
                            remediation: Some("sudo usermod -aG input $USER".into()),
                            evdev_accessible: false,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
                Err(err) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: false,
                            backend: "registration_failed".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: Some(err.to_string()),
                            remediation: Some(
                                "Retry or bind `btype --toggle` in your desktop environment settings."
                                    .into(),
                            ),
                            evdev_accessible: evdev_ok,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
            }
        }

        // Pure X11 Toggle combo: disable evdev and register via X11 XGrabKey so the keystroke is consumed cleanly.
        let _ = linux_evdev::configure(app, None);
        if let Some(accel) = parsed.to_global_hotkey_string() {
            match register_tauri_global_shortcut(
                app,
                &accel,
                &parsed.canonical,
                mode,
                "x11_global_shortcut",
            ) {
                Ok(()) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: true,
                            backend: "x11_global_shortcut".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: None,
                            remediation: None,
                            evdev_accessible: evdev_ok,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
                Err(err) => {
                    // Fallback to evdev on X11 if XGrabKey conflicted with another app
                    if evdev_ok
                        && linux_evdev::configure(
                            app,
                            Some(linux_evdev::EvdevTarget {
                                shortcut: parsed.clone(),
                                mode,
                            }),
                        )
                        .unwrap_or(false)
                    {
                        return update_status(
                            app,
                            ShortcutStatusDto {
                                registered: true,
                                backend: "linux_evdev".to_string(),
                                active_shortcut: parsed.canonical,
                                mode,
                                error: None,
                                remediation: None,
                                evdev_accessible: true,
                                wayland_portal_status: wayland_portal,
                            },
                        );
                    }
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: false,
                            backend: "registration_failed".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: Some(err),
                            remediation: Some(
                                "Another application may already own this shortcut. Choose another key combination."
                                    .into(),
                            ),
                            evdev_accessible: evdev_ok,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        // Use Win32 `GetAsyncKeyState` polling for Push-to-Talk (accurate key-up release)
        // and standalone modifier keys (AltRight, ControlRight, ShiftRight).
        if mode == DictationMode::PushToTalk || parsed.is_standalone_modifier() {
            match windows_poll::configure(
                app,
                Some(windows_poll::WinTarget {
                    shortcut: parsed.clone(),
                    mode,
                }),
            ) {
                Ok(()) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: true,
                            backend: "windows_keystate".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: None,
                            remediation: None,
                            evdev_accessible: false,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
                Err(err) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: false,
                            backend: "registration_failed".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: Some(err.to_string()),
                            remediation: Some(
                                "Choose a different shortcut such as Ctrl+Shift+Space, Right Ctrl, or F8."
                                    .into(),
                            ),
                            evdev_accessible: false,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
            }
        }

        // Windows Toggle combo: disable keystate poller and register via `RegisterHotKey`
        // so the combo is cleanly intercepted without typing into the active window.
        let _ = windows_poll::configure(app, None);
        if let Some(accel) = parsed.to_global_hotkey_string() {
            match register_tauri_global_shortcut(
                app,
                &accel,
                &parsed.canonical,
                mode,
                "windows_global_shortcut",
            ) {
                Ok(()) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: true,
                            backend: "windows_global_shortcut".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: None,
                            remediation: None,
                            evdev_accessible: false,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
                Err(err) => {
                    return update_status(
                        app,
                        ShortcutStatusDto {
                            registered: false,
                            backend: "registration_failed".to_string(),
                            active_shortcut: parsed.canonical,
                            mode,
                            error: Some(err),
                            remediation: Some(
                                "Another app or Windows shortcut already uses this key. Try Ctrl+Shift+Space, Right Ctrl, or F8."
                                    .into(),
                            ),
                            evdev_accessible: false,
                            wayland_portal_status: wayland_portal,
                        },
                    );
                }
            }
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        if let Some(accel) = parsed.to_global_hotkey_string() {
            if let Ok(()) = register_tauri_global_shortcut(
                app,
                &accel,
                &parsed.canonical,
                mode,
                "global_shortcut",
            ) {
                return update_status(
                    app,
                    ShortcutStatusDto {
                        registered: true,
                        backend: "global_shortcut".to_string(),
                        active_shortcut: parsed.canonical,
                        mode,
                        error: None,
                        remediation: None,
                        evdev_accessible: false,
                        wayland_portal_status: wayland_portal,
                    },
                );
            }
        }
    }

    update_status(
        app,
        ShortcutStatusDto {
            registered: false,
            backend: "registration_failed".to_string(),
            active_shortcut: parsed.canonical,
            mode,
            error: Some("Failed to register shortcut on this platform.".into()),
            remediation: Some("Choose another key combination and test again.".into()),
            evdev_accessible: evdev_ok,
            wayland_portal_status: wayland_portal,
        },
    )
}

fn register_tauri_global_shortcut(
    app: &AppHandle,
    accel: &str,
    canonical: &str,
    mode: DictationMode,
    backend_name: &'static str,
) -> Result<(), String> {
    let manager = app.global_shortcut();
    let debounce = Arc::new(Mutex::new(DebounceTracker::default()));
    let canonical_owned = canonical.to_string();
    let ptt_started = Arc::new(Mutex::new(None::<Instant>));

    manager
        .on_shortcut(accel, move |app_handle, _shortcut, event| {
            let allowed = debounce
                .lock()
                .map(|mut d| d.accept(event.state))
                .unwrap_or(true);
            if !allowed {
                return;
            }
            let action = match mode {
                DictationMode::Toggle => {
                    if event.state == ShortcutState::Pressed {
                        TriggerAction::Toggle
                    } else {
                        TriggerAction::None
                    }
                }
                DictationMode::PushToTalk => match event.state {
                    ShortcutState::Pressed => {
                        if let Ok(mut guard) = ptt_started.lock() {
                            *guard = Some(Instant::now());
                        }
                        TriggerAction::StartPtt
                    }
                    ShortcutState::Released => {
                        let maybe_started = ptt_started.lock().ok().and_then(|mut g| g.take());
                        match maybe_started {
                            Some(t) => TriggerAction::StopPtt {
                                hold_ms: t.elapsed().as_millis() as u64,
                            },
                            None => TriggerAction::None,
                        }
                    }
                },
            };
            dispatch_trigger(app_handle, action, &canonical_owned, mode, backend_name);
        })
        .map_err(|err| format!("failed to register shortcut '{canonical}': {err}"))
}

// ============================================================================
// Platform Capability Probing
// ============================================================================

/// Probes OS, display server, injector ladder, Wayland portal status, and GPU safeguards.
pub fn probe_platform_capabilities() -> PlatformCapabilitiesDto {
    let server = detect_display_server();
    let default_delay = resolve_settle_delay_ms(None, server) as u32;

    #[cfg(target_os = "linux")]
    let nvidia_detected = std::path::Path::new("/sys/module/nvidia").exists();
    #[cfg(not(target_os = "linux"))]
    let nvidia_detected = false;

    let dmabuf_disabled = std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    #[cfg(target_os = "windows")]
    {
        PlatformCapabilitiesDto {
            os: "windows".to_string(),
            display_server: "windows".to_string(),
            active_injector_tier: "Win32 SendInput (UTF-16) + Clipboard-Swap".to_string(),
            available_injector_tiers: vec![
                "win32_sendinput".to_string(),
                "clipboard_swap".to_string(),
            ],
            supports_auto_type: true,
            supports_active_window_query: true,
            wayland_portal_status: "not_applicable".to_string(),
            cli_trigger_command: "btype --toggle".to_string(),
            nvidia_detected,
            dmabuf_disabled,
            default_clipboard_restore_delay_ms: default_delay,
        }
    }

    #[cfg(target_os = "linux")]
    {
        use crate::injector::linux_wayland::{
            command_exists, is_gnome_wayland, probe_wayland_tier, WaylandInjectorTier,
        };

        match server {
            DisplayServer::X11 => {
                let ibus_ready = crate::injector::linux_ibus::is_available();
                let mut available = Vec::new();
                if ibus_ready {
                    available.push("ibus_direct".to_string());
                }
                available.push("x11_clipboard_xtest".to_string());
                available.push("clipboard_only".to_string());
                PlatformCapabilitiesDto {
                    os: "linux".to_string(),
                    display_server: "x11".to_string(),
                    active_injector_tier: if ibus_ready {
                        "IBus direct (zero-clipboard)".to_string()
                    } else {
                        "x11rb Clipboard-Swap + XTest".to_string()
                    },
                    available_injector_tiers: available,
                    supports_auto_type: true,
                    supports_active_window_query: true,
                    wayland_portal_status: "not_applicable".to_string(),
                    cli_trigger_command: "btype --toggle".to_string(),
                    nvidia_detected,
                    dmabuf_disabled,
                    default_clipboard_restore_delay_ms: default_delay,
                }
            }
            DisplayServer::Wayland => {
                let tier = probe_wayland_tier();
                let active_label = match tier {
                    WaylandInjectorTier::Wtype => "wtype (zwp_virtual_keyboard_v1)".to_string(),
                    WaylandInjectorTier::Ibus => "IBus direct (zero-clipboard)".to_string(),
                    WaylandInjectorTier::YdotoolClipboard => "clipboard_swap + ydotool".to_string(),
                    WaylandInjectorTier::PortalRemoteDesktop => {
                        "xdg-desktop-portal RemoteDesktop".to_string()
                    }
                    WaylandInjectorTier::ClipboardOnly => "clipboard_only".to_string(),
                };

                let mut available = Vec::new();
                if !is_gnome_wayland() && command_exists("wtype") {
                    available.push("wtype".to_string());
                }
                if crate::injector::linux_ibus::is_available() {
                    available.push("ibus_direct".to_string());
                }
                if command_exists("ydotool") {
                    available.push("clipboard_swap + ydotool".to_string());
                }
                if command_exists("wl-copy") {
                    available.push("wl-copy".to_string());
                }
                available.push("clipboard_only".to_string());

                let has_hypr_or_sway = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
                    .map(|v| !v.is_empty())
                    .unwrap_or(false)
                    || std::env::var("SWAYSOCK")
                        .map(|v| !v.is_empty())
                        .unwrap_or(false);

                let portal_status = probe_wayland_global_shortcuts_portal();

                PlatformCapabilitiesDto {
                    os: "linux".to_string(),
                    display_server: "wayland".to_string(),
                    active_injector_tier: active_label,
                    available_injector_tiers: available,
                    supports_auto_type: matches!(
                        tier,
                        WaylandInjectorTier::Wtype
                            | WaylandInjectorTier::Ibus
                            | WaylandInjectorTier::YdotoolClipboard
                    ),
                    supports_active_window_query: has_hypr_or_sway,
                    wayland_portal_status: portal_status.to_string(),
                    cli_trigger_command: "btype --toggle".to_string(),
                    nvidia_detected,
                    dmabuf_disabled,
                    default_clipboard_restore_delay_ms: default_delay,
                }
            }
            _ => PlatformCapabilitiesDto {
                os: "linux".to_string(),
                display_server: server.as_str().to_string(),
                active_injector_tier: "clipboard_only".to_string(),
                available_injector_tiers: vec!["clipboard_only".to_string()],
                supports_auto_type: false,
                supports_active_window_query: false,
                wayland_portal_status: "unavailable".to_string(),
                cli_trigger_command: "btype --toggle".to_string(),
                nvidia_detected,
                dmabuf_disabled,
                default_clipboard_restore_delay_ms: default_delay,
            },
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        PlatformCapabilitiesDto {
            os: std::env::consts::OS.to_string(),
            display_server: server.as_str().to_string(),
            active_injector_tier: "clipboard_only".to_string(),
            available_injector_tiers: vec!["clipboard_only".to_string()],
            supports_auto_type: false,
            supports_active_window_query: false,
            wayland_portal_status: "not_applicable".to_string(),
            cli_trigger_command: "btype --toggle".to_string(),
            nvidia_detected,
            dmabuf_disabled,
            default_clipboard_restore_delay_ms: default_delay,
        }
    }
}

/// Checks whether XDG `org.freedesktop.portal.GlobalShortcuts` appears available on Wayland.
#[cfg(target_os = "linux")]
fn probe_wayland_global_shortcuts_portal() -> &'static str {
    let has_dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if !has_dbus {
        return "unavailable";
    }
    let portal_dirs = [
        "/usr/share/xdg-desktop-portal/portals",
        "/usr/local/share/xdg-desktop-portal/portals",
    ];
    for dir in portal_dirs {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if let Ok(contents) = std::fs::read_to_string(entry.path()) {
                    if contents.contains("org.freedesktop.impl.portal.GlobalShortcuts") {
                        return "available";
                    }
                }
            }
        }
    }
    "unavailable"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_bit(bits: &mut [u8; 32], code: usize) {
        bits[code / 8] |= 1 << (code % 8);
    }

    #[test]
    fn parses_combos_and_standalone_trigger_keys() {
        let alt_space = parse_shortcut("Alt+Space").expect("Alt+Space");
        assert!(alt_space.modifiers.alt);
        assert_eq!(alt_space.primary, ShortcutKey::Space);
        assert_eq!(alt_space.canonical, "Alt+Space");
        assert_eq!(
            alt_space.to_global_hotkey_string().as_deref(),
            Some("Alt+Space")
        );

        let ctrl_shift_space =
            parse_shortcut("control + shift + space").expect("Ctrl+Shift+Space");
        assert_eq!(ctrl_shift_space.canonical, "Ctrl+Shift+Space");
        assert_eq!(
            ctrl_shift_space.to_global_hotkey_string().as_deref(),
            Some("Ctrl+Shift+Space")
        );

        let right_alt = parse_shortcut("AltRight").expect("AltRight");
        assert!(right_alt.is_standalone_modifier());
        assert_eq!(right_alt.canonical, "AltRight");
        assert_eq!(right_alt.to_global_hotkey_string(), None);

        let right_ctrl = parse_shortcut("ControlRight").expect("ControlRight");
        assert!(right_ctrl.is_standalone_modifier());
        assert_eq!(right_ctrl.canonical, "ControlRight");
        assert_eq!(right_ctrl.to_global_hotkey_string(), None);

        let f8 = parse_shortcut("F8").expect("F8");
        assert!(!f8.is_standalone_modifier());
        assert_eq!(f8.to_global_hotkey_string().as_deref(), Some("F8"));

        // Plain typing keys without modifiers must be rejected
        assert!(parse_shortcut("A").is_err());
        assert!(parse_shortcut("Space").is_err());
        assert!(parse_shortcut("").is_err());
    }

    #[test]
    fn evdev_matcher_enforces_exact_modifiers_and_standalone_hygiene() {
        let alt_space = parse_shortcut("Alt+Space").unwrap();
        let mut bits = [0u8; 32];
        set_bit(&mut bits, 56); // KEY_LEFTALT
        set_bit(&mut bits, 57); // KEY_SPACE
        assert!(matches_evdev_bits(&alt_space, &bits));

        // Adding Ctrl must not trigger Alt+Space
        set_bit(&mut bits, 29); // KEY_LEFTCTRL
        assert!(!matches_evdev_bits(&alt_space, &bits));

        let right_alt = parse_shortcut("AltRight").unwrap();
        let mut ra_bits = [0u8; 32];
        set_bit(&mut ra_bits, 100); // KEY_RIGHTALT
        assert!(matches_evdev_bits(&right_alt, &ra_bits));
        // Pressing Ctrl+AltRight must not trigger standalone AltRight
        set_bit(&mut ra_bits, 29);
        assert!(!matches_evdev_bits(&right_alt, &ra_bits));
    }

    #[test]
    fn win32_keystate_matcher_supports_combos_and_altgr_quirk() {
        let ctrl_shift_space = parse_shortcut("Ctrl+Shift+Space").unwrap();
        assert!(matches_win_keystate(&ctrl_shift_space, |vk| {
            matches!(vk, 0xA2 | 0xA0 | 0x20)
        }));
        assert!(!matches_win_keystate(&ctrl_shift_space, |vk| {
            matches!(vk, 0xA2 | 0x20)
        }));

        // Right Alt on international Windows layouts synthesizes VK_LCONTROL (0xA2) + VK_RMENU (0xA5)
        let right_alt = parse_shortcut("AltRight").unwrap();
        assert!(matches_win_keystate(&right_alt, |vk| matches!(
            vk,
            0xA2 | 0xA5
        )));
        assert!(!win_has_other_key_down(&right_alt, |vk| matches!(
            vk,
            0xA2 | 0xA5
        )));
        // Pressing 'C' alongside Right Alt must count as another key down
        assert!(win_has_other_key_down(&right_alt, |vk| matches!(
            vk,
            0xA5 | 0x43
        )));
        // Genuine Right Ctrl + Right Alt must still be excluded
        assert!(!matches_win_keystate(&right_alt, |vk| matches!(
            vk,
            0xA3 | 0xA5
        )));

        // Linux evdev other-key detection for standalone modifiers
        let mut ra_bits = [0u8; 32];
        set_bit(&mut ra_bits, 100); // KEY_RIGHTALT
        assert!(!evdev_has_other_key_down(&right_alt, &ra_bits));
        set_bit(&mut ra_bits, 46); // KEY_C
        assert!(evdev_has_other_key_down(&right_alt, &ra_bits));
    }

    #[test]
    fn trigger_machine_handles_toggle_and_ptt_deterministically() {
        let mut m = TriggerMachine::default();
        let t = Instant::now();

        // Toggle fires once on rising edge, ignores held repeats, respects cooldown
        assert_eq!(
            m.update(DictationMode::Toggle, true, false, t, false, || true),
            TriggerAction::Toggle
        );
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                true,
                false,
                t + Duration::from_millis(20),
                false,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                false,
                false,
                t + Duration::from_millis(40),
                false,
                || true
            ),
            TriggerAction::None
        );
        // Within 180 ms cooldown -> ignored
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                true,
                false,
                t + Duration::from_millis(80),
                false,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                false,
                false,
                t + Duration::from_millis(100),
                false,
                || true
            ),
            TriggerAction::None
        );
        // After cooldown -> triggers cleanly
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                true,
                false,
                t + Duration::from_millis(250),
                false,
                || true
            ),
            TriggerAction::Toggle
        );

        // Reset while key is still held must wait for clean release before triggering again
        m.reset();
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                true,
                false,
                t + Duration::from_millis(600),
                false,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                false,
                false,
                t + Duration::from_millis(620),
                false,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            m.update(
                DictationMode::Toggle,
                true,
                false,
                t + Duration::from_millis(640),
                false,
                || true
            ),
            TriggerAction::Toggle
        );

        // Standalone modifier in Toggle mode: clean tap triggers on release, chord does NOT
        let mut sm = TriggerMachine::default();
        assert_eq!(
            sm.update(DictationMode::Toggle, true, false, t, true, || true),
            TriggerAction::None
        );
        assert_eq!(
            sm.update(
                DictationMode::Toggle,
                true,
                true,
                t + Duration::from_millis(30),
                true,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            sm.update(
                DictationMode::Toggle,
                false,
                false,
                t + Duration::from_millis(80),
                true,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            sm.update(
                DictationMode::Toggle,
                true,
                false,
                t + Duration::from_millis(300),
                true,
                || true
            ),
            TriggerAction::None
        );
        assert_eq!(
            sm.update(
                DictationMode::Toggle,
                false,
                false,
                t + Duration::from_millis(380),
                true,
                || true
            ),
            TriggerAction::Toggle
        );

        // Push-to-Talk: brief tap < 55 ms for standalone modifier does not fire
        let mut pm = TriggerMachine::default();
        assert_eq!(
            pm.update(DictationMode::PushToTalk, true, false, t, true, || panic!()),
            TriggerAction::None
        );
        assert_eq!(
            pm.update(
                DictationMode::PushToTalk,
                false,
                false,
                t + Duration::from_millis(20),
                true,
                || panic!()
            ),
            TriggerAction::None
        );

        // Hold >= 55 ms starts PTT, release stops PTT with hold_ms
        assert_eq!(
            pm.update(DictationMode::PushToTalk, true, false, t, true, || panic!()),
            TriggerAction::None
        );
        assert_eq!(
            pm.update(
                DictationMode::PushToTalk,
                true,
                false,
                t + Duration::from_millis(60),
                true,
                || true
            ),
            TriggerAction::StartPtt
        );
        assert_eq!(
            pm.update(
                DictationMode::PushToTalk,
                false,
                false,
                t + Duration::from_millis(260),
                true,
                || panic!()
            ),
            TriggerAction::StopPtt { hold_ms: 200 }
        );
    }

    #[test]
    fn platform_capabilities_probe_populates_valid_defaults() {
        let caps = probe_platform_capabilities();
        assert!(!caps.os.is_empty());
        assert_eq!(caps.cli_trigger_command, "btype --toggle");
        assert!(
            caps.default_clipboard_restore_delay_ms == 120
                || caps.default_clipboard_restore_delay_ms == 180
        );
        assert!(!caps.available_injector_tiers.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unix_cli_socket_protocol_responds_under_50ms() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::{UnixListener, UnixStream};

        let sock_path =
            std::env::temp_dir().join(format!("vtot-test-{}.sock", uuid::Uuid::now_v7()));
        let listener = UnixListener::bind(&sock_path).expect("bind test unix socket");

        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                reader.read_line(&mut line).expect("read command");
                assert_eq!(line.trim(), "toggle");
                stream.write_all(b"ok\n").expect("write reply");
                stream.flush().expect("flush reply");
            }
        });

        let t0 = Instant::now();
        let mut client = UnixStream::connect(&sock_path).expect("connect client");
        client.write_all(b"toggle\n").expect("send toggle");
        client.flush().expect("flush");
        let mut reply = String::new();
        BufReader::new(client)
            .read_line(&mut reply)
            .expect("read ok");
        let elapsed = t0.elapsed();

        assert_eq!(reply.trim(), "ok");
        assert!(
            elapsed < Duration::from_millis(50),
            "CLI socket IPC too slow: {elapsed:?}"
        );

        let _ = server.join();
        let _ = std::fs::remove_file(&sock_path);
    }
}
