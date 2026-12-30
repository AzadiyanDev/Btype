use crate::audio::capture_ring_capacity;
use crate::dsp::{DspChain, PreRollBuffer, TelemetryExtractor, TARGET_SAMPLE_RATE_HZ};
use crate::error::VoiceError;
use crate::stt::{StreamingStabilizer, SttEngine};
use crate::types::{
    AudioConfig, AudioTelemetry, PipelineState, PipelineStats, PostProcConfig, RawSttEvent,
    SessionConfig, TranscriptDelta,
};
use crossbeam_channel::{bounded, Receiver, SendTimeoutError, Sender, TrySendError};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Ring Buffer #2 capacity (4.096 s @ 16 kHz = 65,536 samples).
pub const STT_RING_CAPACITY_16KHZ: usize = 65_536;
/// Wake Thread 3 whenever `>= 640` samples (`40.0 ms`, exact `tinyasr::FR` frame) are queued.
pub const STT_WAKE_CHUNK_SAMPLES: usize = 640;

const STACK_EXTERNAL_DOWNMIX_CAP: usize = 1024;
/// Proactive utterance rollover thresholds for models without an EOU head (`!emits_eou`):
/// keeps Zapformer full-context `redecode()` bounded under ~8–14 s on long continuous dictations.
const ROLLOVER_SOFT_SAMPLES: usize = 8 * (TARGET_SAMPLE_RATE_HZ as usize);
const ROLLOVER_HARD_SAMPLES: usize = 14 * (TARGET_SAMPLE_RATE_HZ as usize);
const ROLLOVER_SOFT_QUIET_MS: u32 = 360;
const ROLLOVER_HARD_QUIET_MS: u32 = 120;

/// Events delivered from `voice-core` Threads 2/3 to the host (Desktop Thread 4 or UniFFI).
#[derive(Debug, Clone)]
pub enum PipelineEvent {
    StateChanged(PipelineState),
    Transcript(TranscriptDelta),
    Error(String),
}

enum SttCommand {
    StartSession {
        config: SessionConfig,
        armed_tx: Sender<()>,
    },
    StopSession,
    CancelSession,
    UpdatePostProc(PostProcConfig),
    SwapEngine(Arc<dyn SttEngine>),
    Shutdown,
}

type WarmDspCache = Arc<Mutex<Option<(u32, DspChain, TelemetryExtractor)>>>;

/// Thread-safe lossy latest-value telemetry mailbox so slow UI consumers never block DSP.
pub struct TelemetryMailbox {
    tx: Sender<AudioTelemetry>,
    rx: Receiver<AudioTelemetry>,
}

impl Default for TelemetryMailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryMailbox {
    pub fn new() -> Self {
        let (tx, rx) = bounded(1);
        Self { tx, rx }
    }

    pub fn publish(&self, frame: AudioTelemetry) {
        match self.tx.try_send(frame) {
            Ok(()) => {}
            Err(TrySendError::Full(latest)) => {
                // Drop stale unread frame and push newest
                let _ = self.rx.try_recv();
                let _ = self.tx.try_send(latest);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn receiver(&self) -> Receiver<AudioTelemetry> {
        self.rx.clone()
    }
}

struct ActiveAudioPath {
    stop_flag: Arc<AtomicBool>,
    flush_on_stop: Arc<AtomicBool>,
    #[cfg(feature = "cpal-capture")]
    capture_handle: Option<crate::audio::capture::CaptureHandle>,
    external_prod: Option<Mutex<HeapProd<f32>>>,
    external_sr: u32,
    dsp_thread: Option<JoinHandle<()>>,
}

/// UI-agnostic orchestrator managing the 3 real-time core threads:
/// - Thread 1: `cpal` RT capture callback (or `push_external_pcm` on mobile/tests)
/// - Thread 2: `dsp-worker` (RNNoise @ 48 kHz → Sinc 3:1 → 16 kHz HPF → Pre-Roll/Direct → 60 Hz FFT)
/// - Thread 3: `stt-worker` (`SttEngine` + `StreamingStabilizer` + `PersianPostProcessor`)
pub struct CorePipeline {
    engine: Arc<RwLock<Arc<dyn SttEngine>>>,
    engine_has_built_in_vad: Arc<AtomicBool>,
    audio_cfg: Arc<RwLock<AudioConfig>>,
    audio_cfg_version: Arc<AtomicU64>,
    telemetry_mailbox: Arc<TelemetryMailbox>,
    event_tx: Sender<PipelineEvent>,
    event_rx: Receiver<PipelineEvent>,
    stt_cmd_tx: Sender<SttCommand>,
    stt_prod: Arc<Mutex<HeapProd<f32>>>,
    stt_active: Arc<AtomicBool>,
    stt_parked: Arc<AtomicBool>,
    dsp_vad_active: Arc<AtomicBool>,
    mic_test_active: Arc<AtomicBool>,
    shutdown_flag: Arc<AtomicBool>,
    latest_latency_ms: Arc<AtomicU32>,
    producer_dropped: Arc<AtomicU64>,
    consumer_stale_dropped: Arc<AtomicU64>,
    dsp_frames_processed: Arc<AtomicU64>,
    cached_dsp: WarmDspCache,
    active_audio: Mutex<Option<ActiveAudioPath>>,
    stt_thread_handle: Thread,
    stt_thread: Mutex<Option<JoinHandle<()>>>,
}

impl CorePipeline {
    pub fn new(engine: Arc<dyn SttEngine>, audio_cfg: AudioConfig) -> Self {
        let (event_tx, event_rx) = bounded(256);
        let (stt_cmd_tx, stt_cmd_rx) = bounded(64);
        let telemetry_mailbox = Arc::new(TelemetryMailbox::new());
        let engine_has_built_in_vad = Arc::new(AtomicBool::new(engine.capabilities().built_in_vad));
        let audio_cfg_version = Arc::new(AtomicU64::new(1));
        let stt_active = Arc::new(AtomicBool::new(false));
        let stt_parked = Arc::new(AtomicBool::new(false));
        let dsp_vad_active = Arc::new(AtomicBool::new(false));
        let mic_test_active = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let latest_latency_ms = Arc::new(AtomicU32::new(0));
        let producer_dropped = Arc::new(AtomicU64::new(0));
        let consumer_stale_dropped = Arc::new(AtomicU64::new(0));
        let dsp_frames_processed = Arc::new(AtomicU64::new(0));
        let cached_dsp: WarmDspCache = Arc::new(Mutex::new(None));

        let stt_rb = HeapRb::<f32>::new(STT_RING_CAPACITY_16KHZ);
        let (stt_prod, stt_cons) = stt_rb.split();

        let stt_thread = spawn_stt_worker(
            Arc::clone(&engine),
            stt_cons,
            stt_cmd_rx,
            event_tx.clone(),
            Arc::clone(&stt_active),
            Arc::clone(&dsp_vad_active),
            Arc::clone(&stt_parked),
            Arc::clone(&latest_latency_ms),
            Arc::clone(&shutdown_flag),
        );
        let stt_thread_handle = stt_thread.thread().clone();

        Self {
            engine: Arc::new(RwLock::new(engine)),
            engine_has_built_in_vad,
            audio_cfg: Arc::new(RwLock::new(audio_cfg)),
            audio_cfg_version,
            telemetry_mailbox,
            event_tx,
            event_rx,
            stt_cmd_tx,
            stt_prod: Arc::new(Mutex::new(stt_prod)),
            stt_active,
            stt_parked,
            dsp_vad_active,
            mic_test_active,
            shutdown_flag,
            latest_latency_ms,
            producer_dropped,
            consumer_stale_dropped,
            dsp_frames_processed,
            cached_dsp,
            active_audio: Mutex::new(None),
            stt_thread_handle,
            stt_thread: Mutex::new(Some(stt_thread)),
        }
    }

    pub fn telemetry_receiver(&self) -> Receiver<AudioTelemetry> {
        self.telemetry_mailbox.receiver()
    }

    pub fn event_receiver(&self) -> Receiver<PipelineEvent> {
        self.event_rx.clone()
    }

    pub fn stats(&self) -> PipelineStats {
        PipelineStats {
            producer_dropped_samples: self.producer_dropped.load(Ordering::Relaxed),
            consumer_stale_dropped_samples: self.consumer_stale_dropped.load(Ordering::Relaxed),
            dsp_frames_processed: self.dsp_frames_processed.load(Ordering::Relaxed),
        }
    }

    pub fn update_audio_config(&self, cfg: AudioConfig) {
        if let Ok(mut guard) = self.audio_cfg.write() {
            *guard = cfg;
        }
        self.audio_cfg_version.fetch_add(1, Ordering::Release);
    }

    pub fn update_postproc_config(&self, cfg: PostProcConfig) {
        let _ = self.stt_cmd_tx.send(SttCommand::UpdatePostProc(cfg));
        self.wake_stt_thread();
    }

    pub fn swap_engine(&self, engine: Arc<dyn SttEngine>) {
        let built_in_vad = engine.capabilities().built_in_vad;
        if let Ok(mut guard) = self.engine.write() {
            *guard = Arc::clone(&engine);
        }
        self.engine_has_built_in_vad
            .store(built_in_vad, Ordering::Release);
        let _ = self.stt_cmd_tx.send(SttCommand::SwapEngine(engine));
        self.wake_stt_thread();
    }

    pub fn current_engine_id(&self) -> &'static str {
        self.engine.read().map(|e| e.id()).unwrap_or("unknown")
    }

    /// Starts a live dictation session using OS `cpal` capture (desktop).
    #[cfg(feature = "cpal-capture")]
    pub fn start_session(&self, session_cfg: SessionConfig) -> Result<(), VoiceError> {
        self.stop_active_audio(false);
        self.mic_test_active.store(false, Ordering::Release);
        self.stt_active.store(false, Ordering::Release);

        let audio_cfg = self.audio_cfg.read().map(|g| g.clone()).unwrap_or_default();

        // Enumerate and resolve OS audio input device ONCE.
        let (device, supported, device_name) =
            crate::audio::capture::resolve_input_device(audio_cfg.device_id.as_deref())?;
        let sr_in = supported.sample_rate().0;

        // Arm Thread 3 and clear stale Ring Buffer #2 audio BEFORE enabling capture/DSP writes.
        let (armed_tx, armed_rx) = bounded(1);
        let _ = self.stt_cmd_tx.send(SttCommand::StartSession {
            config: session_cfg,
            armed_tx,
        });
        self.wake_stt_thread();
        let _ = armed_rx.recv_timeout(Duration::from_millis(250));

        let cap = capture_ring_capacity(sr_in);
        let rb = HeapRb::<f32>::new(cap);
        let (prod, cons) = rb.split();
        let signals = Arc::new(crate::audio::capture::CaptureSignals::new(Arc::clone(
            &self.producer_dropped,
        )));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flush_on_stop = Arc::new(AtomicBool::new(false));

        self.stt_active.store(true, Ordering::Release);

        let dsp_thread = match spawn_dsp_worker(
            sr_in,
            cons,
            Arc::clone(&self.audio_cfg),
            Arc::clone(&self.audio_cfg_version),
            Arc::clone(&self.telemetry_mailbox),
            Arc::clone(&self.stt_prod),
            Arc::clone(&self.stt_active),
            Arc::clone(&self.engine_has_built_in_vad),
            Arc::clone(&self.dsp_vad_active),
            Arc::clone(&self.stt_parked),
            self.stt_thread_handle.clone(),
            self.stt_cmd_tx.clone(),
            Arc::clone(&self.latest_latency_ms),
            Arc::clone(&self.producer_dropped),
            Arc::clone(&self.consumer_stale_dropped),
            Arc::clone(&self.dsp_frames_processed),
            Arc::clone(&self.cached_dsp),
            Arc::clone(&stop_flag),
            Arc::clone(&flush_on_stop),
            Arc::clone(&self.shutdown_flag),
            Some(Arc::clone(&signals)),
            self.event_tx.clone(),
        ) {
            Ok(t) => t,
            Err(err) => {
                self.stt_active.store(false, Ordering::Release);
                let _ = self.stt_cmd_tx.send(SttCommand::CancelSession);
                self.wake_stt_thread();
                return Err(err);
            }
        };

        let handle = match crate::audio::capture::start_capture_stream_resolved(
            device,
            supported,
            device_name,
            prod,
            Arc::clone(&signals),
            dsp_thread.thread().clone(),
        ) {
            Ok(h) => h,
            Err(err) => {
                // Cleanly tear down `dsp_thread` and cancel STT on capture-open failure.
                self.stt_active.store(false, Ordering::Release);
                stop_flag.store(true, Ordering::Release);
                dsp_thread.thread().unpark();
                let _ = dsp_thread.join();
                let _ = self.stt_cmd_tx.send(SttCommand::CancelSession);
                self.wake_stt_thread();
                return Err(err);
            }
        };

        if let Ok(mut guard) = self.active_audio.lock() {
            *guard = Some(ActiveAudioPath {
                stop_flag,
                flush_on_stop,
                capture_handle: Some(handle),
                external_prod: None,
                external_sr: sr_in,
                dsp_thread: Some(dsp_thread),
            });
        }

        send_critical_event(
            &self.event_tx,
            PipelineEvent::StateChanged(PipelineState::Listening),
            &self.shutdown_flag,
        );
        Ok(())
    }

    /// Starts a live session fed externally via `push_external_pcm` (mobile UniFFI & headless tests).
    pub fn start_external_session(
        &self,
        session_cfg: SessionConfig,
        sample_rate_hz: u32,
    ) -> Result<(), VoiceError> {
        self.stop_active_audio(false);
        self.mic_test_active.store(false, Ordering::Release);
        self.stt_active.store(false, Ordering::Release);

        // Synchronize with Thread 3 clearing Ring Buffer #2 BEFORE enabling new writes.
        let (armed_tx, armed_rx) = bounded(1);
        let _ = self.stt_cmd_tx.send(SttCommand::StartSession {
            config: session_cfg,
            armed_tx,
        });
        self.wake_stt_thread();
        let _ = armed_rx.recv_timeout(Duration::from_millis(250));

        let cap = capture_ring_capacity(sample_rate_hz);
        let rb = HeapRb::<f32>::new(cap);
        let (prod, cons) = rb.split();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flush_on_stop = Arc::new(AtomicBool::new(false));

        self.stt_active.store(true, Ordering::Release);

        let dsp_thread = match spawn_dsp_worker(
            sample_rate_hz,
            cons,
            Arc::clone(&self.audio_cfg),
            Arc::clone(&self.audio_cfg_version),
            Arc::clone(&self.telemetry_mailbox),
            Arc::clone(&self.stt_prod),
            Arc::clone(&self.stt_active),
            Arc::clone(&self.engine_has_built_in_vad),
            Arc::clone(&self.dsp_vad_active),
            Arc::clone(&self.stt_parked),
            self.stt_thread_handle.clone(),
            self.stt_cmd_tx.clone(),
            Arc::clone(&self.latest_latency_ms),
            Arc::clone(&self.producer_dropped),
            Arc::clone(&self.consumer_stale_dropped),
            Arc::clone(&self.dsp_frames_processed),
            Arc::clone(&self.cached_dsp),
            Arc::clone(&stop_flag),
            Arc::clone(&flush_on_stop),
            Arc::clone(&self.shutdown_flag),
            #[cfg(feature = "cpal-capture")]
            None,
            self.event_tx.clone(),
        ) {
            Ok(t) => t,
            Err(err) => {
                self.stt_active.store(false, Ordering::Release);
                let _ = self.stt_cmd_tx.send(SttCommand::CancelSession);
                self.wake_stt_thread();
                return Err(err);
            }
        };

        if let Ok(mut guard) = self.active_audio.lock() {
            *guard = Some(ActiveAudioPath {
                stop_flag,
                flush_on_stop,
                #[cfg(feature = "cpal-capture")]
                capture_handle: None,
                external_prod: Some(Mutex::new(prod)),
                external_sr: sample_rate_hz,
                dsp_thread: Some(dsp_thread),
            });
        }

        send_critical_event(
            &self.event_tx,
            PipelineEvent::StateChanged(PipelineState::Listening),
            &self.shutdown_flag,
        );
        Ok(())
    }

    /// Pushes external PCM frames (`f32` interleaved) into the active external session.
    /// Multi-channel frames are downmixed on a stack buffer with zero heap allocations.
    pub fn push_external_pcm(
        &self,
        samples: &[f32],
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), VoiceError> {
        let ch = channels.max(1) as usize;
        let guard = self
            .active_audio
            .lock()
            .map_err(|_| VoiceError::InvalidState("audio lock poisoned".into()))?;

        let path = guard.as_ref().ok_or_else(|| {
            VoiceError::InvalidState(
                "no active external session; call start_external_session first".into(),
            )
        })?;

        if path.external_sr != sample_rate_hz {
            return Err(VoiceError::InvalidConfig(format!(
                "sample rate mismatch: session expects {} Hz, got {} Hz",
                path.external_sr, sample_rate_hz
            )));
        }

        let prod_mutex = path.external_prod.as_ref().ok_or_else(|| {
            VoiceError::InvalidState(
                "active session is using cpal capture, not external PCM".into(),
            )
        })?;

        let mut prod = prod_mutex
            .lock()
            .map_err(|_| VoiceError::InvalidState("producer lock poisoned".into()))?;

        if ch == 1 {
            let written = prod.push_slice(samples);
            if written < samples.len() {
                self.producer_dropped
                    .fetch_add((samples.len() - written) as u64, Ordering::Relaxed);
            }
        } else {
            let frames = samples.len() / ch;
            let inv = 1.0_f32 / (ch as f32);
            let mut stack_mono = [0.0_f32; STACK_EXTERNAL_DOWNMIX_CAP];
            let mut frame_idx = 0usize;
            while frame_idx < frames {
                let batch = (frames - frame_idx).min(STACK_EXTERNAL_DOWNMIX_CAP);
                for (i, dst) in stack_mono[..batch].iter_mut().enumerate() {
                    let base = (frame_idx + i) * ch;
                    let mut sum = 0.0_f32;
                    for c in 0..ch {
                        sum += samples[base + c];
                    }
                    *dst = (sum * inv).clamp(-1.0, 1.0);
                }
                let written = prod.push_slice(&stack_mono[..batch]);
                if written < batch {
                    self.producer_dropped
                        .fetch_add((batch - written) as u64, Ordering::Relaxed);
                }
                frame_idx += batch;
            }
        }

        if let Some(t) = &path.dsp_thread {
            t.thread().unpark();
        }
        Ok(())
    }

    /// Runs live 60 Hz microphone telemetry (for Model & Audio VU meter) without waking STT.
    #[cfg(feature = "cpal-capture")]
    pub fn start_mic_test(&self) -> Result<(), VoiceError> {
        self.stop_active_audio(false);
        self.stt_active.store(false, Ordering::Release);
        self.mic_test_active.store(true, Ordering::Release);

        let audio_cfg = self.audio_cfg.read().map(|g| g.clone()).unwrap_or_default();

        let (device, supported, device_name) =
            crate::audio::capture::resolve_input_device(audio_cfg.device_id.as_deref())?;
        let sr_in = supported.sample_rate().0;

        let cap = capture_ring_capacity(sr_in);
        let rb = HeapRb::<f32>::new(cap);
        let (prod, cons) = rb.split();
        let signals = Arc::new(crate::audio::capture::CaptureSignals::new(Arc::clone(
            &self.producer_dropped,
        )));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flush_on_stop = Arc::new(AtomicBool::new(false));

        let dsp_thread = match spawn_dsp_worker(
            sr_in,
            cons,
            Arc::clone(&self.audio_cfg),
            Arc::clone(&self.audio_cfg_version),
            Arc::clone(&self.telemetry_mailbox),
            Arc::clone(&self.stt_prod),
            Arc::clone(&self.stt_active),
            Arc::clone(&self.engine_has_built_in_vad),
            Arc::clone(&self.dsp_vad_active),
            Arc::clone(&self.stt_parked),
            self.stt_thread_handle.clone(),
            self.stt_cmd_tx.clone(),
            Arc::clone(&self.latest_latency_ms),
            Arc::clone(&self.producer_dropped),
            Arc::clone(&self.consumer_stale_dropped),
            Arc::clone(&self.dsp_frames_processed),
            Arc::clone(&self.cached_dsp),
            Arc::clone(&stop_flag),
            Arc::clone(&flush_on_stop),
            Arc::clone(&self.shutdown_flag),
            Some(Arc::clone(&signals)),
            self.event_tx.clone(),
        ) {
            Ok(t) => t,
            Err(err) => {
                self.mic_test_active.store(false, Ordering::Release);
                return Err(err);
            }
        };

        let handle = match crate::audio::capture::start_capture_stream_resolved(
            device,
            supported,
            device_name,
            prod,
            Arc::clone(&signals),
            dsp_thread.thread().clone(),
        ) {
            Ok(h) => h,
            Err(err) => {
                stop_flag.store(true, Ordering::Release);
                dsp_thread.thread().unpark();
                let _ = dsp_thread.join();
                self.mic_test_active.store(false, Ordering::Release);
                return Err(err);
            }
        };

        if let Ok(mut guard) = self.active_audio.lock() {
            *guard = Some(ActiveAudioPath {
                stop_flag,
                flush_on_stop,
                capture_handle: Some(handle),
                external_prod: None,
                external_sr: sr_in,
                dsp_thread: Some(dsp_thread),
            });
        }
        Ok(())
    }

    pub fn is_mic_test_active(&self) -> bool {
        self.mic_test_active.load(Ordering::Acquire)
    }

    pub fn stop_mic_test(&self) {
        // Only tear down audio when mic-test actually owns the stream (never kill live dictation!).
        if self.mic_test_active.swap(false, Ordering::AcqRel) {
            self.stop_active_audio(false);
        }
    }

    /// Gracefully stops audio capture, drains Ring Buffer #1 and flushes `DspChain` into
    /// Ring Buffer #2, and then triggers `SttSession::finish()` so final speech is never clipped.
    pub fn stop_session(&self) {
        self.stop_active_audio(true);
        self.stt_active.store(false, Ordering::Release);
        send_critical_event(
            &self.event_tx,
            PipelineEvent::StateChanged(PipelineState::Processing),
            &self.shutdown_flag,
        );
        let _ = self.stt_cmd_tx.send(SttCommand::StopSession);
        self.wake_stt_thread();
    }

    /// Immediately aborts the active session without flushing tentative draft text.
    pub fn cancel_session(&self) {
        self.stop_active_audio(false);
        self.stt_active.store(false, Ordering::Release);
        let _ = self.stt_cmd_tx.send(SttCommand::CancelSession);
        self.wake_stt_thread();
    }

    /// Stops all worker threads cleanly.
    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::Release);
        self.stop_active_audio(false);
        self.stt_active.store(false, Ordering::Release);
        let _ = self.stt_cmd_tx.send(SttCommand::Shutdown);
        self.wake_stt_thread();
        if let Ok(mut guard) = self.stt_thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }

    fn wake_stt_thread(&self) {
        if self.stt_parked.swap(false, Ordering::SeqCst) {
            self.stt_thread_handle.unpark();
        }
    }

    /// Releases an already-stopped capture/DSP audio path (e.g., after `auto_stop_silence_ms`
    /// or device fault) without disturbing a newly started live session.
    pub fn release_inactive_audio(&self) {
        let stale = if let Ok(mut guard) = self.active_audio.lock() {
            if guard
                .as_ref()
                .is_some_and(|a| a.stop_flag.load(Ordering::Acquire))
            {
                guard.take()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(mut active) = stale {
            #[cfg(feature = "cpal-capture")]
            drop(active.capture_handle.take());
            drop(active.external_prod.take());
            if let Some(t) = active.dsp_thread.take() {
                t.thread().unpark();
                let _ = t.join();
            }
        }
    }

    fn stop_active_audio(&self, flush_tail: bool) {
        if let Ok(mut guard) = self.active_audio.lock() {
            if let Some(mut active) = guard.take() {
                // Halt capture FIRST so no new samples arrive while Thread 2 drains Ring Buffer #1.
                #[cfg(feature = "cpal-capture")]
                drop(active.capture_handle.take());
                drop(active.external_prod.take());

                active.flush_on_stop.store(flush_tail, Ordering::Release);
                active.stop_flag.store(true, Ordering::Release);
                if let Some(t) = active.dsp_thread.take() {
                    t.thread().unpark();
                    let _ = t.join();
                }
            }
        }
    }
}

impl Drop for CorePipeline {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[inline]
fn send_critical_event(
    event_tx: &Sender<PipelineEvent>,
    mut event: PipelineEvent,
    shutdown_flag: &AtomicBool,
) {
    loop {
        match event_tx.send_timeout(event, Duration::from_millis(50)) {
            Ok(()) => return,
            Err(SendTimeoutError::Timeout(ev)) => {
                if shutdown_flag.load(Ordering::Acquire) {
                    return;
                }
                event = ev;
            }
            Err(SendTimeoutError::Disconnected(_)) => return,
        }
    }
}

#[inline]
fn send_transcript_event(
    event_tx: &Sender<PipelineEvent>,
    delta: TranscriptDelta,
    shutdown_flag: &AtomicBool,
) {
    if delta.committed_delta.is_some() || delta.is_replace {
        send_critical_event(event_tx, PipelineEvent::Transcript(delta), shutdown_flag);
    } else {
        let _ = event_tx.try_send(PipelineEvent::Transcript(delta));
    }
}

#[inline]
fn push_stt_samples(
    prod: &mut HeapProd<f32>,
    samples: &[f32],
    dropped_counter: &AtomicU64,
    stt_parked: &AtomicBool,
    stt_thread: &Thread,
    force_wake: bool,
) {
    if samples.is_empty() {
        return;
    }
    let written = prod.push_slice(samples);
    if written < samples.len() {
        dropped_counter.fetch_add((samples.len() - written) as u64, Ordering::Relaxed);
    }
    if (force_wake || prod.occupied_len() >= STT_WAKE_CHUNK_SAMPLES)
        && stt_parked.swap(false, Ordering::SeqCst)
    {
        stt_thread.unpark();
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_dsp_worker(
    sr_in: u32,
    mut cons: HeapCons<f32>,
    audio_cfg: Arc<RwLock<AudioConfig>>,
    audio_cfg_version: Arc<AtomicU64>,
    telemetry_mailbox: Arc<TelemetryMailbox>,
    stt_prod: Arc<Mutex<HeapProd<f32>>>,
    stt_active: Arc<AtomicBool>,
    engine_has_built_in_vad: Arc<AtomicBool>,
    dsp_vad_active: Arc<AtomicBool>,
    stt_parked: Arc<AtomicBool>,
    stt_thread_handle: Thread,
    stt_cmd_tx: Sender<SttCommand>,
    latest_latency_ms: Arc<AtomicU32>,
    producer_dropped: Arc<AtomicU64>,
    consumer_stale_dropped: Arc<AtomicU64>,
    dsp_frames_processed: Arc<AtomicU64>,
    cached_dsp: WarmDspCache,
    stop_flag: Arc<AtomicBool>,
    flush_on_stop: Arc<AtomicBool>,
    shutdown_flag: Arc<AtomicBool>,
    #[cfg(feature = "cpal-capture")] signals: Option<Arc<crate::audio::capture::CaptureSignals>>,
    event_tx: Sender<PipelineEvent>,
) -> Result<JoinHandle<()>, VoiceError> {
    let mut cached_cfg_ver = audio_cfg_version.load(Ordering::Acquire);
    let mut cached_cfg = audio_cfg.read().map(|g| g.clone()).unwrap_or_default();
    let initial_rnnoise = cached_cfg.rnnoise_enabled;
    #[cfg(feature = "rnnoise")]
    let want_rnnoise = initial_rnnoise && sr_in >= 24_000;
    #[cfg(not(feature = "rnnoise"))]
    let want_rnnoise = false;

    // Reuse warm `DspChain` & `TelemetryExtractor` across sessions to avoid reallocating Rubato
    // sinc tables and FFT plans on every Push-to-Talk press.
    let cached_pair = cached_dsp.lock().ok().and_then(|mut g| g.take());
    let (mut dsp, mut telemetry) = match cached_pair {
        Some((cached_sr, mut chain, mut tel)) => {
            tel.reset();
            let dsp_chain = if cached_sr == sr_in && chain.rnnoise_active() == want_rnnoise {
                chain.reset();
                chain
            } else {
                DspChain::new(sr_in, initial_rnnoise)?
            };
            (dsp_chain, tel)
        }
        None => (
            DspChain::new(sr_in, initial_rnnoise)?,
            TelemetryExtractor::new(),
        ),
    };

    dsp_vad_active.store(false, Ordering::Release);

    thread::Builder::new()
        .name("vtot-dsp-worker".into())
        .spawn(move || {
            let mut preroll = PreRollBuffer::new();
            let mut read_buf = [0.0_f32; 2048];
            let mut speech_latched = false;
            let mut last_vad_active = false;
            let mut last_emitted_speaking = false;
            let mut silence_after_speech_ms: f32 = 0.0;
            let stale_limit = (sr_in as usize / 4).max(4096);
            let target_backlog = (sr_in as usize / 25).max(512); // <= 40 ms

            while !stop_flag.load(Ordering::Acquire) {
                #[cfg(feature = "cpal-capture")]
                if let Some(sig) = &signals {
                    if sig.device_faulted.swap(false, Ordering::AcqRel) {
                        send_critical_event(
                            &event_tx,
                            PipelineEvent::Error(
                                "audio input device disconnected or stream faulted".into(),
                            ),
                            &shutdown_flag,
                        );
                        send_critical_event(
                            &event_tx,
                            PipelineEvent::StateChanged(PipelineState::Error),
                            &shutdown_flag,
                        );
                        break;
                    }
                }

                let occupied = cons.occupied_len();
                if occupied == 0 {
                    #[cfg(feature = "cpal-capture")]
                    if let Some(sig) = &signals {
                        sig.consumer_parked.store(true, Ordering::SeqCst);
                        // Re-check after setting `consumer_parked` to eliminate lost-wakeup race.
                        if cons.occupied_len() > 0 || stop_flag.load(Ordering::Acquire) {
                            sig.consumer_parked.store(false, Ordering::Release);
                            continue;
                        }
                    }
                    thread::park_timeout(Duration::from_millis(4));
                    #[cfg(feature = "cpal-capture")]
                    if let Some(sig) = &signals {
                        sig.consumer_parked.store(false, Ordering::Release);
                    }
                    continue;
                }

                // Consumer-side drop-oldest staleness recovery if OS stalled > 250 ms
                if occupied > stale_limit {
                    let excess = occupied - target_backlog;
                    let skipped = cons.skip(excess);
                    consumer_stale_dropped.fetch_add(skipped as u64, Ordering::Relaxed);
                }

                let n = cons.pop_slice(&mut read_buf);
                if n == 0 {
                    continue;
                }

                // Only lock & clone `AudioConfig` when `audio_cfg_version` actually incremented.
                let cur_ver = audio_cfg_version.load(Ordering::Acquire);
                if cur_ver != cached_cfg_ver {
                    if let Ok(g) = audio_cfg.read() {
                        cached_cfg = g.clone();
                    }
                    cached_cfg_ver = cur_ver;
                }

                // Recreate DSP chain if RNNoise toggle changed dynamically
                #[cfg(feature = "rnnoise")]
                let want_rnnoise_now = cached_cfg.rnnoise_enabled && sr_in >= 24_000;
                #[cfg(not(feature = "rnnoise"))]
                let want_rnnoise_now = false;
                if want_rnnoise_now != dsp.rnnoise_active() {
                    if let Ok(new_dsp) = DspChain::new(sr_in, cached_cfg.rnnoise_enabled) {
                        dsp = new_dsp;
                    }
                }

                let out = match dsp.process(&read_buf[..n]) {
                    Ok(o) => o,
                    Err(e) => {
                        send_critical_event(
                            &event_tx,
                            PipelineEvent::Error(e.to_string()),
                            &shutdown_flag,
                        );
                        break;
                    }
                };

                if out.samples_16khz.is_empty() {
                    continue;
                }

                dsp_frames_processed.fetch_add(1, Ordering::Relaxed);

                let mut vad_hit = false;
                let mut frames_emitted: u32 = 0;
                let now_ms = unix_timestamp_ms();
                let lat_ms = latest_latency_ms.load(Ordering::Relaxed);
                let is_stt_active = stt_active.load(Ordering::Acquire);
                let base_state = if is_stt_active {
                    PipelineState::Listening
                } else {
                    PipelineState::Idle
                };

                telemetry.push_samples(
                    out.samples_16khz,
                    out.rnnoise_vad,
                    out.rnnoise_active,
                    &cached_cfg,
                    base_state,
                    lat_ms,
                    now_ms,
                    |frame| {
                        frames_emitted += 1;
                        if frame.vad_active {
                            vad_hit = true;
                        }
                        telemetry_mailbox.publish(frame);
                    },
                );

                // Gate VAD state updates strictly behind `frames_emitted > 0` so intermediate
                // 48 kHz RNNoise ticks (160 samples < 267-sample telemetry hop) NEVER emit
                // spurious `StateChanged(Listening)` toggles during continuous speech.
                if frames_emitted > 0 {
                    last_vad_active = vad_hit;
                    dsp_vad_active.store(vad_hit, Ordering::Release);
                }

                if is_stt_active {
                    if frames_emitted > 0 && last_vad_active != last_emitted_speaking {
                        last_emitted_speaking = last_vad_active;
                        let next = if last_vad_active {
                            PipelineState::Speaking
                        } else {
                            PipelineState::Listening
                        };
                        send_critical_event(
                            &event_tx,
                            PipelineEvent::StateChanged(next),
                            &shutdown_flag,
                        );
                    }

                    let built_in_vad = engine_has_built_in_vad.load(Ordering::Acquire);
                    if let Ok(mut prod) = stt_prod.lock() {
                        if built_in_vad {
                            // Stream 16 kHz directly to STT without `FastVadGate` withholding
                            // so soft speech is never clipped or dropped.
                            if last_vad_active {
                                speech_latched = true;
                            }
                            push_stt_samples(
                                &mut prod,
                                out.samples_16khz,
                                &producer_dropped,
                                &stt_parked,
                                &stt_thread_handle,
                                false,
                            );
                        } else if last_vad_active || speech_latched {
                            if !speech_latched {
                                speech_latched = true;
                                preroll.drain_into(|chunk| {
                                    push_stt_samples(
                                        &mut prod,
                                        chunk,
                                        &producer_dropped,
                                        &stt_parked,
                                        &stt_thread_handle,
                                        false,
                                    );
                                });
                            }
                            push_stt_samples(
                                &mut prod,
                                out.samples_16khz,
                                &producer_dropped,
                                &stt_parked,
                                &stt_thread_handle,
                                false,
                            );
                        } else {
                            // Keep feeding 300 ms pre-roll while quiet for non-VAD engines
                            preroll.push_slice(out.samples_16khz);
                        }
                    }

                    // Optional auto-stop after sustained silence following speech
                    if cached_cfg.auto_stop_silence_ms > 0 && speech_latched && frames_emitted > 0 {
                        if last_vad_active {
                            silence_after_speech_ms = 0.0;
                        } else {
                            silence_after_speech_ms += (frames_emitted as f32) * (1000.0 / 60.0);
                            if silence_after_speech_ms >= cached_cfg.auto_stop_silence_ms as f32 {
                                if let Ok(flushed) = dsp.flush() {
                                    if !flushed.samples_16khz.is_empty() {
                                        if let Ok(mut prod) = stt_prod.lock() {
                                            push_stt_samples(
                                                &mut prod,
                                                flushed.samples_16khz,
                                                &producer_dropped,
                                                &stt_parked,
                                                &stt_thread_handle,
                                                true,
                                            );
                                        }
                                    }
                                }
                                stt_active.store(false, Ordering::Release);
                                stop_flag.store(true, Ordering::Release);
                                send_critical_event(
                                    &event_tx,
                                    PipelineEvent::StateChanged(PipelineState::Processing),
                                    &shutdown_flag,
                                );
                                let _ = stt_cmd_tx.send(SttCommand::StopSession);
                                if stt_parked.swap(false, Ordering::SeqCst) {
                                    stt_thread_handle.unpark();
                                }
                                break;
                            }
                        }
                    }
                } else {
                    speech_latched = false;
                    last_vad_active = false;
                    last_emitted_speaking = false;
                    silence_after_speech_ms = 0.0;
                    preroll.reset();
                }
            }

            // Zero-clip stop drain: drain remaining Ring Buffer #1 samples and flush `DspChain`
            // into Ring Buffer #2 before Thread 3 executes `SttSession::finish()`.
            if flush_on_stop.load(Ordering::Acquire) && stt_active.load(Ordering::Acquire) {
                let built_in_vad = engine_has_built_in_vad.load(Ordering::Acquire);
                let forward_tail = built_in_vad || speech_latched;
                if forward_tail {
                    loop {
                        let n = cons.pop_slice(&mut read_buf);
                        if n == 0 {
                            break;
                        }
                        if let Ok(out) = dsp.process(&read_buf[..n]) {
                            if !out.samples_16khz.is_empty() {
                                if let Ok(mut prod) = stt_prod.lock() {
                                    push_stt_samples(
                                        &mut prod,
                                        out.samples_16khz,
                                        &producer_dropped,
                                        &stt_parked,
                                        &stt_thread_handle,
                                        true,
                                    );
                                }
                            }
                        }
                    }
                    if let Ok(flushed) = dsp.flush() {
                        if !flushed.samples_16khz.is_empty() {
                            if let Ok(mut prod) = stt_prod.lock() {
                                push_stt_samples(
                                    &mut prod,
                                    flushed.samples_16khz,
                                    &producer_dropped,
                                    &stt_parked,
                                    &stt_thread_handle,
                                    true,
                                );
                            }
                        }
                    }
                    if stt_parked.swap(false, Ordering::SeqCst) {
                        stt_thread_handle.unpark();
                    }
                }
            }

            dsp_vad_active.store(false, Ordering::Release);

            // Return DSP chain & telemetry extractor to warm cache for instant next session startup.
            if let Ok(mut guard) = cached_dsp.lock() {
                *guard = Some((sr_in, dsp, telemetry));
            }
        })
        .map_err(|e| VoiceError::DspInit(format!("failed to spawn dsp worker: {e}")))
}

#[allow(clippy::too_many_arguments)]
fn spawn_stt_worker(
    initial_engine: Arc<dyn SttEngine>,
    mut cons: HeapCons<f32>,
    cmd_rx: Receiver<SttCommand>,
    event_tx: Sender<PipelineEvent>,
    stt_active: Arc<AtomicBool>,
    dsp_vad_active: Arc<AtomicBool>,
    stt_parked: Arc<AtomicBool>,
    latest_latency_ms: Arc<AtomicU32>,
    shutdown_flag: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("vtot-stt-worker".into())
        .spawn(move || {
            let mut engine = initial_engine;

            while !shutdown_flag.load(Ordering::Acquire) {
                match cmd_rx.recv() {
                    Ok(SttCommand::SwapEngine(new_eng)) => {
                        engine = new_eng;
                    }
                    Ok(SttCommand::StartSession { config, armed_tx }) => {
                        let mut next_session = Some((config, armed_tx));
                        while let Some((session_cfg, armed)) = next_session.take() {
                            // Drain any leftover stale samples BEFORE signaling `armed` to caller.
                            let _ = cons.clear();
                            let _ = armed.send(());

                            let mut deferred_swap: Option<Arc<dyn SttEngine>> = None;
                            let mut deferred_start: Option<(SessionConfig, Sender<()>)> = None;
                            run_scoped_stt_session(
                                &*engine,
                                session_cfg,
                                &mut cons,
                                &cmd_rx,
                                &event_tx,
                                &stt_active,
                                &dsp_vad_active,
                                &stt_parked,
                                &latest_latency_ms,
                                &shutdown_flag,
                                &mut deferred_swap,
                                &mut deferred_start,
                            );
                            if let Some(new_eng) = deferred_swap {
                                engine = new_eng;
                            }
                            if shutdown_flag.load(Ordering::Acquire) {
                                break;
                            }
                            next_session = deferred_start;
                        }
                    }
                    Ok(SttCommand::Shutdown) | Err(_) => break,
                    Ok(SttCommand::StopSession)
                    | Ok(SttCommand::CancelSession)
                    | Ok(SttCommand::UpdatePostProc(_)) => {}
                }
            }
        })
        .expect("failed to spawn vtot-stt-worker")
}

#[allow(clippy::too_many_arguments)]
fn run_scoped_stt_session(
    engine: &dyn SttEngine,
    session_cfg: SessionConfig,
    cons: &mut HeapCons<f32>,
    cmd_rx: &Receiver<SttCommand>,
    event_tx: &Sender<PipelineEvent>,
    stt_active: &AtomicBool,
    dsp_vad_active: &AtomicBool,
    stt_parked: &AtomicBool,
    latest_latency_ms: &AtomicU32,
    shutdown_flag: &AtomicBool,
    deferred_swap: &mut Option<Arc<dyn SttEngine>>,
    deferred_start: &mut Option<(SessionConfig, Sender<()>)>,
) {
    let engine_emits_eou = engine.capabilities().emits_eou;
    let mut session = match engine.create_session(&session_cfg) {
        Ok(s) => s,
        Err(e) => {
            send_critical_event(event_tx, PipelineEvent::Error(e.to_string()), shutdown_flag);
            send_critical_event(
                event_tx,
                PipelineEvent::StateChanged(PipelineState::Error),
                shutdown_flag,
            );
            stt_active.store(false, Ordering::Release);
            return;
        }
    };

    let mut stabilizer = StreamingStabilizer::new(
        session_cfg.session_id.clone(),
        session_cfg.commit_granularity,
        session_cfg.postproc.clone(),
    );

    let mut chunk_buf = [0.0_f32; 4096];
    let mut finish_requested = false;
    let mut cancelled = false;
    let mut in_eou_processing = false;
    let mut segment_samples: usize = 0;
    let mut quiet_since: Option<Instant> = None;

    while !shutdown_flag.load(Ordering::Acquire) {
        // Non-blocking check for control commands
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                SttCommand::StopSession => finish_requested = true,
                SttCommand::CancelSession | SttCommand::Shutdown => {
                    cancelled = true;
                    break;
                }
                SttCommand::UpdatePostProc(cfg) => stabilizer.update_postproc_config(cfg),
                SttCommand::SwapEngine(new_eng) => {
                    *deferred_swap = Some(new_eng);
                }
                SttCommand::StartSession { config, armed_tx } => {
                    *deferred_start = Some((config, armed_tx));
                    cancelled = true;
                    break;
                }
            }
        }

        if cancelled {
            let _ = cons.clear();
            if deferred_start.is_none() {
                send_critical_event(
                    event_tx,
                    PipelineEvent::StateChanged(PipelineState::Idle),
                    shutdown_flag,
                );
            }
            return;
        }

        // Track silence duration from Thread 2's VAD for dwell promotion & proactive rollover.
        let now = Instant::now();
        if dsp_vad_active.load(Ordering::Acquire) {
            quiet_since = None;
        } else if quiet_since.is_none() {
            quiet_since = Some(now);
        }
        let vad_silent_ms = quiet_since
            .map(|t| now.duration_since(t).as_millis().min(u32::MAX as u128) as u32)
            .unwrap_or(0);

        let avail = cons.occupied_len();
        if avail >= STT_WAKE_CHUNK_SAMPLES || (finish_requested && avail > 0) {
            let to_read = avail.min(chunk_buf.len());
            let n = cons.pop_slice(&mut chunk_buf[..to_read]);
            if n > 0 {
                segment_samples += n;
                let t0 = Instant::now();
                match session.push_audio(&chunk_buf[..n]) {
                    Ok(events) => {
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        latest_latency_ms.store(lat, Ordering::Relaxed);
                        for ev in events {
                            let is_commit = matches!(ev, RawSttEvent::Commit(_));
                            if is_commit {
                                segment_samples = 0;
                            }
                            if matches!(ev, RawSttEvent::EndOfUtterance { .. }) {
                                in_eou_processing = true;
                                send_critical_event(
                                    event_tx,
                                    PipelineEvent::StateChanged(PipelineState::Processing),
                                    shutdown_flag,
                                );
                            }
                            if let Some(delta) = stabilizer.handle_event(ev, lat) {
                                send_transcript_event(event_tx, delta, shutdown_flag);
                            }
                            // Return from mid-session EOU Processing -> Listening once utterance commits
                            if is_commit
                                && in_eou_processing
                                && !finish_requested
                                && stt_active.load(Ordering::Acquire)
                            {
                                in_eou_processing = false;
                                send_critical_event(
                                    event_tx,
                                    PipelineEvent::StateChanged(PipelineState::Listening),
                                    shutdown_flag,
                                );
                            }
                        }

                        // Promote dwell-ready draft words even while continuous audio produces
                        // deduplicated (empty) `Partial` updates during brief speaker pauses.
                        if !finish_requested && stabilizer.has_pending_draft() {
                            if let Some(delta) =
                                stabilizer.poll_dwell_commit(Instant::now(), vad_silent_ms)
                            {
                                send_transcript_event(event_tx, delta, shutdown_flag);
                            }
                        }

                        // Proactive utterance rollover for no-EOU models so full-context re-decode
                        // time stays bounded on long continuous dictations.
                        if !engine_emits_eou
                            && !finish_requested
                            && stt_active.load(Ordering::Acquire)
                            && should_proactive_rollover(segment_samples, vad_silent_ms)
                        {
                            let Some(next_session) = perform_proactive_rollover(
                                engine,
                                &session_cfg,
                                session,
                                &mut stabilizer,
                                event_tx,
                                stt_active,
                                latest_latency_ms,
                                shutdown_flag,
                            ) else {
                                return;
                            };
                            session = next_session;
                            segment_samples = 0;
                            quiet_since = None;
                        }
                    }
                    Err(e) => {
                        send_critical_event(
                            event_tx,
                            PipelineEvent::Error(e.to_string()),
                            shutdown_flag,
                        );
                        send_critical_event(
                            event_tx,
                            PipelineEvent::StateChanged(PipelineState::Error),
                            shutdown_flag,
                        );
                        return;
                    }
                }
            }
            continue;
        }

        if finish_requested {
            let t0 = Instant::now();
            match session.finish() {
                Ok(events) => {
                    let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    latest_latency_ms.store(lat, Ordering::Relaxed);
                    for ev in events {
                        if let Some(delta) = stabilizer.handle_event(ev, lat) {
                            send_transcript_event(event_tx, delta, shutdown_flag);
                        }
                    }
                }
                Err(e) => {
                    send_critical_event(
                        event_tx,
                        PipelineEvent::Error(e.to_string()),
                        shutdown_flag,
                    );
                }
            }
            send_critical_event(
                event_tx,
                PipelineEvent::StateChanged(PipelineState::Idle),
                shutdown_flag,
            );
            return;
        }

        // Dwell promotion & proactive rollover check while waiting between audio frames
        if stabilizer.has_pending_draft() {
            if let Some(delta) = stabilizer.poll_dwell_commit(Instant::now(), vad_silent_ms) {
                send_transcript_event(event_tx, delta, shutdown_flag);
            }
        }
        if !engine_emits_eou
            && stt_active.load(Ordering::Acquire)
            && should_proactive_rollover(segment_samples, vad_silent_ms)
        {
            let Some(next_session) = perform_proactive_rollover(
                engine,
                &session_cfg,
                session,
                &mut stabilizer,
                event_tx,
                stt_active,
                latest_latency_ms,
                shutdown_flag,
            ) else {
                return;
            };
            session = next_session;
            segment_samples = 0;
            quiet_since = None;
        }

        // Event-driven park/unpark (zero 4 ms spin-polling).
        stt_parked.store(true, Ordering::SeqCst);
        if cons.occupied_len() >= STT_WAKE_CHUNK_SAMPLES
            || !cmd_rx.is_empty()
            || shutdown_flag.load(Ordering::Acquire)
        {
            stt_parked.store(false, Ordering::Release);
            continue;
        }
        let timeout = if stabilizer.has_pending_draft() {
            Duration::from_millis(60)
        } else {
            Duration::from_millis(25)
        };
        thread::park_timeout(timeout);
        stt_parked.store(false, Ordering::Release);
    }
}

#[allow(clippy::too_many_arguments)]
fn perform_proactive_rollover<'e>(
    engine: &'e dyn SttEngine,
    session_cfg: &SessionConfig,
    mut session: Box<dyn crate::stt::SttSession + 'e>,
    stabilizer: &mut StreamingStabilizer,
    event_tx: &Sender<PipelineEvent>,
    stt_active: &AtomicBool,
    latest_latency_ms: &AtomicU32,
    shutdown_flag: &AtomicBool,
) -> Option<Box<dyn crate::stt::SttSession + 'e>> {
    let t_roll = Instant::now();
    let mut saw_commit = false;
    match session.finish() {
        Ok(roll_events) => {
            let rlat = t_roll.elapsed().as_millis().min(u32::MAX as u128) as u32;
            latest_latency_ms.store(rlat, Ordering::Relaxed);
            for ev in roll_events {
                if matches!(ev, RawSttEvent::Commit(_)) {
                    saw_commit = true;
                }
                if let Some(delta) = stabilizer.handle_event(ev, rlat) {
                    send_transcript_event(event_tx, delta, shutdown_flag);
                }
            }
        }
        Err(e) => {
            send_critical_event(event_tx, PipelineEvent::Error(e.to_string()), shutdown_flag);
        }
    }
    stabilizer.reset_for_rollover(saw_commit);
    drop(session);
    match engine.create_session(session_cfg) {
        Ok(next) => Some(next),
        Err(e) => {
            send_critical_event(event_tx, PipelineEvent::Error(e.to_string()), shutdown_flag);
            send_critical_event(
                event_tx,
                PipelineEvent::StateChanged(PipelineState::Error),
                shutdown_flag,
            );
            stt_active.store(false, Ordering::Release);
            None
        }
    }
}

#[inline]
fn should_proactive_rollover(segment_samples: usize, vad_silent_ms: u32) -> bool {
    (segment_samples >= ROLLOVER_SOFT_SAMPLES && vad_silent_ms >= ROLLOVER_SOFT_QUIET_MS)
        || (segment_samples >= ROLLOVER_HARD_SAMPLES && vad_silent_ms >= ROLLOVER_HARD_QUIET_MS)
}

fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
