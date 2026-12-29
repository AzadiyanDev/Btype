use crate::types::{AudioConfig, AudioTelemetry, PipelineState};
use realfft::{num_complex::Complex32, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// Exact 512-point Real FFT size at 16 kHz (`Δf = 31.25 Hz`, 32 ms analysis window).
pub const FFT_SIZE: usize = 512;
/// Repeating 3-step Bresenham hop schedule (`800 samples / 50 ms = 60.000 Hz` exact).
const HOP_SCHEDULE: [usize; 3] = [267, 267, 266];

const LOW_BINS: std::ops::RangeInclusive<usize> = 2..=10; // 62.5 – 312.5 Hz
const MID_BINS: std::ops::RangeInclusive<usize> = 11..=64; // 343.75 – 2000.0 Hz
const HIGH_BINS: std::ops::RangeInclusive<usize> = 65..=240; // 2031.25 – 7500.0 Hz

/// Asymmetric EMA smoothing constants for `dt = 16.6667 ms` (60 Hz):
/// `tau_attack = 15 ms -> alpha = 0.671`, `tau_release = 110 ms -> alpha = 0.141`.
const ALPHA_ATTACK: f32 = 0.671;
const ALPHA_RELEASE: f32 = 0.141;

const HANN_COHERENT_NORM_SQ: f32 = (FFT_SIZE as f32 * 0.5) * (FFT_SIZE as f32 * 0.5);

#[inline]
fn ema_asymmetric(prev: f32, target: f32) -> f32 {
    let alpha = if target > prev {
        ALPHA_ATTACK
    } else {
        ALPHA_RELEASE
    };
    prev + alpha * (target - prev)
}

#[inline]
fn db_to_unit(db: f32, min_db: f32, max_db: f32) -> f32 {
    ((db - min_db) / (max_db - min_db)).clamp(0.0, 1.0)
}

/// Fast Thread-2 voice activity gate combining optional `rnnoise_vad` with an adaptive
/// RMS dBFS noise-floor detector and configurable hangover.
pub struct FastVadGate {
    noise_floor_dbfs: f32,
    hangover_frames_left: u32,
    active: bool,
}

impl Default for FastVadGate {
    fn default() -> Self {
        Self::new()
    }
}

impl FastVadGate {
    pub fn new() -> Self {
        Self {
            noise_floor_dbfs: -58.0,
            hangover_frames_left: 0,
            active: false,
        }
    }

    pub fn reset(&mut self) {
        self.noise_floor_dbfs = -58.0;
        self.hangover_frames_left = 0;
        self.active = false;
    }

    /// Evaluates one 60 Hz frame (`16.67 ms`) and returns updated `vad_active`.
    pub fn update(&mut self, hop_dbfs: f32, rnnoise_vad: Option<f32>, cfg: &AudioConfig) -> bool {
        let configured_dbfs = cfg.configured_vad_dbfs();
        let adaptive_threshold = configured_dbfs.max(self.noise_floor_dbfs + 8.0);
        let energy_hit = hop_dbfs >= adaptive_threshold;

        let speech_detected = match rnnoise_vad {
            Some(p) => {
                // Blend RNNoise probability with energy floor so loud non-speech clicks don't
                // constantly trip, and quiet voiced syllables still trigger cleanly.
                let prob_thresh =
                    (0.65 - cfg.vad_sensitivity.clamp(0.0, 1.0) * 0.45).clamp(0.15, 0.75);
                (p >= prob_thresh && hop_dbfs >= configured_dbfs - 6.0) || energy_hit
            }
            None => energy_hit,
        };

        if speech_detected {
            let hangover_frames = ((cfg.vad_hangover_ms as f32) / 16.6667).round() as u32;
            self.hangover_frames_left = hangover_frames.max(1);
            self.active = true;
        } else {
            // Slowly adapt noise floor downward fast / upward slowly during quiet frames
            if hop_dbfs < self.noise_floor_dbfs {
                self.noise_floor_dbfs += 0.08 * (hop_dbfs - self.noise_floor_dbfs);
            } else {
                self.noise_floor_dbfs += 0.005 * (hop_dbfs - self.noise_floor_dbfs);
            }
            self.noise_floor_dbfs = self.noise_floor_dbfs.clamp(-75.0, -30.0);

            if self.hangover_frames_left > 0 {
                self.hangover_frames_left -= 1;
                self.active = self.hangover_frames_left > 0;
            } else {
                self.active = false;
            }
        }

        self.active
    }
}

/// Deterministic 60.000 Hz 3-band spectral & RMS telemetry extractor.
pub struct TelemetryExtractor {
    fft: Arc<dyn RealToComplex<f32>>,
    hann: [f32; FFT_SIZE],
    window_buf: [f32; FFT_SIZE],
    fft_in: Vec<f32>,
    fft_out: Vec<Complex32>,
    fft_scratch: Vec<Complex32>,
    hop_buf: Vec<f32>,
    hop_idx: usize,
    ema_rms: f32,
    ema_low: f32,
    ema_mid: f32,
    ema_high: f32,
    vad_gate: FastVadGate,
}

impl Default for TelemetryExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryExtractor {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let fft_in = fft.make_input_vec();
        let fft_out = fft.make_output_vec();
        let fft_scratch = fft.make_scratch_vec();

        let mut hann = [0.0_f32; FFT_SIZE];
        let two_pi_over_n = 2.0 * std::f32::consts::PI / (FFT_SIZE as f32);
        for (i, w) in hann.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (two_pi_over_n * (i as f32)).cos());
        }

        Self {
            fft,
            hann,
            window_buf: [0.0; FFT_SIZE],
            fft_in,
            fft_out,
            fft_scratch,
            hop_buf: Vec::with_capacity(512),
            hop_idx: 0,
            ema_rms: 0.0,
            ema_low: 0.0,
            ema_mid: 0.0,
            ema_high: 0.0,
            vad_gate: FastVadGate::new(),
        }
    }

    pub fn reset(&mut self) {
        self.window_buf.fill(0.0);
        self.hop_buf.clear();
        self.hop_idx = 0;
        self.ema_rms = 0.0;
        self.ema_low = 0.0;
        self.ema_mid = 0.0;
        self.ema_high = 0.0;
        self.vad_gate.reset();
    }

    /// Pushes 16 kHz mono samples and invokes `on_frame` for every completed 60 Hz hop.
    #[allow(clippy::too_many_arguments)]
    pub fn push_samples<F>(
        &mut self,
        samples_16khz: &[f32],
        rnnoise_vad: Option<f32>,
        rnnoise_active: bool,
        cfg: &AudioConfig,
        base_state: PipelineState,
        latency_ms: u32,
        timestamp_ms: u64,
        mut on_frame: F,
    ) where
        F: FnMut(AudioTelemetry),
    {
        self.hop_buf.extend_from_slice(samples_16khz);

        let mut offset = 0usize;
        while self.hop_buf.len() - offset >= HOP_SCHEDULE[self.hop_idx] {
            let hop_len = HOP_SCHEDULE[self.hop_idx];
            let hop = &self.hop_buf[offset..offset + hop_len];
            offset += hop_len;
            self.hop_idx = (self.hop_idx + 1) % HOP_SCHEDULE.len();

            // Shift sliding 512-sample FFT window left by `hop_len` and append new hop
            self.window_buf.copy_within(hop_len.., 0);
            self.window_buf[FFT_SIZE - hop_len..].copy_from_slice(hop);

            // Hop RMS & clipping
            let mut sum_sq = 0.0_f32;
            let mut clipped = false;
            for &s in hop {
                sum_sq += s * s;
                if s.abs() >= 0.99 {
                    clipped = true;
                }
            }
            let hop_rms = (sum_sq / (hop_len as f32)).sqrt();
            let hop_dbfs = 20.0 * (hop_rms + 1e-7).log10();
            let raw_rms = db_to_unit(hop_dbfs, -55.0, -6.0);

            // Windowed 512-pt Real FFT
            for i in 0..FFT_SIZE {
                self.fft_in[i] = self.window_buf[i] * self.hann[i];
            }
            let _ = self.fft.process_with_scratch(
                &mut self.fft_in,
                &mut self.fft_out,
                &mut self.fft_scratch,
            );

            let raw_low = self.band_energy(LOW_BINS);
            let raw_mid = self.band_energy(MID_BINS);
            let raw_high = self.band_energy(HIGH_BINS);

            self.ema_rms = ema_asymmetric(self.ema_rms, raw_rms);
            self.ema_low = ema_asymmetric(self.ema_low, raw_low);
            self.ema_mid = ema_asymmetric(self.ema_mid, raw_mid);
            self.ema_high = ema_asymmetric(self.ema_high, raw_high);

            let vad_active = self.vad_gate.update(hop_dbfs, rnnoise_vad, cfg);
            let effective_state = match base_state {
                PipelineState::Listening if vad_active => PipelineState::Speaking,
                other => other,
            };

            on_frame(AudioTelemetry {
                timestamp_ms,
                rms: self.ema_rms,
                low: self.ema_low,
                mid: self.ema_mid,
                high: self.ema_high,
                vad_active,
                clipped,
                rnnoise_active,
                state: effective_state,
                latency_ms,
            });
        }

        if offset > 0 {
            self.hop_buf.drain(..offset);
        }
    }

    #[inline]
    fn band_energy(&self, range: std::ops::RangeInclusive<usize>) -> f32 {
        let mut power_sum = 0.0_f32;
        for k in range {
            let c = self.fft_out[k];
            power_sum += c.re * c.re + c.im * c.im;
        }
        let rms = (2.0 * power_sum / HANN_COHERENT_NORM_SQ).sqrt();
        let db = 20.0 * (rms + 1e-7).log10();
        db_to_unit(db, -60.0, -6.0).powf(0.8)
    }
}
