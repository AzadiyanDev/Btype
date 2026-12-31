use crate::error::AppError;
use crate::injector::InjectionMode;
use serde::{Deserialize, Deserializer, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use voice_core::{
    AudioConfig, CommitGranularity, CustomReplacement, DecodeProfile, DictationMode, DigitPolicy,
    PostProcConfig, WritingStyle,
};

pub const CONFIG_SCHEMA_VERSION: u32 = 2;

/// Visual theme presets for the WebGL2 Liquid Ring overlay.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayTheme {
    #[default]
    CrimsonLiquid,
    ObsidianMercury,
    NeonCyan,
}

/// Overlay ring size presets (`compact` 102 px, `standard` 220 px, `large` 280 px).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlaySizePreset {
    #[default]
    Compact,
    Standard,
    Large,
}

/// Screen anchor preset for the floating overlay window.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayAnchor {
    #[default]
    BottomCenter,
    TopCenter,
    BottomRight,
    BottomLeft,
    Custom,
}

/// Studio UI interface language (`en` LTR or `fa` Persian RTL).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    #[default]
    En,
    Fa,
}

/// Studio UI appearance theme (`dark`, `light`, or `system`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiTheme {
    #[default]
    Dark,
    Light,
    System,
}

/// Monitor-relative coordinates persisted after dragging the unlocked overlay.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomAnchor {
    pub monitor_id: String,
    pub x_pct: f64,
    pub y_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettings {
    pub device_id: Option<String>,
    pub rnnoise_enabled: bool,
    pub vad_sensitivity: f32,
    pub vad_hangover_ms: u32,
    pub auto_stop_silence_ms: u32,
    pub sound_cues_enabled: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            device_id: None,
            rnnoise_enabled: true,
            vad_sensitivity: 0.5,
            vad_hangover_ms: 400,
            auto_stop_silence_ms: 0,
            sound_cues_enabled: true,
        }
    }
}

impl AudioSettings {
    pub fn to_voice_core(&self) -> AudioConfig {
        AudioConfig {
            device_id: self.device_id.clone(),
            rnnoise_enabled: self.rnnoise_enabled,
            vad_sensitivity: self.vad_sensitivity.clamp(0.0, 1.0),
            vad_hangover_ms: self.vad_hangover_ms,
            auto_stop_silence_ms: self.auto_stop_silence_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SttSettings {
    pub active_model_id: String,
    pub language_mode: String,
    pub threads: u32,
    pub writing_style: WritingStyle,
    pub decode_profile: DecodeProfile,
    pub zwnj_enabled: bool,
    pub zwnj_ast_after_he: bool,
    pub persian_compounds_enabled: bool,
    pub persian_punctuation_enabled: bool,
    pub digit_policy: DigitPolicy,
    pub auto_capitalize_enabled: bool,
    pub english_contractions_enabled: bool,
    pub tech_vocabulary_enabled: bool,
    pub auto_end_punctuation: bool,
    pub remove_filler_words: bool,
    pub voice_commands_enabled: bool,
    pub custom_replacements: Vec<CustomReplacement>,
}

impl Default for SttSettings {
    fn default() -> Self {
        Self {
            active_model_id: "tinyasr-fa-tzf7".to_string(),
            language_mode: "fa".to_string(),
            threads: 0,
            writing_style: WritingStyle::Standard,
            decode_profile: DecodeProfile::Fastest,
            zwnj_enabled: true,
            zwnj_ast_after_he: true,
            persian_compounds_enabled: true,
            persian_punctuation_enabled: true,
            digit_policy: DigitPolicy::PreserveModel,
            auto_capitalize_enabled: true,
            english_contractions_enabled: true,
            tech_vocabulary_enabled: true,
            auto_end_punctuation: false,
            remove_filler_words: false,
            voice_commands_enabled: true,
            custom_replacements: Vec::new(),
        }
    }
}

impl SttSettings {
    pub fn to_postproc_config(&self) -> PostProcConfig {
        PostProcConfig {
            writing_style: self.writing_style,
            zwnj_enabled: self.zwnj_enabled,
            zwnj_ast_after_he: self.zwnj_ast_after_he,
            persian_compounds_enabled: self.persian_compounds_enabled,
            persian_punctuation_enabled: self.persian_punctuation_enabled,
            digit_policy: self.digit_policy,
            auto_capitalize_enabled: self.auto_capitalize_enabled,
            english_contractions_enabled: self.english_contractions_enabled,
            tech_vocabulary_enabled: self.tech_vocabulary_enabled,
            auto_end_punctuation: self.auto_end_punctuation,
            remove_filler_words: self.remove_filler_words,
            voice_commands_enabled: self.voice_commands_enabled,
            custom_replacements: self.custom_replacements.clone(),
        }
    }

    pub fn session_languages(&self) -> Vec<String> {
        let mode = self.language_mode.trim();
        if mode.is_empty() || mode.eq_ignore_ascii_case("auto") {
            vec!["auto".to_string()]
        } else {
            vec![mode.to_string()]
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettings {
    pub theme: OverlayTheme,
    pub size_preset: OverlaySizePreset,
    pub anchor: OverlayAnchor,
    pub custom_anchor: Option<CustomAnchor>,
    pub opacity: f32,
    pub reactivity: f32,
    pub show_caption: bool,
    pub caption_fade_delay_ms: u32,
    pub renderer_compatibility_mode: bool,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            theme: OverlayTheme::CrimsonLiquid,
            size_preset: OverlaySizePreset::Compact,
            anchor: OverlayAnchor::BottomCenter,
            custom_anchor: None,
            opacity: 0.96,
            reactivity: 1.0,
            show_caption: false,
            caption_fade_delay_ms: 3500,
            renderer_compatibility_mode: false,
        }
    }
}

impl OverlaySettings {
    /// Returns logical `(width, height)` in pixels matching the spec ring & caption dimensions.
    pub fn logical_window_size(&self) -> (f64, f64) {
        match (self.size_preset, self.show_caption) {
            (OverlaySizePreset::Compact, true) => (420.0, 240.0),
            (OverlaySizePreset::Compact, false) => (140.0, 140.0),
            (OverlaySizePreset::Standard, true) => (520.0, 330.0),
            (OverlaySizePreset::Standard, false) => (240.0, 240.0),
            (OverlaySizePreset::Large, true) => (580.0, 390.0),
            (OverlaySizePreset::Large, false) => (300.0, 300.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutsSettings {
    pub toggle_dictation: String,
    pub push_to_talk: Option<String>,
    pub mode: DictationMode,
    pub setup_completed: bool,
    pub verified_at_ms: Option<i64>,
}

impl ShortcutsSettings {
    pub fn active_binding(&self) -> &str {
        if self.mode == DictationMode::PushToTalk {
            if let Some(key) = self.push_to_talk.as_deref().map(str::trim) {
                if !key.is_empty() {
                    return key;
                }
            }
        }
        self.toggle_dictation.trim()
    }

    pub fn active_label(&self) -> &str {
        let binding = self.active_binding();
        if self.mode == DictationMode::PushToTalk {
            match binding {
                "AltRight" => return "Hold Right Alt",
                "ControlRight" => return "Hold Right Ctrl",
                "ShiftRight" => return "Hold Right Shift",
                other if !other.is_empty() => return other,
                _ => {}
            }
        } else {
            match binding {
                "AltRight" => return "Right Alt",
                "ControlRight" => return "Right Ctrl",
                "ShiftRight" => return "Right Shift",
                _ => {}
            }
        }
        binding
    }
}

impl Default for ShortcutsSettings {
    fn default() -> Self {
        Self {
            toggle_dictation: "Alt+Space".to_string(),
            push_to_talk: cfg!(target_os = "linux").then(|| "AltRight".to_owned()),
            mode: if cfg!(target_os = "linux") {
                DictationMode::PushToTalk
            } else {
                DictationMode::Toggle
            },
            setup_completed: false,
            verified_at_ms: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct InjectionSettings {
    pub mode: InjectionMode,
    pub commit_granularity: CommitGranularity,
    pub force_terminal_paste: bool,
    pub clipboard_restore_delay_ms: Option<u32>,
    pub append_trailing_space: bool,
    pub auto_copy_on_finish: bool,
}

impl Default for InjectionSettings {
    fn default() -> Self {
        Self {
            mode: InjectionMode::AutoType,
            commit_granularity: CommitGranularity::Auto,
            force_terminal_paste: false,
            clipboard_restore_delay_ms: None,
            append_trailing_space: false,
            auto_copy_on_finish: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HistorySettings {
    pub save_history: bool,
    /// `0` means keep forever; otherwise auto-prune records older than N days.
    pub retention_days: u32,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            save_history: true,
            retention_days: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UiSettings {
    pub language: UiLanguage,
    pub theme: UiTheme,
    pub start_minimized_to_tray: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            language: UiLanguage::En,
            theme: UiTheme::Dark,
            start_minimized_to_tray: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatesSettings {
    pub auto_check: bool,
}

impl Default for UpdatesSettings {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

impl InjectionSettings {
    /// Resolves `"auto"` commit granularity according to the active injection mode.
    pub fn resolved_commit_granularity(&self) -> CommitGranularity {
        match self.commit_granularity {
            CommitGranularity::Auto => match self.mode {
                InjectionMode::AutoType | InjectionMode::OverlayOnly => {
                    CommitGranularity::LivePrefixLock
                }
                InjectionMode::ClipboardSafe => CommitGranularity::UtteranceCommit,
            },
            explicit => explicit,
        }
    }
}

/// Canonical persistent user configuration matching `design.md §3.2`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub version: u32,
    pub audio: AudioSettings,
    pub stt: SttSettings,
    pub overlay: OverlaySettings,
    pub shortcuts: ShortcutsSettings,
    pub injection: InjectionSettings,
    pub history: HistorySettings,
    pub ui: UiSettings,
    pub updates: UpdatesSettings,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_SCHEMA_VERSION,
            audio: AudioSettings::default(),
            stt: SttSettings::default(),
            overlay: OverlaySettings::default(),
            shortcuts: ShortcutsSettings::default(),
            injection: InjectionSettings::default(),
            history: HistorySettings::default(),
            ui: UiSettings::default(),
            updates: UpdatesSettings::default(),
        }
    }
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        self.version = CONFIG_SCHEMA_VERSION;
        self.audio.vad_sensitivity = self.audio.vad_sensitivity.clamp(0.0, 1.0);
        self.audio.vad_hangover_ms = self.audio.vad_hangover_ms.clamp(50, 3000);
        if self.audio.auto_stop_silence_ms > 0 {
            self.audio.auto_stop_silence_ms = self.audio.auto_stop_silence_ms.clamp(1000, 30_000);
        }
        self.stt.threads = self.stt.threads.min(8);
        self.stt
            .custom_replacements
            .retain(|r| !r.from.trim().is_empty());
        self.stt.custom_replacements.truncate(200);
        self.overlay.opacity = self.overlay.opacity.clamp(0.35, 1.0);
        self.overlay.reactivity = self.overlay.reactivity.clamp(0.25, 2.0);
        self.overlay.caption_fade_delay_ms = self.overlay.caption_fade_delay_ms.clamp(500, 30_000);
        if let Some(delay) = self.injection.clipboard_restore_delay_ms {
            self.injection.clipboard_restore_delay_ms = Some(delay.clamp(60, 400));
        }
        if let Some(anchor) = &mut self.overlay.custom_anchor {
            anchor.x_pct = anchor.x_pct.clamp(0.0, 1.0);
            anchor.y_pct = anchor.y_pct.clamp(0.0, 1.0);
        }
        self.history.retention_days = self.history.retention_days.min(3650);
    }

    pub fn apply_patch(&mut self, patch: AppConfigPatch) {
        if let Some(a) = patch.audio {
            if let Some(device_id) = a.device_id {
                self.audio.device_id = device_id;
            }
            if let Some(v) = a.rnnoise_enabled {
                self.audio.rnnoise_enabled = v;
            }
            if let Some(v) = a.vad_sensitivity {
                self.audio.vad_sensitivity = v;
            }
            if let Some(v) = a.vad_hangover_ms {
                self.audio.vad_hangover_ms = v;
            }
            if let Some(v) = a.auto_stop_silence_ms {
                self.audio.auto_stop_silence_ms = v;
            }
            if let Some(v) = a.sound_cues_enabled {
                self.audio.sound_cues_enabled = v;
            }
        }

        if let Some(s) = patch.stt {
            if let Some(v) = s.active_model_id {
                self.stt.active_model_id = v;
            }
            if let Some(v) = s.language_mode {
                self.stt.language_mode = v;
            }
            if let Some(v) = s.threads {
                self.stt.threads = v;
            }
            if let Some(v) = s.writing_style {
                self.stt.writing_style = v;
            }
            if let Some(v) = s.decode_profile {
                self.stt.decode_profile = v;
            }
            if let Some(v) = s.zwnj_enabled {
                self.stt.zwnj_enabled = v;
            }
            if let Some(v) = s.zwnj_ast_after_he {
                self.stt.zwnj_ast_after_he = v;
            }
            if let Some(v) = s.persian_compounds_enabled {
                self.stt.persian_compounds_enabled = v;
            }
            if let Some(v) = s.persian_punctuation_enabled {
                self.stt.persian_punctuation_enabled = v;
            }
            if let Some(v) = s.digit_policy {
                self.stt.digit_policy = v;
            }
            if let Some(v) = s.auto_capitalize_enabled {
                self.stt.auto_capitalize_enabled = v;
            }
            if let Some(v) = s.english_contractions_enabled {
                self.stt.english_contractions_enabled = v;
            }
            if let Some(v) = s.tech_vocabulary_enabled {
                self.stt.tech_vocabulary_enabled = v;
            }
            if let Some(v) = s.auto_end_punctuation {
                self.stt.auto_end_punctuation = v;
            }
            if let Some(v) = s.remove_filler_words {
                self.stt.remove_filler_words = v;
            }
            if let Some(v) = s.voice_commands_enabled {
                self.stt.voice_commands_enabled = v;
            }
            if let Some(v) = s.custom_replacements {
                self.stt.custom_replacements = v;
            }
        }

        if let Some(o) = patch.overlay {
            if let Some(v) = o.theme {
                self.overlay.theme = v;
            }
            if let Some(v) = o.size_preset {
                self.overlay.size_preset = v;
            }
            if let Some(v) = o.anchor {
                self.overlay.anchor = v;
            }
            if let Some(v) = o.custom_anchor {
                self.overlay.custom_anchor = v;
            }
            if let Some(v) = o.opacity {
                self.overlay.opacity = v;
            }
            if let Some(v) = o.reactivity {
                self.overlay.reactivity = v;
            }
            if let Some(v) = o.show_caption {
                self.overlay.show_caption = v;
            }
            if let Some(v) = o.caption_fade_delay_ms {
                self.overlay.caption_fade_delay_ms = v;
            }
            if let Some(v) = o.renderer_compatibility_mode {
                self.overlay.renderer_compatibility_mode = v;
            }
        }

        if let Some(sc) = patch.shortcuts {
            let mut binding_changed = false;
            if let Some(v) = sc.toggle_dictation {
                if self.shortcuts.toggle_dictation != v {
                    binding_changed = true;
                }
                self.shortcuts.toggle_dictation = v;
            }
            if let Some(v) = sc.push_to_talk {
                if self.shortcuts.push_to_talk != v {
                    binding_changed = true;
                }
                self.shortcuts.push_to_talk = v;
            }
            if let Some(v) = sc.mode {
                if self.shortcuts.mode != v {
                    binding_changed = true;
                }
                self.shortcuts.mode = v;
            }
            if let Some(v) = sc.setup_completed {
                self.shortcuts.setup_completed = v;
            }
            if let Some(v) = sc.verified_at_ms {
                self.shortcuts.verified_at_ms = v;
            } else if binding_changed {
                self.shortcuts.verified_at_ms = None;
            }
        }

        if let Some(inj) = patch.injection {
            if let Some(v) = inj.mode {
                self.injection.mode = v;
            }
            if let Some(v) = inj.commit_granularity {
                self.injection.commit_granularity = v;
            }
            if let Some(v) = inj.force_terminal_paste {
                self.injection.force_terminal_paste = v;
            }
            if let Some(v) = inj.clipboard_restore_delay_ms {
                self.injection.clipboard_restore_delay_ms = v;
            }
            if let Some(v) = inj.append_trailing_space {
                self.injection.append_trailing_space = v;
            }
            if let Some(v) = inj.auto_copy_on_finish {
                self.injection.auto_copy_on_finish = v;
            }
        }

        if let Some(h) = patch.history {
            if let Some(v) = h.save_history {
                self.history.save_history = v;
            }
            if let Some(v) = h.retention_days {
                self.history.retention_days = v;
            }
        }

        if let Some(u) = patch.ui {
            if let Some(v) = u.language {
                self.ui.language = v;
            }
            if let Some(v) = u.theme {
                self.ui.theme = v;
            }
            if let Some(v) = u.start_minimized_to_tray {
                self.ui.start_minimized_to_tray = v;
            }
        }

        if let Some(up) = patch.updates {
            if let Some(v) = up.auto_check {
                self.updates.auto_check = v;
            }
        }

        self.sanitize();
    }
}

/// Custom deserializer distinguishing an omitted key (`None`) from an explicit JSON `null` (`Some(None)`).
fn deserialize_nullable<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettingsPatch {
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub device_id: Option<Option<String>>,
    pub rnnoise_enabled: Option<bool>,
    pub vad_sensitivity: Option<f32>,
    pub vad_hangover_ms: Option<u32>,
    pub auto_stop_silence_ms: Option<u32>,
    pub sound_cues_enabled: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SttSettingsPatch {
    pub active_model_id: Option<String>,
    pub language_mode: Option<String>,
    pub threads: Option<u32>,
    pub writing_style: Option<WritingStyle>,
    pub decode_profile: Option<DecodeProfile>,
    pub zwnj_enabled: Option<bool>,
    pub zwnj_ast_after_he: Option<bool>,
    pub persian_compounds_enabled: Option<bool>,
    pub persian_punctuation_enabled: Option<bool>,
    pub digit_policy: Option<DigitPolicy>,
    pub auto_capitalize_enabled: Option<bool>,
    pub english_contractions_enabled: Option<bool>,
    pub tech_vocabulary_enabled: Option<bool>,
    pub auto_end_punctuation: Option<bool>,
    pub remove_filler_words: Option<bool>,
    pub voice_commands_enabled: Option<bool>,
    pub custom_replacements: Option<Vec<CustomReplacement>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettingsPatch {
    pub theme: Option<OverlayTheme>,
    pub size_preset: Option<OverlaySizePreset>,
    pub anchor: Option<OverlayAnchor>,
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub custom_anchor: Option<Option<CustomAnchor>>,
    pub opacity: Option<f32>,
    pub reactivity: Option<f32>,
    pub show_caption: Option<bool>,
    pub caption_fade_delay_ms: Option<u32>,
    pub renderer_compatibility_mode: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutsSettingsPatch {
    pub toggle_dictation: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub push_to_talk: Option<Option<String>>,
    pub mode: Option<DictationMode>,
    pub setup_completed: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub verified_at_ms: Option<Option<i64>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct InjectionSettingsPatch {
    pub mode: Option<InjectionMode>,
    pub commit_granularity: Option<CommitGranularity>,
    pub force_terminal_paste: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub clipboard_restore_delay_ms: Option<Option<u32>>,
    pub append_trailing_space: Option<bool>,
    pub auto_copy_on_finish: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HistorySettingsPatch {
    pub save_history: Option<bool>,
    pub retention_days: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct UiSettingsPatch {
    pub language: Option<UiLanguage>,
    pub theme: Option<UiTheme>,
    pub start_minimized_to_tray: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatesSettingsPatch {
    pub auto_check: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfigPatch {
    pub audio: Option<AudioSettingsPatch>,
    pub stt: Option<SttSettingsPatch>,
    pub overlay: Option<OverlaySettingsPatch>,
    pub shortcuts: Option<ShortcutsSettingsPatch>,
    pub injection: Option<InjectionSettingsPatch>,
    pub history: Option<HistorySettingsPatch>,
    pub ui: Option<UiSettingsPatch>,
    pub updates: Option<UpdatesSettingsPatch>,
}

/// Returns `$XDG_CONFIG_HOME/btype/config.json` (Linux) or `%APPDATA%/btype/config.json` (Windows).
pub fn default_config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("btype")
        .join("config.json")
}

/// Legacy VtoT config path for seamless one-time migration to Btype.
pub fn legacy_vtot_config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("vtot")
        .join("config.json")
}

/// Loads configuration from disk, migrating legacy `~/.config/vtot/config.json` if needed,
/// and automatically upgrading legacy v1 `clipboard_safe` configs to zero-clipboard `auto_type`.
pub fn load_config_from(path: &Path) -> Result<AppConfig, AppError> {
    let source = if path.exists() {
        path.to_path_buf()
    } else if path == default_config_path() && legacy_vtot_config_path().exists() {
        legacy_vtot_config_path()
    } else {
        return Ok(AppConfig::default());
    };
    let raw = fs::read_to_string(&source)?;
    let mut cfg: AppConfig = serde_json::from_str(&raw)
        .map_err(|e| AppError::Config(format!("failed to parse {}: {e}", source.display())))?;
    let mut migrated = source != path;
    if cfg.version < 2 {
        if cfg.injection.mode == InjectionMode::ClipboardSafe {
            cfg.injection.mode = InjectionMode::AutoType;
        }
        migrated = true;
    }
    cfg.sanitize();
    if migrated {
        let _ = save_config_to(path, &cfg);
    }
    Ok(cfg)
}

/// Atomically persists configuration via temp file + fsync + rename.
pub fn save_config_to(path: &Path, config: &AppConfig) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let serialized = serde_json::to_string_pretty(config)
        .map_err(|e| AppError::Config(format!("failed to serialize config: {e}")))?;
    let tmp_path = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(serialized.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Lightweight pre-WebView peek used in `main.rs` before initializing GTK/WebKitGTK.
pub fn read_renderer_compatibility_mode() -> bool {
    let path = default_config_path();
    load_config_from(&path)
        .map(|c| c.overlay.renderer_compatibility_mode)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_matches_design_schema_json() {
        let cfg = AppConfig::default();
        let val = serde_json::to_value(&cfg).expect("serialize default config");
        assert_eq!(val["version"], 2);
        assert_eq!(val["audio"]["rnnoiseEnabled"], true);
        assert_eq!(val["audio"]["vadSensitivity"], 0.5);
        assert_eq!(val["stt"]["activeModelId"], "tinyasr-fa-tzf7");
        assert_eq!(val["stt"]["digitPolicy"], "preserve_model");
        assert_eq!(val["overlay"]["theme"], "crimson_liquid");
        assert_eq!(val["overlay"]["sizePreset"], "compact");
        assert_eq!(val["overlay"]["anchor"], "bottom_center");
        assert_eq!(val["shortcuts"]["toggleDictation"], "Alt+Space");
        assert_eq!(val["injection"]["mode"], "auto_type");
        assert_eq!(val["injection"]["commitGranularity"], "auto");
        assert_eq!(val["injection"]["forceTerminalPaste"], false);
        assert!(val["injection"]["clipboardRestoreDelayMs"].is_null());
    }

    #[test]
    fn v1_config_migrates_clipboard_safe_to_auto_type_while_v2_preserves_choice() {
        let dir = std::env::temp_dir().join(format!("vtot-mig-test-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("config.json");

        // Legacy v1 config using old clipboard_safe default upgrades cleanly to auto_type
        fs::write(
            &path,
            r#"{ "version": 1, "injection": { "mode": "clipboard_safe", "commitGranularity": "live_prefix_lock" } }"#,
        )
        .expect("write v1");
        let migrated = load_config_from(&path).expect("load v1");
        assert_eq!(migrated.version, 2);
        assert_eq!(migrated.injection.mode, InjectionMode::AutoType);

        // Explicit v2 user choice of clipboard_safe is respected and never overwritten
        fs::write(
            &path,
            r#"{ "version": 2, "injection": { "mode": "clipboard_safe", "commitGranularity": "auto" } }"#,
        )
        .expect("write v2");
        let explicit_v2 = load_config_from(&path).expect("load v2");
        assert_eq!(explicit_v2.version, 2);
        assert_eq!(explicit_v2.injection.mode, InjectionMode::ClipboardSafe);
        assert_eq!(
            explicit_v2.injection.resolved_commit_granularity(),
            CommitGranularity::UtteranceCommit
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn patch_distinguishes_omitted_vs_explicit_null_and_clamps() {
        let mut cfg = AppConfig::default();
        cfg.audio.device_id = Some("mic-1".into());
        cfg.injection.clipboard_restore_delay_ms = Some(200);

        // Omitting deviceId preserves it; setting clipboardRestoreDelayMs to null clears it
        let patch: AppConfigPatch = serde_json::from_str(
            r#"{
                "overlay": { "opacity": 0.1, "reactivity": 5.0 },
                "injection": { "forceTerminalPaste": true, "clipboardRestoreDelayMs": null }
            }"#,
        )
        .expect("parse patch");

        cfg.apply_patch(patch);
        assert_eq!(cfg.audio.device_id.as_deref(), Some("mic-1"));
        assert_eq!(cfg.overlay.opacity, 0.35);
        assert_eq!(cfg.overlay.reactivity, 2.0);
        assert!(cfg.injection.force_terminal_paste);
        assert_eq!(cfg.injection.clipboard_restore_delay_ms, None);
    }

    #[test]
    fn atomic_save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("vtot-cfg-test-{}", uuid::Uuid::now_v7()));
        let path = dir.join("config.json");

        let mut cfg = AppConfig::default();
        cfg.overlay.theme = OverlayTheme::NeonCyan;
        cfg.injection.mode = InjectionMode::AutoType;
        cfg.injection.clipboard_restore_delay_ms = Some(150);

        save_config_to(&path, &cfg).expect("save config");
        let loaded = load_config_from(&path).expect("load config");
        assert_eq!(loaded, cfg);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn logical_window_size_matches_presets_and_avoids_clipping() {
        let cases = [
            (OverlaySizePreset::Compact, false, 102.0, (140.0, 140.0)),
            (OverlaySizePreset::Compact, true, 102.0, (420.0, 240.0)),
            (OverlaySizePreset::Standard, false, 220.0, (240.0, 240.0)),
            (OverlaySizePreset::Standard, true, 220.0, (520.0, 330.0)),
            (OverlaySizePreset::Large, false, 280.0, (300.0, 300.0)),
            (OverlaySizePreset::Large, true, 280.0, (580.0, 390.0)),
        ];

        for (preset, show_caption, ring_px, expected) in cases {
            let cfg = OverlaySettings {
                size_preset: preset,
                show_caption,
                ..Default::default()
            };
            let actual = cfg.logical_window_size();
            assert_eq!(actual, expected);
            assert!(actual.0 >= ring_px + 20.0);
            let min_height_pad = if show_caption { 110.0 } else { 20.0 };
            assert!(actual.1 >= ring_px + min_height_pad);
        }
    }

    #[test]
    fn v2_config_without_new_typography_keys_loads_defaults_and_patches() {
        let dir =
            std::env::temp_dir().join(format!("btype-v2-compat-test-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("config.json");

        // Legacy v1.0.0 v2 config.json lacking all new writing style / typography / decode keys
        fs::write(
            &path,
            r#"{
                "version": 2,
                "stt": {
                    "activeModelId": "tinyasr-fa-tzf7",
                    "languageMode": "auto",
                    "threads": 4,
                    "zwnjEnabled": true,
                    "zwnjAstAfterHe": false,
                    "digitPolicy": "persian_digits",
                    "voiceCommandsEnabled": true,
                    "customReplacements": [{ "from": "vtot", "to": "Btype" }]
                }
            }"#,
        )
        .expect("write legacy v2 config");

        let mut cfg = load_config_from(&path).expect("load legacy v2 config");
        // Existing preferences are preserved
        assert_eq!(cfg.stt.language_mode, "auto");
        assert_eq!(cfg.stt.threads, 4);
        assert!(!cfg.stt.zwnj_ast_after_he);
        assert_eq!(cfg.stt.digit_policy, DigitPolicy::PersianDigits);
        assert_eq!(cfg.stt.custom_replacements.len(), 1);

        // New fields receive safe defaults
        assert_eq!(cfg.stt.writing_style, WritingStyle::Standard);
        assert_eq!(cfg.stt.decode_profile, DecodeProfile::Fastest);
        assert!(cfg.stt.persian_compounds_enabled);
        assert!(cfg.stt.persian_punctuation_enabled);
        assert!(cfg.stt.auto_capitalize_enabled);
        assert!(cfg.stt.english_contractions_enabled);
        assert!(cfg.stt.tech_vocabulary_enabled);
        assert!(!cfg.stt.auto_end_punctuation);
        assert!(!cfg.stt.remove_filler_words);

        // Round-trip every new field through JSON `apply_patch` and `to_postproc_config()`
        let patch: AppConfigPatch = serde_json::from_str(
            r#"{
                "stt": {
                    "writingStyle": "formal",
                    "decodeProfile": "highest_accuracy",
                    "persianCompoundsEnabled": false,
                    "persianPunctuationEnabled": false,
                    "autoCapitalizeEnabled": false,
                    "englishContractionsEnabled": false,
                    "techVocabularyEnabled": false,
                    "autoEndPunctuation": true,
                    "removeFillerWords": true
                }
            }"#,
        )
        .expect("parse stt patch");
        cfg.apply_patch(patch);

        assert_eq!(cfg.stt.writing_style, WritingStyle::Formal);
        assert_eq!(cfg.stt.decode_profile, DecodeProfile::HighestAccuracy);
        assert!(!cfg.stt.persian_compounds_enabled);
        assert!(!cfg.stt.persian_punctuation_enabled);
        assert!(!cfg.stt.auto_capitalize_enabled);
        assert!(!cfg.stt.english_contractions_enabled);
        assert!(!cfg.stt.tech_vocabulary_enabled);
        assert!(cfg.stt.auto_end_punctuation);
        assert!(cfg.stt.remove_filler_words);

        let pp = cfg.stt.to_postproc_config();
        assert_eq!(pp.writing_style, WritingStyle::Formal);
        assert!(pp.zwnj_enabled);
        assert!(!pp.zwnj_ast_after_he);
        assert!(!pp.persian_compounds_enabled);
        assert!(!pp.persian_punctuation_enabled);
        assert_eq!(pp.digit_policy, DigitPolicy::PersianDigits);
        assert!(!pp.auto_capitalize_enabled);
        assert!(!pp.english_contractions_enabled);
        assert!(!pp.tech_vocabulary_enabled);
        assert!(pp.auto_end_punctuation);
        assert!(pp.remove_filler_words);
        assert!(pp.voice_commands_enabled);
        assert_eq!(pp.custom_replacements.len(), 1);

        save_config_to(&path, &cfg).expect("save patched config");
        let reloaded = load_config_from(&path).expect("reload patched config");
        assert_eq!(reloaded, cfg);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shortcuts_setup_fields_default_safely_and_clear_verified_on_rebind() {
        let mut cfg = AppConfig::default();
        assert!(!cfg.shortcuts.setup_completed);
        assert!(cfg.shortcuts.verified_at_ms.is_none());

        let verify_patch: AppConfigPatch = serde_json::from_str(
            r#"{ "shortcuts": { "setupCompleted": true, "verifiedAtMs": 1735600000000 } }"#,
        )
        .expect("parse verify patch");
        cfg.apply_patch(verify_patch);
        assert!(cfg.shortcuts.setup_completed);
        assert_eq!(cfg.shortcuts.verified_at_ms, Some(1_735_600_000_000));

        // Rebinding toggleDictation without explicit verifiedAtMs clears stale verification timestamp
        let rebind_patch: AppConfigPatch = serde_json::from_str(
            r#"{ "shortcuts": { "toggleDictation": "Ctrl+Shift+Space" } }"#,
        )
        .expect("parse rebind patch");
        cfg.apply_patch(rebind_patch);
        assert_eq!(cfg.shortcuts.toggle_dictation, "Ctrl+Shift+Space");
        assert!(cfg.shortcuts.verified_at_ms.is_none());
        assert!(cfg.shortcuts.setup_completed);
    }
}
