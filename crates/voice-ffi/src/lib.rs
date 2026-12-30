//! Mobile-ready UniFFI boundary wrapping `voice-core` for future Android (Kotlin) and iOS (Swift) targets.
//!
//! Strictly uses flat serializable records, enums, errors, and callback interfaces — zero
//! generic types, lifetime parameters, or untyped JSON blobs cross the FFI boundary.

use crossbeam_channel::{bounded, select, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use voice_core::{
    AudioConfig, AudioTelemetry, CommitGranularity, CorePipeline, DictationMode, DigitPolicy,
    MockSttEngine, PipelineEvent, PipelineState, PostProcConfig, SessionConfig, TranscriptDelta,
    VoiceError,
};

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PipelineStateDto {
    Idle,
    Listening,
    Speaking,
    Processing,
    Error,
}

impl From<PipelineState> for PipelineStateDto {
    fn from(value: PipelineState) -> Self {
        match value {
            PipelineState::Idle => Self::Idle,
            PipelineState::Listening => Self::Listening,
            PipelineState::Speaking => Self::Speaking,
            PipelineState::Processing => Self::Processing,
            PipelineState::Error => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DictationModeDto {
    Toggle,
    PushToTalk,
}

impl From<DictationModeDto> for DictationMode {
    fn from(value: DictationModeDto) -> Self {
        match value {
            DictationModeDto::Toggle => Self::Toggle,
            DictationModeDto::PushToTalk => Self::PushToTalk,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DigitPolicyDto {
    PreserveModel,
    PersianDigits,
    AsciiDigits,
}

impl From<DigitPolicyDto> for DigitPolicy {
    fn from(value: DigitPolicyDto) -> Self {
        match value {
            DigitPolicyDto::PreserveModel => Self::PreserveModel,
            DigitPolicyDto::PersianDigits => Self::PersianDigits,
            DigitPolicyDto::AsciiDigits => Self::AsciiDigits,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PostProcConfigDto {
    pub zwnj_enabled: bool,
    pub zwnj_ast_after_he: bool,
    pub digit_policy: DigitPolicyDto,
    pub voice_commands_enabled: bool,
}

impl From<PostProcConfigDto> for PostProcConfig {
    fn from(v: PostProcConfigDto) -> Self {
        Self {
            zwnj_enabled: v.zwnj_enabled,
            zwnj_ast_after_he: v.zwnj_ast_after_he,
            digit_policy: v.digit_policy.into(),
            voice_commands_enabled: v.voice_commands_enabled,
            ..PostProcConfig::default()
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct VoiceCoreConfig {
    pub rnnoise_enabled: bool,
    pub vad_sensitivity: f32,
    pub vad_hangover_ms: u32,
    pub sample_rate_hz: u32,
    pub languages: Vec<String>,
    pub postproc: PostProcConfigDto,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct AudioTelemetryDto {
    pub timestamp_ms: u64,
    pub rms: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub vad_active: bool,
    pub clipped: bool,
    pub rnnoise_active: bool,
    pub state: PipelineStateDto,
    pub latency_ms: u32,
}

impl From<AudioTelemetry> for AudioTelemetryDto {
    fn from(t: AudioTelemetry) -> Self {
        Self {
            timestamp_ms: t.timestamp_ms,
            rms: t.rms,
            low: t.low,
            mid: t.mid,
            high: t.high,
            vad_active: t.vad_active,
            clipped: t.clipped,
            rnnoise_active: t.rnnoise_active,
            state: t.state.into(),
            latency_ms: t.latency_ms,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TranscriptDeltaDto {
    pub session_id: String,
    pub utterance_id: u64,
    pub committed_delta: Option<String>,
    pub full_committed: String,
    pub draft_open: String,
    pub draft_tail: String,
    pub detected_language: Option<String>,
    pub is_replace: bool,
    pub latency_ms: u32,
}

impl From<TranscriptDelta> for TranscriptDeltaDto {
    fn from(d: TranscriptDelta) -> Self {
        Self {
            session_id: d.session_id,
            utterance_id: d.utterance_id,
            committed_delta: d.committed_delta,
            full_committed: d.full_committed,
            draft_open: d.draft_open,
            draft_tail: d.draft_tail,
            detected_language: d.detected_language,
            is_replace: d.is_replace,
            latency_ms: d.latency_ms,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ModelInfoDto {
    pub id: String,
    pub name: String,
    pub backend: String,
    pub languages: Vec<String>,
    pub estimated_ram_mb: u32,
    pub loaded: bool,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum VoiceCoreErrorDto {
    #[error("audio error: {message}")]
    Audio { message: String },
    #[error("STT error: {message}")]
    Stt { message: String },
    #[error("invalid state: {message}")]
    InvalidState { message: String },
    #[error("configuration error: {message}")]
    InvalidConfig { message: String },
}

impl From<VoiceError> for VoiceCoreErrorDto {
    fn from(e: VoiceError) -> Self {
        match e {
            VoiceError::AudioDeviceUnavailable(message) | VoiceError::AudioStream(message) => {
                Self::Audio { message }
            }
            VoiceError::DspInit(message) => Self::Audio { message },
            VoiceError::Stt(err) => Self::Stt {
                message: err.to_string(),
            },
            VoiceError::InvalidState(message) => Self::InvalidState { message },
            VoiceError::InvalidConfig(message) => Self::InvalidConfig { message },
        }
    }
}

#[uniffi::export(callback_interface)]
pub trait VoiceEventListener: Send + Sync {
    fn on_telemetry(&self, telemetry: AudioTelemetryDto);
    fn on_transcript(&self, delta: TranscriptDeltaDto);
    fn on_state_changed(&self, state: PipelineStateDto);
    fn on_error(&self, error: VoiceCoreErrorDto);
}

#[derive(uniffi::Object)]
pub struct VoiceEngineHandle {
    pipeline: Arc<CorePipeline>,
    config: Mutex<VoiceCoreConfig>,
    stopped: Arc<AtomicBool>,
    shutdown_tx: Sender<()>,
    pump_thread: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for VoiceEngineHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[uniffi::export]
impl VoiceEngineHandle {
    #[uniffi::constructor]
    pub fn new(
        config: VoiceCoreConfig,
        listener: Box<dyn VoiceEventListener>,
    ) -> Result<Arc<Self>, VoiceCoreErrorDto> {
        let audio_cfg = AudioConfig {
            device_id: None,
            rnnoise_enabled: config.rnnoise_enabled,
            vad_sensitivity: config.vad_sensitivity,
            vad_hangover_ms: config.vad_hangover_ms,
            auto_stop_silence_ms: 0,
        };
        let engine = Arc::new(MockSttEngine::default());
        let pipeline = Arc::new(CorePipeline::new(engine, audio_cfg));

        let stopped = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stopped);
        let (shutdown_tx, shutdown_rx) = bounded::<()>(1);
        let tel_rx = pipeline.telemetry_receiver();
        let ev_rx = pipeline.event_receiver();

        let pump_thread = thread::Builder::new()
            .name("vtot-ffi-pump".into())
            .spawn(move || loop {
                if stop_clone.load(Ordering::Acquire) {
                    break;
                }
                select! {
                    recv(shutdown_rx) -> _ => break,
                    recv(tel_rx) -> res => match res {
                        Ok(t) => listener.on_telemetry(t.into()),
                        Err(_) => break,
                    },
                    recv(ev_rx) -> res => match res {
                        Ok(ev) => match ev {
                            PipelineEvent::StateChanged(s) => listener.on_state_changed(s.into()),
                            PipelineEvent::Transcript(d) => listener.on_transcript(d.into()),
                            PipelineEvent::Error(msg) => {
                                listener.on_error(VoiceCoreErrorDto::Stt { message: msg })
                            }
                        },
                        Err(_) => break,
                    },
                }
            })
            .map_err(|e| VoiceCoreErrorDto::InvalidState {
                message: format!("failed to spawn FFI event pump: {e}"),
            })?;

        Ok(Arc::new(Self {
            pipeline,
            config: Mutex::new(config),
            stopped,
            shutdown_tx,
            pump_thread: Mutex::new(Some(pump_thread)),
        }))
    }

    pub fn start_session(&self, _mode: DictationModeDto) -> Result<(), VoiceCoreErrorDto> {
        let cfg = self
            .config
            .lock()
            .map_err(|_| VoiceCoreErrorDto::InvalidState {
                message: "config lock poisoned".into(),
            })?
            .clone();

        let session_cfg = SessionConfig {
            session_id: "mobile-session".to_string(),
            languages: cfg.languages,
            commit_granularity: CommitGranularity::LivePrefixLock,
            postproc: cfg.postproc.into(),
            beam_width: 0,
            low_cpu: true,
        };

        self.pipeline
            .start_external_session(session_cfg, cfg.sample_rate_hz.max(16_000))
            .map_err(Into::into)
    }

    pub fn stop_session(&self) -> Result<(), VoiceCoreErrorDto> {
        self.pipeline.stop_session();
        Ok(())
    }

    pub fn cancel_session(&self) -> Result<(), VoiceCoreErrorDto> {
        self.pipeline.cancel_session();
        Ok(())
    }

    /// Accepts interleaved `f32` PCM frames from native Android (`AudioRecord`/Oboe) or iOS (`AVAudioEngine`).
    pub fn push_external_pcm(
        &self,
        samples: Vec<f32>,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), VoiceCoreErrorDto> {
        self.pipeline
            .push_external_pcm(&samples, sample_rate_hz, channels)
            .map_err(Into::into)
    }

    pub fn update_postproc_config(
        &self,
        config: PostProcConfigDto,
    ) -> Result<(), VoiceCoreErrorDto> {
        self.pipeline.update_postproc_config(config.into());
        Ok(())
    }

    pub fn shutdown(&self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.shutdown_tx.try_send(());
        self.pipeline.shutdown();
        if let Ok(mut guard) = self.pump_thread.lock() {
            if let Some(h) = guard.take() {
                let _ = h.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct CountingListener {
        dropped_flag: Arc<AtomicBool>,
        states: Arc<AtomicUsize>,
    }

    impl Drop for CountingListener {
        fn drop(&mut self) {
            self.dropped_flag.store(true, Ordering::Release);
        }
    }

    impl VoiceEventListener for CountingListener {
        fn on_telemetry(&self, _telemetry: AudioTelemetryDto) {}
        fn on_transcript(&self, _delta: TranscriptDeltaDto) {}
        fn on_state_changed(&self, _state: PipelineStateDto) {
            self.states.fetch_add(1, Ordering::Relaxed);
        }
        fn on_error(&self, _error: VoiceCoreErrorDto) {}
    }

    #[test]
    fn dropping_voice_engine_handle_terminates_pump_thread_cleanly() {
        let listener_dropped = Arc::new(AtomicBool::new(false));
        let states = Arc::new(AtomicUsize::new(0));
        let cfg = VoiceCoreConfig {
            rnnoise_enabled: false,
            vad_sensitivity: 0.5,
            vad_hangover_ms: 400,
            sample_rate_hz: 16_000,
            languages: vec!["fa".into()],
            postproc: PostProcConfigDto {
                zwnj_enabled: true,
                zwnj_ast_after_he: true,
                digit_policy: DigitPolicyDto::PreserveModel,
                voice_commands_enabled: true,
            },
        };

        let handle = VoiceEngineHandle::new(
            cfg,
            Box::new(CountingListener {
                dropped_flag: Arc::clone(&listener_dropped),
                states: Arc::clone(&states),
            }),
        )
        .expect("construct handle");

        handle
            .start_session(DictationModeDto::PushToTalk)
            .expect("start session");
        std::thread::sleep(std::time::Duration::from_millis(20));

        // Drop WITHOUT calling explicit `shutdown()` — `Drop` must terminate and join pump thread,
        // which drops `listener` deterministically before `drop(handle)` returns!
        drop(handle);

        assert!(
            listener_dropped.load(Ordering::Acquire),
            "vtot-ffi-pump thread was not joined cleanly on VoiceEngineHandle drop"
        );
        assert!(
            states.load(Ordering::Relaxed) >= 1,
            "expected at least one state change dispatched via select! pump"
        );
    }
}
