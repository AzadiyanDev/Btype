use serde::{Deserialize, Serialize};

/// Canonical pipeline runtime state shared across core, FFI, and Tauri IPC.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PipelineState {
    Idle,
    Listening,
    Speaking,
    Processing,
    Error,
}

/// How dictation is triggered and terminated.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DictationMode {
    #[default]
    Toggle,
    PushToTalk,
}

/// Controls how streaming speech hypotheses stabilize into committed deltas.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CommitGranularity {
    #[default]
    Auto,
    LivePrefixLock,
    UtteranceCommit,
}

/// Digit canonicalization policy for Persian/English post-processing.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DigitPolicy {
    #[default]
    PreserveModel,
    PersianDigits,
    AsciiDigits,
}

/// Editorial writing style preset controlling typography and punctuation policies.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum WritingStyle {
    #[default]
    Standard,
    Formal,
    Casual,
    Code,
}

/// User-selectable ASR decoding speed vs. accuracy profile.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecodeProfile {
    #[default]
    Fastest,
    Balanced,
    HighestAccuracy,
}

impl DecodeProfile {
    pub fn beam_width(self) -> usize {
        match self {
            Self::Fastest => 1,
            Self::Balanced => 2,
            Self::HighestAccuracy => 4,
        }
    }
}

/// Real-time 60 Hz audio telemetry snapshot driving the WebGL2 overlay and VU meters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTelemetry {
    pub timestamp_ms: u64,
    /// `[0.0, 1.0]` EMA-smoothed normalized amplitude level.
    pub rms: f32,
    /// `[0.0, 1.0]` 60–300 Hz band energy.
    pub low: f32,
    /// `[0.0, 1.0]` 300–2000 Hz band energy.
    pub mid: f32,
    /// `[0.0, 1.0]` 2000–7500 Hz band energy.
    pub high: f32,
    pub vad_active: bool,
    pub clipped: bool,
    pub rnnoise_active: bool,
    pub state: PipelineState,
    pub latency_ms: u32,
}

impl AudioTelemetry {
    pub fn silent(state: PipelineState, timestamp_ms: u64, rnnoise_active: bool) -> Self {
        Self {
            timestamp_ms,
            rms: 0.0,
            low: 0.0,
            mid: 0.0,
            high: 0.0,
            vad_active: false,
            clipped: false,
            rnnoise_active,
            state,
            latency_ms: 0,
        }
    }
}

/// Structured transcript update emitted to the desktop bridge, overlay, and Studio.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptDelta {
    pub session_id: String,
    pub utterance_id: u64,
    /// Newly stabilized, append-only delta ready for OS cursor injection.
    pub committed_delta: Option<String>,
    /// Full committed transcript accumulated in the current session.
    pub full_committed: String,
    /// Re-decoded higher-stability draft words not yet locked.
    pub draft_open: String,
    /// Newest, lowest-latency tentative streaming hypothesis.
    pub draft_tail: String,
    pub detected_language: Option<String>,
    /// True when a full-context `Replace` occurred at session finish (Studio/History only).
    pub is_replace: bool,
    /// True if a rare earlier revision diverged from already-injected OS prefix.
    pub divergence_detected: bool,
    pub latency_ms: u32,
}

/// Audio capture & DSP tuning parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioConfig {
    pub device_id: Option<String>,
    pub rnnoise_enabled: bool,
    /// `[0.0, 1.0]`, maps linearly via `-58.0 + (1.0 - s) * 26.0` (0.5 -> -45.0 dBFS).
    pub vad_sensitivity: f32,
    pub vad_hangover_ms: u32,
    /// Optional silence auto-stop in ms (`0` = disabled).
    pub auto_stop_silence_ms: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device_id: None,
            rnnoise_enabled: true,
            vad_sensitivity: 0.5,
            vad_hangover_ms: 400,
            auto_stop_silence_ms: 0,
        }
    }
}

impl AudioConfig {
    /// Maps `vad_sensitivity` in `[0.0, 1.0]` to dBFS trigger floor (`0.5 -> -45.0 dBFS`).
    pub fn configured_vad_dbfs(&self) -> f32 {
        let s = self.vad_sensitivity.clamp(0.0, 1.0);
        -58.0 + (1.0 - s) * 26.0
    }
}

/// Custom spoken-phrase replacement rule applied during post-processing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomReplacement {
    pub from: String,
    pub to: String,
}

/// Persian & English post-processor configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PostProcConfig {
    pub writing_style: WritingStyle,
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

impl Default for PostProcConfig {
    fn default() -> Self {
        Self {
            writing_style: WritingStyle::Standard,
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

/// Per-session STT configuration passed into `SttEngine::create_session`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfig {
    pub session_id: String,
    pub languages: Vec<String>,
    pub commit_granularity: CommitGranularity,
    pub postproc: PostProcConfig,
    /// Beam width for full-context re-decode (`0` uses engine default).
    pub beam_width: usize,
    pub low_cpu: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            session_id: "session-0".to_string(),
            languages: vec!["fa".to_string()],
            commit_granularity: CommitGranularity::LivePrefixLock,
            postproc: PostProcConfig::default(),
            beam_width: 0,
            low_cpu: false,
        }
    }
}

/// Static capability metadata reported by an `SttEngine`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineCapabilities {
    pub native_streaming: bool,
    pub built_in_vad: bool,
    pub emits_eou: bool,
    pub emits_replace: bool,
    pub required_sample_rate_hz: u32,
    pub supported_languages: Vec<String>,
}

/// Recognized word with millisecond timing metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SttWord {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub confidence: Option<f32>,
    /// True when the token attaches directly without a preceding space.
    pub join: bool,
}

impl SttWord {
    pub fn simple(text: impl Into<String>, start_ms: u32, end_ms: u32) -> Self {
        Self {
            text: text.into(),
            start_ms,
            end_ms,
            confidence: None,
            join: false,
        }
    }
}

/// Raw recognition events emitted by `SttSession::push_audio` / `finish`.
#[derive(Debug, Clone)]
pub enum RawSttEvent {
    Partial {
        open: Vec<SttWord>,
        tail: Vec<SttWord>,
    },
    Commit(Vec<SttWord>),
    Replace(Vec<SttWord>),
    LanguageDetected(String),
    EndOfUtterance {
        at_ms: u32,
        probability: f32,
    },
}

/// Available audio capture device descriptor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub default_sample_rate_hz: u32,
    pub channels: u16,
}

/// Descriptor for a local STT model pack.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub backend: String,
    pub path: Option<String>,
    pub languages: Vec<String>,
    pub disk_size_bytes: u64,
    pub estimated_ram_mb: u32,
    pub loaded: bool,
}

/// Runtime ring-buffer & pipeline health counters.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineStats {
    pub producer_dropped_samples: u64,
    pub consumer_stale_dropped_samples: u64,
    pub dsp_frames_processed: u64,
}
