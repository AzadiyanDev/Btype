use thiserror::Error;

/// Errors originating from the speech-to-text engine layer.
#[derive(Debug, Error)]
pub enum SttError {
    #[error("required companion VAD model (silero_vad.onnx) is missing at: {0}")]
    MissingVadModel(String),
    #[error("invalid or unsupported model format: {0}")]
    InvalidModelFormat(String),
    #[error("model I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("engine initialization failed: {0}")]
    InitFailed(String),
    #[error("inference error: {0}")]
    InferenceFailed(String),
}

/// Top-level errors returned by `voice-core` pipeline operations.
#[derive(Debug, Error)]
pub enum VoiceError {
    #[error("audio device unavailable: {0}")]
    AudioDeviceUnavailable(String),
    #[error("audio stream error: {0}")]
    AudioStream(String),
    #[error("DSP initialization error: {0}")]
    DspInit(String),
    #[error("STT error: {0}")]
    Stt(#[from] SttError),
    #[error("invalid pipeline state: {0}")]
    InvalidState(String),
    #[error("configuration error: {0}")]
    InvalidConfig(String),
}
