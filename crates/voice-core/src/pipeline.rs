use crate::audio::capture_ring_capacity;
use crate::dsp::{DspChain, PreRollBuffer, TelemetryExtractor, TARGET_SAMPLE_RATE_HZ};
use crate::error::VoiceError;
use crate::stt::{StreamingStabilizer, SttEngine};
use crate::types::{
    AudioConfig, AudioTelemetry, PipelineState, PipelineStats, PostProcConfig, RawSttEvent,
    SessionConfig, TranscriptDelta,
};
use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Ring Buffer #2 capacity (4.096 s @ 16 kHz = 65,536 samples).
pub const STT_RING_CAPACITY_16KHZ: usize = 65_536;
/// Wake Thread 3 whenever `>= 512` samples (`32.0 ms`, Silero VAD native frame) are queued.
pub const STT_WAKE_CHUNK_SAMPLES: usize = 512;

/// Events delivered from `voice-core` Threads 2/3 to the host (Desktop Thread 4 or UniFFI).
#[derive(Debug, Clone)]
pub enum PipelineEvent {
    StateChanged(PipelineState),
    Transcript(TranscriptDelta),
    Error(String),
}

enum SttCommand {
    StartSession(SessionConfig),
    StopSession,
    CancelSession,
    UpdatePostProc(PostProcConfig),
    SwapEngine(Arc<dyn SttEngine>),
    Shutdown,
}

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
    #[cfg(feature = "cpal-capture")]
    _capture_handle: Option<crate::audio::capture::CaptureHandle>,
    external_prod: Option<Mutex<HeapProd<f32>>>,
    external_sr: u32,
    dsp_thread: Option<JoinHandle<()>>,
}

/// UI-agnostic orchestrator managing the 3 real-time core threads:
/// - Thread 1: `cpal` RT capture callback (or `push_external_pcm` on mobile/tests)
/// - Thread 2: `dsp-worker` (RNNoise @ 48 kHz → Sinc 3:1 → 16 kHz HPF → 300 ms Pre-Roll → 60 Hz FFT)
/// - Thread 3: `stt-worker` (`SttEngine` + `StreamingStabilizer` + `PersianPostProcessor`)
pub struct CorePipeline {
    engine: Arc<RwLock<Arc<dyn SttEngine>>>,
    audio_cfg: Arc<RwLock<AudioConfig>>,
    telemetry_mailbox: Arc<TelemetryMailbox>,
    event_tx: Sender<PipelineEvent>,
    event_rx: Receiver<PipelineEvent>,
    stt_cmd_tx: Sender<SttCommand>,
    stt_prod: Arc<Mutex<HeapProd<f32>>>,
    stt_active: Arc<AtomicBool>,
    mic_test_active: Arc<AtomicBool>,
    shutdown_flag: Arc<AtomicBool>,
    latest_latency_ms: Arc<AtomicU32>,
    producer_dropped: Arc<AtomicU64>,
    consumer_stale_dropped: Arc<AtomicU64>,
    dsp_frames_processed: Arc<AtomicU64>,
    active_audio: Mutex<Option<ActiveAudioPath>>,
    stt_thread: Mutex<Option<JoinHandle<()>>>,
}

impl CorePipeline {
    pub fn new(engine: Arc<dyn SttEngine>, audio_cfg: AudioConfig) -> Self {
        let (event_tx, event_rx) = bounded(256);
        let (stt_cmd_tx, stt_cmd_rx) = bounded(64);
        let telemetry_mailbox = Arc::new(TelemetryMailbox::new());
        let stt_active = Arc::new(AtomicBool::new(false));
        let mic_test_active = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let latest_latency_ms = Arc::new(AtomicU32::new(0));
        let producer_dropped = Arc::new(AtomicU64::new(0));
        let consumer_stale_dropped = Arc::new(AtomicU64::new(0));
        let dsp_frames_processed = Arc::new(AtomicU64::new(0));

        let stt_rb = HeapRb::<f32>::new(STT_RING_CAPACITY_16KHZ);
        let (stt_prod, stt_cons) = stt_rb.split();

        let stt_thread = spawn_stt_worker(
            Arc::clone(&engine),
            stt_cons,
            stt_cmd_rx,
            event_tx.clone(),
            Arc::clone(&stt_active),
            Arc::clone(&latest_latency_ms),
            Arc::clone(&shutdown_flag),
        );

        Self {
            engine: Arc::new(RwLock::new(engine)),
            audio_cfg: Arc::new(RwLock::new(audio_cfg)),
            telemetry_mailbox,
            event_tx,
            event_rx,
            stt_cmd_tx,
            stt_prod: Arc::new(Mutex::new(stt_prod)),
            stt_active,
            mic_test_active,
            shutdown_flag,
            latest_latency_ms,
            producer_dropped,
            consumer_stale_dropped,
            dsp_frames_processed,
            active_audio: Mutex::new(None),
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
    }

    pub fn update_postproc_config(&self, cfg: PostProcConfig) {
        let _ = self.stt_cmd_tx.send(SttCommand::UpdatePostProc(cfg));
    }

    pub fn swap_engine(&self, engine: Arc<dyn SttEngine>) {
        if let Ok(mut guard) = self.engine.write() {
            *guard = Arc::clone(&engine);
        }
        let _ = self.stt_cmd_tx.send(SttCommand::SwapEngine(engine));
    }

    pub fn current_engine_id(&self) -> &'static str {
        self.engine.read().map(|e| e.id()).unwrap_or("unknown")
    }

    /// Starts a live dictation session using OS `cpal` capture (desktop).
    #[cfg(feature = "cpal-capture")]
    pub fn start_session(&self, session_cfg: SessionConfig) -> Result<(), VoiceError> {
        self.stop_active_audio();
        self.mic_test_active.store(false, Ordering::Release);

        let audio_cfg = self.audio_cfg.read().map(|g| g.clone()).unwrap_or_default();

        let (_, supported, _) =
            crate::audio::capture::resolve_input_device(audio_cfg.device_id.as_deref())?;
        let sr_in = supported.sample_rate().0;

        let cap = capture_ring_capacity(sr_in);
        let rb = HeapRb::<f32>::new(cap);
        let (prod, cons) = rb.split();
        let signals = Arc::new(crate::audio::capture::CaptureSignals::new(Arc::clone(
            &self.producer_dropped,
        )));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let dsp_thread = spawn_dsp_worker(
            sr_in,
            cons,
            Arc::clone(&self.audio_cfg),
            Arc::clone(&self.telemetry_mailbox),
            Arc::clone(&self.stt_prod),
            Arc::clone(&self.stt_active),
            self.stt_cmd_tx.clone(),
            Arc::clone(&self.latest_latency_ms),
            Arc::clone(&self.consumer_stale_dropped),
            Arc::clone(&self.dsp_frames_processed),
            Arc::clone(&stop_flag),
            Some(Arc::clone(&signals)),
            self.event_tx.clone(),
        )?;

        let handle = match crate::audio::capture::start_capture_stream(
            audio_cfg.device_id.clone(),
            prod,
            Arc::clone(&signals),
            dsp_thread.thread().clone(),
        ) {
            Ok(h) => h,
            Err(err) => {
                // Cleanly tear down `dsp_thread` on capture-open failure (zero thread leak)
                stop_flag.store(true, Ordering::Release);
                dsp_thread.thread().unpark();
                let _ = dsp_thread.join();
                return Err(err);
            }
        };

        let _ = self.stt_cmd_tx.send(SttCommand::StartSession(session_cfg));
        self.stt_active.store(true, Ordering::Release);

        if let Ok(mut guard) = self.active_audio.lock() {
            *guard = Some(ActiveAudioPath {
                stop_flag,
                _capture_handle: Some(handle),
                external_prod: None,
                external_sr: sr_in,
                dsp_thread: Some(dsp_thread),
            });
        }

        let _ = self
            .event_tx
            .try_send(PipelineEvent::StateChanged(PipelineState::Listening));
        Ok(())
    }

    /// Starts a live session fed externally via `push_external_pcm` (mobile UniFFI & headless tests).
    pub fn start_external_session(
        &self,
        session_cfg: SessionConfig,
        sample_rate_hz: u32,
    ) -> Result<(), VoiceError> {
        self.stop_active_audio();
        self.mic_test_active.store(false, Ordering::Release);

        let cap = capture_ring_capacity(sample_rate_hz);
        let rb = HeapRb::<f32>::new(cap);
        let (prod, cons) = rb.split();
        let stop_flag = Arc::new(AtomicBool::new(false));

        let _ = self.stt_cmd_tx.send(SttCommand::StartSession(session_cfg));
        self.stt_active.store(true, Ordering::Release);

        let dsp_thread = spawn_dsp_worker(
            sample_rate_hz,
            cons,
            Arc::clone(&self.audio_cfg),
            Arc::clone(&self.telemetry_mailbox),
            Arc::clone(&self.stt_prod),
            Arc::clone(&self.stt_active),
            self.stt_cmd_tx.clone(),
            Arc::clone(&self.latest_latency_ms),
            Arc::clone(&self.consumer_stale_dropped),
            Arc::clone(&self.dsp_frames_processed),
            Arc::clone(&stop_flag),
            #[cfg(feature = "cpal-capture")]
            None,
            self.event_tx.clone(),
        )?;

        if let Ok(mut guard) = self.active_audio.lock() {
            *guard = Some(ActiveAudioPath {
                stop_flag,
                #[cfg(feature = "cpal-capture")]
                _capture_handle: None,
                external_prod: Some(Mutex::new(prod)),
                external_sr: sample_rate_hz,
                dsp_thread: Some(dsp_thread),
            });
        }

        let _ = self
            .event_tx
            .try_send(PipelineEvent::StateChanged(PipelineState::Listening));
        Ok(())
    }

    /// Pushes external PCM frames (`f32` interleaved) into the active external session.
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
            let mut mono = Vec::with_capacity(frames);
            for f in 0..frames {
                let mut sum = 0.0_f32;
                for c in 0..ch {
                    sum += samples[f * ch + c];
                }
                mono.push((sum * inv).clamp(-1.0, 1.0));
            }
            let written = prod.push_slice(&mono);
            if written < mono.len() {
                self.producer_dropped
                    .fetch_add((mono.len() - written) as u64, Ordering::Relaxed);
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
        self.stop_active_audio();
        self.stt_active.store(false, Ordering::Release);
        self.mic_test_active.store(true, Ordering::Release);

        let audio_cfg = self.audio_cfg.read().map(|g| g.clone()).unwrap_or_default();

        let (_, supported, _) =
            crate::audio::capture::resolve_input_device(audio_cfg.device_id.as_deref())?;
        let sr_in = supported.sample_rate().0;

        let cap = capture_ring_capacity(sr_in);
        let rb = HeapRb::<f32>::new(cap);
        let (prod, cons) = rb.split();
        let signals = Arc::new(crate::audio::capture::CaptureSignals::new(Arc::clone(
            &self.producer_dropped,
        )));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let dsp_thread = spawn_dsp_worker(
            sr_in,
            cons,
            Arc::clone(&self.audio_cfg),
            Arc::clone(&self.telemetry_mailbox),
            Arc::clone(&self.stt_prod),
            Arc::clone(&self.stt_active),
            self.stt_cmd_tx.clone(),
            Arc::clone(&self.latest_latency_ms),
            Arc::clone(&self.consumer_stale_dropped),
            Arc::clone(&self.dsp_frames_processed),
            Arc::clone(&stop_flag),
            Some(Arc::clone(&signals)),
            self.event_tx.clone(),
        )?;

        let handle = match crate::audio::capture::start_capture_stream(
            audio_cfg.device_id.clone(),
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
                _capture_handle: Some(handle),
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
            self.stop_active_audio();
        }
    }

    /// Gracefully stops audio capture and triggers `SttSession::finish()` to flush pending words.
    pub fn stop_session(&self) {
        self.stop_active_audio();
        self.stt_active.store(false, Ordering::Release);
        let _ = self
            .event_tx
            .try_send(PipelineEvent::StateChanged(PipelineState::Processing));
        let _ = self.stt_cmd_tx.send(SttCommand::StopSession);
    }

    /// Immediately aborts the active session without flushing tentative draft text.
    pub fn cancel_session(&self) {
        self.stop_active_audio();
        self.stt_active.store(false, Ordering::Release);
        let _ = self.stt_cmd_tx.send(SttCommand::CancelSession);
    }

    /// Stops all worker threads cleanly.
    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::Release);
        self.stop_active_audio();
        self.stt_active.store(false, Ordering::Release);
        let _ = self.stt_cmd_tx.send(SttCommand::Shutdown);
        if let Ok(mut guard) = self.stt_thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }

    fn stop_active_audio(&self) {
        if let Ok(mut guard) = self.active_audio.lock() {
            if let Some(mut active) = guard.take() {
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

#[allow(clippy::too_many_arguments)]
fn spawn_dsp_worker(
    sr_in: u32,
    mut cons: HeapCons<f32>,
    audio_cfg: Arc<RwLock<AudioConfig>>,
    telemetry_mailbox: Arc<TelemetryMailbox>,
    stt_prod: Arc<Mutex<HeapProd<f32>>>,
    stt_active: Arc<AtomicBool>,
    stt_cmd_tx: Sender<SttCommand>,
    latest_latency_ms: Arc<AtomicU32>,
    consumer_stale_dropped: Arc<AtomicU64>,
    dsp_frames_processed: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    #[cfg(feature = "cpal-capture")] signals: Option<Arc<crate::audio::capture::CaptureSignals>>,
    event_tx: Sender<PipelineEvent>,
) -> Result<JoinHandle<()>, VoiceError> {
    let initial_rnnoise = audio_cfg.read().map(|c| c.rnnoise_enabled).unwrap_or(true);
    let mut dsp = DspChain::new(sr_in, initial_rnnoise)?;

    thread::Builder::new()
        .name("vtot-dsp-worker".into())
        .spawn(move || {
            let mut preroll = PreRollBuffer::new();
            let mut telemetry = TelemetryExtractor::new();
            let mut read_buf = [0.0_f32; 2048];
            let mut speech_latched = false;
            let mut last_emitted_speaking = false;
            let mut silence_after_speech_ms: f32 = 0.0;
            let stale_limit = (sr_in as usize / 4).max(4096);
            let target_backlog = (sr_in as usize / 25).max(512); // <= 40 ms

            while !stop_flag.load(Ordering::Acquire) {
                #[cfg(feature = "cpal-capture")]
                if let Some(sig) = &signals {
                    if sig.device_faulted.swap(false, Ordering::AcqRel) {
                        let _ = event_tx.try_send(PipelineEvent::Error(
                            "audio input device disconnected or stream faulted".into(),
                        ));
                        let _ =
                            event_tx.try_send(PipelineEvent::StateChanged(PipelineState::Error));
                        break;
                    }
                }

                let occupied = cons.occupied_len();
                if occupied == 0 {
                    #[cfg(feature = "cpal-capture")]
                    if let Some(sig) = &signals {
                        sig.consumer_parked.store(true, Ordering::Release);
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

                let cfg = audio_cfg.read().map(|g| g.clone()).unwrap_or_default();

                // Recreate DSP chain if RNNoise toggle changed dynamically
                let want_rnnoise = cfg.rnnoise_enabled && sr_in >= 24_000;
                if want_rnnoise != dsp.rnnoise_active() {
                    if let Ok(new_dsp) = DspChain::new(sr_in, cfg.rnnoise_enabled) {
                        dsp = new_dsp;
                    }
                }

                let out = match dsp.process(&read_buf[..n]) {
                    Ok(o) => o,
                    Err(e) => {
                        let _ = event_tx.try_send(PipelineEvent::Error(e.to_string()));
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
                let base_state = if stt_active.load(Ordering::Acquire) {
                    PipelineState::Listening
                } else {
                    PipelineState::Idle
                };

                telemetry.push_samples(
                    out.samples_16khz,
                    out.rnnoise_vad,
                    out.rnnoise_active,
                    &cfg,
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

                // Route 16 kHz audio to Thread 3 with 300 ms pre-roll protection
                if stt_active.load(Ordering::Acquire) {
                    if vad_hit != last_emitted_speaking {
                        last_emitted_speaking = vad_hit;
                        let next = if vad_hit {
                            PipelineState::Speaking
                        } else {
                            PipelineState::Listening
                        };
                        let _ = event_tx.try_send(PipelineEvent::StateChanged(next));
                    }
                    if let Ok(mut prod) = stt_prod.lock() {
                        if vad_hit || speech_latched {
                            if !speech_latched {
                                speech_latched = true;
                                preroll.drain_into(|chunk| {
                                    let _ = prod.push_slice(chunk);
                                });
                            }
                            let _ = prod.push_slice(out.samples_16khz);
                        } else {
                            // Keep feeding pre-roll while quiet
                            preroll.push_slice(out.samples_16khz);
                        }
                    }

                    // Optional auto-stop after sustained silence following speech
                    if cfg.auto_stop_silence_ms > 0 && speech_latched {
                        if vad_hit {
                            silence_after_speech_ms = 0.0;
                        } else if frames_emitted > 0 {
                            silence_after_speech_ms += (frames_emitted as f32) * (1000.0 / 60.0);
                            if silence_after_speech_ms >= cfg.auto_stop_silence_ms as f32 {
                                stt_active.store(false, Ordering::Release);
                                stop_flag.store(true, Ordering::Release);
                                let _ = event_tx
                                    .try_send(PipelineEvent::StateChanged(PipelineState::Processing));
                                let _ = stt_cmd_tx.send(SttCommand::StopSession);
                                break;
                            }
                        }
                    }
                } else {
                    speech_latched = false;
                    last_emitted_speaking = false;
                    silence_after_speech_ms = 0.0;
                    preroll.reset();
                }
            }

            // Emit final silent telemetry frame when DSP worker halts
            let _ = event_tx;
            let _ = TARGET_SAMPLE_RATE_HZ;
        })
        .map_err(|e| VoiceError::DspInit(format!("failed to spawn dsp worker: {e}")))
}

fn spawn_stt_worker(
    initial_engine: Arc<dyn SttEngine>,
    mut cons: HeapCons<f32>,
    cmd_rx: Receiver<SttCommand>,
    event_tx: Sender<PipelineEvent>,
    stt_active: Arc<AtomicBool>,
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
                    Ok(SttCommand::StartSession(session_cfg)) => {
                        // Drain any leftover stale samples before opening new session
                        let _ = cons.clear();
                        let mut deferred_swap: Option<Arc<dyn SttEngine>> = None;
                        let mut deferred_start: Option<SessionConfig> = None;
                        run_scoped_stt_session(
                            &*engine,
                            session_cfg,
                            &mut cons,
                            &cmd_rx,
                            &event_tx,
                            &stt_active,
                            &latest_latency_ms,
                            &mut engine_swap_slot(&shutdown_flag),
                            &mut deferred_swap,
                            &mut deferred_start,
                        );
                        if let Some(new_eng) = deferred_swap {
                            engine = new_eng;
                        }
                        if let Some(next_cfg) = deferred_start {
                            let _ = cons.clear();
                            let mut swap2 = None;
                            let mut start2 = None;
                            run_scoped_stt_session(
                                &*engine,
                                next_cfg,
                                &mut cons,
                                &cmd_rx,
                                &event_tx,
                                &stt_active,
                                &latest_latency_ms,
                                &mut engine_swap_slot(&shutdown_flag),
                                &mut swap2,
                                &mut start2,
                            );
                            if let Some(new_eng) = swap2 {
                                engine = new_eng;
                            }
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

fn engine_swap_slot(flag: &Arc<AtomicBool>) -> Arc<AtomicBool> {
    Arc::clone(flag)
}

#[allow(clippy::too_many_arguments)]
fn run_scoped_stt_session(
    engine: &dyn SttEngine,
    session_cfg: SessionConfig,
    cons: &mut HeapCons<f32>,
    cmd_rx: &Receiver<SttCommand>,
    event_tx: &Sender<PipelineEvent>,
    stt_active: &AtomicBool,
    latest_latency_ms: &AtomicU32,
    shutdown_flag: &mut Arc<AtomicBool>,
    deferred_swap: &mut Option<Arc<dyn SttEngine>>,
    deferred_start: &mut Option<SessionConfig>,
) {
    let mut session = match engine.create_session(&session_cfg) {
        Ok(s) => s,
        Err(e) => {
            let _ = event_tx.try_send(PipelineEvent::Error(e.to_string()));
            let _ = event_tx.try_send(PipelineEvent::StateChanged(PipelineState::Error));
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
                SttCommand::StartSession(next_cfg) => {
                    *deferred_start = Some(next_cfg);
                    cancelled = true;
                    break;
                }
            }
        }

        if cancelled {
            let _ = cons.clear();
            if deferred_start.is_none() {
                let _ = event_tx.try_send(PipelineEvent::StateChanged(PipelineState::Idle));
            }
            return;
        }

        let avail = cons.occupied_len();
        if avail >= STT_WAKE_CHUNK_SAMPLES || (finish_requested && avail > 0) {
            let to_read = avail.min(chunk_buf.len());
            let n = cons.pop_slice(&mut chunk_buf[..to_read]);
            if n > 0 {
                let t0 = Instant::now();
                match session.push_audio(&chunk_buf[..n]) {
                    Ok(events) => {
                        let lat = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
                        latest_latency_ms.store(lat, Ordering::Relaxed);
                        for ev in events {
                            let is_commit = matches!(ev, RawSttEvent::Commit(_));
                            if matches!(ev, RawSttEvent::EndOfUtterance { .. }) {
                                in_eou_processing = true;
                                let _ = event_tx.try_send(PipelineEvent::StateChanged(
                                    PipelineState::Processing,
                                ));
                            }
                            if let Some(delta) = stabilizer.handle_event(ev, lat) {
                                let _ = event_tx.try_send(PipelineEvent::Transcript(delta));
                            }
                            // Return from mid-session EOU Processing -> Listening once utterance commits
                            if is_commit
                                && in_eou_processing
                                && !finish_requested
                                && stt_active.load(Ordering::Acquire)
                            {
                                in_eou_processing = false;
                                let _ = event_tx.try_send(PipelineEvent::StateChanged(
                                    PipelineState::Listening,
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        let _ = event_tx.try_send(PipelineEvent::Error(e.to_string()));
                        let _ =
                            event_tx.try_send(PipelineEvent::StateChanged(PipelineState::Error));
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
                            let _ = event_tx.try_send(PipelineEvent::Transcript(delta));
                        }
                    }
                }
                Err(e) => {
                    let _ = event_tx.try_send(PipelineEvent::Error(e.to_string()));
                }
            }
            let _ = event_tx.try_send(PipelineEvent::StateChanged(PipelineState::Idle));
            return;
        }

        thread::sleep(Duration::from_millis(4));
    }
}

fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
