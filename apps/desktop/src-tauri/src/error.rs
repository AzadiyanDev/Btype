use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use thiserror::Error;
use voice_core::{SttError, VoiceError};

/// Unified error type returned by all VtoT Tauri commands.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    MissingVadModel(String),
    #[error("{0}")]
    InvalidModelFormat(String),
    #[error("audio device unavailable: {0}")]
    AudioDeviceUnavailable(String),
    #[error("audio stream error: {0}")]
    AudioStream(String),
    #[error("STT engine error: {0}")]
    Stt(String),
    #[error("pipeline error: {0}")]
    Pipeline(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("global shortcut error: {0}")]
    Shortcut(String),
    #[error("text injection error: {0}")]
    Injection(String),
    #[error("window error: {0}")]
    Window(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingVadModel(_) => "missing_vad_model",
            Self::InvalidModelFormat(_) => "invalid_model_format",
            Self::AudioDeviceUnavailable(_) => "audio_device_unavailable",
            Self::AudioStream(_) => "audio_stream_error",
            Self::Stt(_) => "stt_error",
            Self::Pipeline(_) => "pipeline_error",
            Self::Config(_) => "config_error",
            Self::Database(_) => "database_error",
            Self::Shortcut(_) => "shortcut_error",
            Self::Injection(_) => "injection_error",
            Self::Window(_) => "window_error",
            Self::NotFound(_) => "not_found",
            Self::InvalidArgument(_) => "invalid_argument",
            Self::Io(_) => "io_error",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("code", self.code())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

impl From<SttError> for AppError {
    fn from(err: SttError) -> Self {
        match err {
            SttError::MissingVadModel(path) => Self::MissingVadModel(format!(
                "Required companion VAD model (silero_vad.onnx) is missing at: {path}"
            )),
            SttError::InvalidModelFormat(msg) => Self::InvalidModelFormat(msg),
            SttError::Io(e) => Self::Io(e),
            SttError::InitFailed(msg) | SttError::InferenceFailed(msg) => Self::Stt(msg),
        }
    }
}

impl From<VoiceError> for AppError {
    fn from(err: VoiceError) -> Self {
        match err {
            VoiceError::AudioDeviceUnavailable(msg) => Self::AudioDeviceUnavailable(msg),
            VoiceError::AudioStream(msg) => Self::AudioStream(msg),
            VoiceError::Stt(e) => Self::from(e),
            VoiceError::DspInit(msg) | VoiceError::InvalidState(msg) => Self::Pipeline(msg),
            VoiceError::InvalidConfig(msg) => Self::Config(msg),
        }
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<tauri::Error> for AppError {
    fn from(err: tauri::Error) -> Self {
        Self::Window(err.to_string())
    }
}
