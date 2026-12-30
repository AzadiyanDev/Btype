use crate::error::VoiceError;
use crate::types::AudioDeviceInfo;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, StreamConfig, SupportedBufferSize};
use crossbeam_channel::bounded;
use ringbuf::traits::Producer;
use ringbuf::HeapProd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle, Thread};
use std::time::Duration;

const STACK_DOWNMIX_CAP: usize = 1024;

/// Shared lock-free signaling handles between Thread 1 (`cpal` RT callback) and Thread 2 (`dsp-worker`).
pub struct CaptureSignals {
    pub producer_dropped_samples: Arc<AtomicU64>,
    pub consumer_parked: AtomicBool,
    pub device_faulted: AtomicBool,
}

impl Default for CaptureSignals {
    fn default() -> Self {
        Self::new(Arc::new(AtomicU64::new(0)))
    }
}

impl CaptureSignals {
    pub fn new(producer_dropped_samples: Arc<AtomicU64>) -> Self {
        Self {
            producer_dropped_samples,
            consumer_parked: AtomicBool::new(false),
            device_faulted: AtomicBool::new(false),
        }
    }
}

/// Active OS audio input stream handle (`Send + Sync` safe across all platforms).
///
/// Because `cpal::Stream` is `!Send` on Windows/macOS/Linux, the stream is created, played,
/// and dropped on a dedicated lightweight owner thread with zero `unsafe`.
pub struct CaptureHandle {
    stop_flag: Arc<AtomicBool>,
    owner_thread: Option<JoinHandle<()>>,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub device_name: String,
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.owner_thread.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, VoiceError> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());

    let devices = host
        .input_devices()
        .map_err(|e| VoiceError::AudioDeviceUnavailable(e.to_string()))?;

    let mut out = Vec::new();
    for dev in devices {
        let name = match dev.name() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let cfg = match dev.default_input_config() {
            Ok(c) => c,
            Err(_) => continue,
        };
        let is_default = default_name.as_deref() == Some(name.as_str());
        out.push(AudioDeviceInfo {
            id: name.clone(),
            name,
            is_default,
            default_sample_rate_hz: cfg.sample_rate().0,
            channels: cfg.channels(),
        });
    }
    Ok(out)
}

/// Resolves either the explicitly requested input device or the OS default input device.
pub fn resolve_input_device(
    device_id: Option<&str>,
) -> Result<(cpal::Device, cpal::SupportedStreamConfig, String), VoiceError> {
    let host = cpal::default_host();
    let device = match device_id {
        Some(wanted) if !wanted.is_empty() => host
            .input_devices()
            .map_err(|e| VoiceError::AudioDeviceUnavailable(e.to_string()))?
            .find(|d| d.name().ok().as_deref() == Some(wanted))
            .ok_or_else(|| {
                VoiceError::AudioDeviceUnavailable(format!("device not found: {wanted}"))
            })?,
        _ => host
            .default_input_device()
            .ok_or_else(|| VoiceError::AudioDeviceUnavailable("no default input device".into()))?,
    };
    let name = device
        .name()
        .unwrap_or_else(|_| "Default Microphone".into());
    let supported = device
        .default_input_config()
        .map_err(|e| VoiceError::AudioDeviceUnavailable(format!("{name}: {e}")))?;
    Ok((device, supported, name))
}

/// Opens a zero-allocation `cpal` capture stream by resolving `device_id` and delegating to
/// `start_capture_stream_resolved`.
pub fn start_capture_stream(
    device_id: Option<String>,
    prod: HeapProd<f32>,
    signals: Arc<CaptureSignals>,
    dsp_thread: Thread,
) -> Result<CaptureHandle, VoiceError> {
    let (device, supported, device_name) = resolve_input_device(device_id.as_deref())?;
    start_capture_stream_resolved(device, supported, device_name, prod, signals, dsp_thread)
}

/// Opens a zero-allocation `cpal` capture stream on a dedicated owner thread using an already
/// resolved `(device, supported, device_name)` triple so OS devices are only enumerated once.
///
/// Requests a low-latency ~10 ms `BufferSize::Fixed(target_frames)` when supported by the backend,
/// falling back to `BufferSize::Default` otherwise.
///
/// The OS audio callback performs ZERO heap allocations, ZERO mutex locks, ZERO logging,
/// and ZERO panics. Multi-channel frames are downmixed on the stack in `1024`-frame slices.
pub fn start_capture_stream_resolved(
    device: cpal::Device,
    supported: cpal::SupportedStreamConfig,
    device_name: String,
    prod: HeapProd<f32>,
    signals: Arc<CaptureSignals>,
    dsp_thread: Thread,
) -> Result<CaptureHandle, VoiceError> {
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_flag);
    let (ready_tx, ready_rx) = bounded::<Result<(u32, u16, String), VoiceError>>(1);

    let owner_thread = thread::Builder::new()
        .name("vtot-capture-owner".into())
        .spawn(move || {
            let sample_rate_hz = supported.sample_rate().0;
            let channels = supported.channels().max(1);
            let sample_format = supported.sample_format();
            let buffer_size = match *supported.buffer_size() {
                SupportedBufferSize::Range { min, max } if min <= max => {
                    let target_frames = (sample_rate_hz / 100).clamp(min, max);
                    BufferSize::Fixed(target_frames)
                }
                _ => BufferSize::Default,
            };
            let config = StreamConfig {
                channels,
                sample_rate: supported.sample_rate(),
                buffer_size,
            };

            let ch = channels as usize;
            let inv_ch = 1.0_f32 / (ch as f32);

            // Returns `HeapProd<f32>` on stream-build failure without locking during RT callbacks.
            struct ProdReturnGuard {
                prod: Option<HeapProd<f32>>,
                return_slot: Arc<std::sync::Mutex<Option<HeapProd<f32>>>>,
                committed: Arc<AtomicBool>,
            }
            impl Drop for ProdReturnGuard {
                fn drop(&mut self) {
                    if !self.committed.load(Ordering::Acquire) {
                        if let Some(p) = self.prod.take() {
                            if let Ok(mut g) = self.return_slot.lock() {
                                *g = Some(p);
                            }
                        }
                    }
                }
            }

            let return_slot = Arc::new(std::sync::Mutex::new(Some(prod)));
            let committed = Arc::new(AtomicBool::new(false));

            let build_with_cfg = |cfg: &StreamConfig| -> Result<cpal::Stream, VoiceError> {
                let local_prod = return_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .ok_or_else(|| {
                        VoiceError::AudioStream("capture ring producer unavailable".into())
                    })?;
                let mut guard = ProdReturnGuard {
                    prod: Some(local_prod),
                    return_slot: Arc::clone(&return_slot),
                    committed: Arc::clone(&committed),
                };
                let err_signals = Arc::clone(&signals);
                let err_fn = move |_err: cpal::StreamError| {
                    err_signals.device_faulted.store(true, Ordering::Release);
                };
                let cb_signals = Arc::clone(&signals);
                let cb_dsp = dsp_thread.clone();
                match sample_format {
                    SampleFormat::F32 => device
                        .build_input_stream(
                            cfg,
                            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                                if let Some(p) = guard.prod.as_mut() {
                                    push_interleaved_rt(
                                        data,
                                        ch,
                                        inv_ch,
                                        |s| s,
                                        p,
                                        &cb_signals,
                                        &cb_dsp,
                                    );
                                }
                            },
                            err_fn,
                            None,
                        )
                        .map_err(|e| VoiceError::AudioStream(e.to_string())),
                    SampleFormat::I16 => device
                        .build_input_stream(
                            cfg,
                            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                                if let Some(p) = guard.prod.as_mut() {
                                    push_interleaved_rt(
                                        data,
                                        ch,
                                        inv_ch,
                                        |s| (s as f32) / 32_768.0,
                                        p,
                                        &cb_signals,
                                        &cb_dsp,
                                    );
                                }
                            },
                            err_fn,
                            None,
                        )
                        .map_err(|e| VoiceError::AudioStream(e.to_string())),
                    SampleFormat::U16 => device
                        .build_input_stream(
                            cfg,
                            move |data: &[u16], _: &cpal::InputCallbackInfo| {
                                if let Some(p) = guard.prod.as_mut() {
                                    push_interleaved_rt(
                                        data,
                                        ch,
                                        inv_ch,
                                        |s| ((s as f32) - 32_768.0) / 32_768.0,
                                        p,
                                        &cb_signals,
                                        &cb_dsp,
                                    );
                                }
                            },
                            err_fn,
                            None,
                        )
                        .map_err(|e| VoiceError::AudioStream(e.to_string())),
                    SampleFormat::I32 => device
                        .build_input_stream(
                            cfg,
                            move |data: &[i32], _: &cpal::InputCallbackInfo| {
                                if let Some(p) = guard.prod.as_mut() {
                                    push_interleaved_rt(
                                        data,
                                        ch,
                                        inv_ch,
                                        |s| (s as f32) / 2_147_483_648.0,
                                        p,
                                        &cb_signals,
                                        &cb_dsp,
                                    );
                                }
                            },
                            err_fn,
                            None,
                        )
                        .map_err(|e| VoiceError::AudioStream(e.to_string())),
                    other => Err(VoiceError::AudioStream(format!(
                        "unsupported sample format: {other:?}"
                    ))),
                }
            };

            let stream_res = match build_with_cfg(&config) {
                Ok(s) => Ok(s),
                Err(_) if config.buffer_size != BufferSize::Default => {
                    let fallback = StreamConfig {
                        channels,
                        sample_rate: supported.sample_rate(),
                        buffer_size: BufferSize::Default,
                    };
                    build_with_cfg(&fallback)
                }
                Err(e) => Err(e),
            };
            if stream_res.is_ok() {
                committed.store(true, Ordering::Release);
            }

            let stream = match stream_res {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };

            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(VoiceError::AudioStream(e.to_string())));
                return;
            }

            let _ = ready_tx.send(Ok((sample_rate_hz, channels, device_name)));

            while !stop_clone.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_millis(50));
            }
            drop(stream);
        })
        .map_err(|e| VoiceError::AudioStream(format!("failed to spawn capture owner: {e}")))?;

    let (sample_rate_hz, channels, device_name) = ready_rx.recv().map_err(|_| {
        VoiceError::AudioStream("capture owner thread exited unexpectedly".into())
    })??;

    Ok(CaptureHandle {
        stop_flag,
        owner_thread: Some(owner_thread),
        sample_rate_hz,
        channels,
        device_name,
    })
}

/// Strictly zero-allocation, wait-free real-time downmix & ring push helper.
#[inline]
fn push_interleaved_rt<T: Copy, F: Fn(T) -> f32>(
    data: &[T],
    channels: usize,
    inv_channels: f32,
    to_f32: F,
    prod: &mut HeapProd<f32>,
    signals: &CaptureSignals,
    dsp_thread: &Thread,
) {
    let mut stack_mono = [0.0_f32; STACK_DOWNMIX_CAP];
    let frames = data.len() / channels;
    let mut frame_idx = 0usize;

    while frame_idx < frames {
        let batch = (frames - frame_idx).min(STACK_DOWNMIX_CAP);
        if channels == 1 {
            for (i, dst) in stack_mono[..batch].iter_mut().enumerate() {
                *dst = to_f32(data[frame_idx + i]).clamp(-1.0, 1.0);
            }
        } else {
            for (i, dst) in stack_mono[..batch].iter_mut().enumerate() {
                let base = (frame_idx + i) * channels;
                let mut sum = 0.0_f32;
                for c in 0..channels {
                    sum += to_f32(data[base + c]);
                }
                *dst = (sum * inv_channels).clamp(-1.0, 1.0);
            }
        }

        let written = prod.push_slice(&stack_mono[..batch]);
        if written < batch {
            signals
                .producer_dropped_samples
                .fetch_add((batch - written) as u64, Ordering::Relaxed);
        }
        frame_idx += batch;
    }

    // Wake Thread 2 ONLY if it actually parked (zero syscalls during steady streaming).
    if signals.consumer_parked.swap(false, Ordering::SeqCst) {
        dsp_thread.unpark();
    }
}
