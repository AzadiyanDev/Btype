use crate::error::VoiceError;
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

pub const TARGET_SAMPLE_RATE_HZ: u32 = 16_000;
pub const RNNOISE_SAMPLE_RATE_HZ: u32 = 48_000;
pub const RNNOISE_FRAME_SIZE: usize = 480;
const I16_SCALE: f32 = 32_768.0;

/// 2nd-order Butterworth High-Pass Filter (60 Hz @ 16 kHz, Q = 0.7071).
/// Removes DC offset, 50/60 Hz mains hum, and desk thumps while preserving voice fundamentals.
pub struct ButterworthHpf60 {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl ButterworthHpf60 {
    pub fn new(sample_rate_hz: f32) -> Self {
        let fc = 60.0_f64;
        let q = std::f64::consts::FRAC_1_SQRT_2; // 0.70710678
        let w0 = 2.0 * std::f64::consts::PI * fc / (sample_rate_hz as f64);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;

        let b0 = ((1.0 + cos_w0) * 0.5 / a0) as f32;
        let b1 = (-(1.0 + cos_w0) / a0) as f32;
        let b2 = ((1.0 + cos_w0) * 0.5 / a0) as f32;
        let a1 = ((-2.0 * cos_w0) / a0) as f32;
        let a2 = ((1.0 - alpha) / a0) as f32;

        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        // Transposed Direct Form II for numerical stability
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn process_in_place(&mut self, samples: &mut [f32]) {
        for s in samples.iter_mut() {
            *s = self.process_sample(*s);
        }
    }
}

struct ResamplerStage {
    resampler: SincFixedIn<f32>,
    chunk_size: usize,
    pending: Vec<f32>,
    in_buf: Vec<Vec<f32>>,
    out_buf: Vec<Vec<f32>>,
}

impl ResamplerStage {
    fn new(
        in_rate: u32,
        out_rate: u32,
        chunk_size: usize,
        f_cutoff: f32,
        oversampling_factor: usize,
    ) -> Result<Self, VoiceError> {
        let params = SincInterpolationParameters {
            sinc_len: 64,
            f_cutoff,
            interpolation: SincInterpolationType::Linear,
            oversampling_factor,
            window: WindowFunction::BlackmanHarris2,
        };
        let ratio = (out_rate as f64) / (in_rate as f64);
        let resampler = SincFixedIn::<f32>::new(ratio, 1.1, params, chunk_size, 1)
            .map_err(|e| VoiceError::DspInit(format!("rubato SincFixedIn init failed: {e}")))?;

        let in_buf = resampler.input_buffer_allocate(true);
        let out_buf = resampler.output_buffer_allocate(true);

        Ok(Self {
            resampler,
            chunk_size,
            pending: Vec::with_capacity(chunk_size * 2),
            in_buf,
            out_buf,
        })
    }

    fn reset(&mut self) {
        self.resampler.reset();
        self.pending.clear();
    }

    fn push_and_process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), VoiceError> {
        self.pending.extend_from_slice(input);
        let mut consumed = 0usize;
        while self.pending.len() - consumed >= self.chunk_size {
            self.in_buf[0].clear();
            self.in_buf[0].extend_from_slice(&self.pending[consumed..consumed + self.chunk_size]);
            consumed += self.chunk_size;

            let (_, out_frames) = self
                .resampler
                .process_into_buffer(&self.in_buf, &mut self.out_buf, None)
                .map_err(|e| VoiceError::DspInit(format!("rubato process failed: {e}")))?;
            out.extend_from_slice(&self.out_buf[0][..out_frames]);
        }
        if consumed > 0 {
            self.pending.drain(..consumed);
        }
        Ok(())
    }
}

/// Output produced by one DSP chain step (`16 kHz` clean mono samples + optional RNNoise VAD).
pub struct DspOutput<'a> {
    pub samples_16khz: &'a [f32],
    pub rnnoise_vad: Option<f32>,
    pub rnnoise_active: bool,
}

/// Order-correct real-time DSP chain converting arbitrary-rate mono `f32` audio into
/// clean 16,000 Hz mono `f32` audio:
///
/// - When `rnnoise_enabled && sr_in >= 24_000`:
///   `sr_in -> 48 kHz (SincFixedIn / passthrough)` -> `RNNoise @ 48 kHz (x32768 scaled, 480-sample frames)`
///   -> `SincFixedIn 3:1 anti-aliased decimation -> 16 kHz` -> `60 Hz Butterworth HPF`.
/// - Otherwise (`!rnnoise_enabled || sr_in < 24_000`):
///   `sr_in -> 16 kHz (SincFixedIn / passthrough)` -> `60 Hz Butterworth HPF`.
pub struct DspChain {
    input_rate_hz: u32,
    rnnoise_active: bool,
    stage_to_48k: Option<ResamplerStage>,
    stage_to_16k: Option<ResamplerStage>,
    #[cfg(feature = "rnnoise")]
    denoise: Option<Box<nnnoiseless::DenoiseState<'static>>>,
    rnnoise_fifo: Vec<f32>,
    rnnoise_in: [f32; RNNOISE_FRAME_SIZE],
    rnnoise_out: [f32; RNNOISE_FRAME_SIZE],
    scratch_48k: Vec<f32>,
    scratch_denoised_48k: Vec<f32>,
    out_16k: Vec<f32>,
    hpf: ButterworthHpf60,
}

impl DspChain {
    pub fn new(input_rate_hz: u32, rnnoise_enabled: bool) -> Result<Self, VoiceError> {
        if input_rate_hz == 0 {
            return Err(VoiceError::InvalidConfig(
                "input sample rate must be > 0".into(),
            ));
        }

        #[cfg(feature = "rnnoise")]
        let rnnoise_active = rnnoise_enabled && input_rate_hz >= 24_000;
        #[cfg(not(feature = "rnnoise"))]
        let rnnoise_active = {
            let _ = rnnoise_enabled;
            false
        };

        let (stage_to_48k, stage_to_16k) = if rnnoise_active {
            let to_48k = if input_rate_hz == RNNOISE_SAMPLE_RATE_HZ {
                None
            } else {
                let chunk = ((input_rate_hz / 100) as usize).max(64);
                Some(ResamplerStage::new(
                    input_rate_hz,
                    RNNOISE_SAMPLE_RATE_HZ,
                    chunk,
                    0.92,
                    128,
                )?)
            };
            // Exact 3:1 anti-aliased decimation locked to RNNoise's 480-sample frame size
            let to_16k = Some(ResamplerStage::new(
                RNNOISE_SAMPLE_RATE_HZ,
                TARGET_SAMPLE_RATE_HZ,
                RNNOISE_FRAME_SIZE,
                0.90,
                64,
            )?);
            (to_48k, to_16k)
        } else if input_rate_hz == TARGET_SAMPLE_RATE_HZ {
            (None, None)
        } else {
            let chunk = ((input_rate_hz / 100) as usize).max(64);
            let to_16k = Some(ResamplerStage::new(
                input_rate_hz,
                TARGET_SAMPLE_RATE_HZ,
                chunk,
                0.90,
                128,
            )?);
            (None, to_16k)
        };

        #[cfg(feature = "rnnoise")]
        let denoise = if rnnoise_active {
            let mut state = nnnoiseless::DenoiseState::new();
            // 1-frame zero-padded warm-up suppresses frame-0 MDCT overlap-add transient pop.
            let zeros = [0.0_f32; RNNOISE_FRAME_SIZE];
            let mut discard = [0.0_f32; RNNOISE_FRAME_SIZE];
            let _ = state.process_frame(&mut discard, &zeros);
            Some(state)
        } else {
            None
        };

        Ok(Self {
            input_rate_hz,
            rnnoise_active,
            stage_to_48k,
            stage_to_16k,
            #[cfg(feature = "rnnoise")]
            denoise,
            rnnoise_fifo: Vec::with_capacity(RNNOISE_FRAME_SIZE * 4),
            rnnoise_in: [0.0; RNNOISE_FRAME_SIZE],
            rnnoise_out: [0.0; RNNOISE_FRAME_SIZE],
            scratch_48k: Vec::with_capacity(RNNOISE_FRAME_SIZE * 4),
            scratch_denoised_48k: Vec::with_capacity(RNNOISE_FRAME_SIZE * 4),
            out_16k: Vec::with_capacity(2048),
            hpf: ButterworthHpf60::new(TARGET_SAMPLE_RATE_HZ as f32),
        })
    }

    pub fn input_rate_hz(&self) -> u32 {
        self.input_rate_hz
    }

    pub fn rnnoise_active(&self) -> bool {
        self.rnnoise_active
    }

    /// Resets all filter, resampler, and RNNoise internal state on session boundaries.
    pub fn reset(&mut self) {
        if let Some(s) = &mut self.stage_to_48k {
            s.reset();
        }
        if let Some(s) = &mut self.stage_to_16k {
            s.reset();
        }
        #[cfg(feature = "rnnoise")]
        if self.rnnoise_active {
            let mut state = nnnoiseless::DenoiseState::new();
            let zeros = [0.0_f32; RNNOISE_FRAME_SIZE];
            let mut discard = [0.0_f32; RNNOISE_FRAME_SIZE];
            let _ = state.process_frame(&mut discard, &zeros);
            self.denoise = Some(state);
        }
        self.rnnoise_fifo.clear();
        self.scratch_48k.clear();
        self.scratch_denoised_48k.clear();
        self.out_16k.clear();
        self.hpf.reset();
    }

    /// Processes a chunk of mono `f32` samples in `[-1.0, 1.0]` at `input_rate_hz`.
    pub fn process(&mut self, input: &[f32]) -> Result<DspOutput<'_>, VoiceError> {
        self.out_16k.clear();
        let mut rnnoise_vad: Option<f32> = None;

        if self.rnnoise_active {
            self.scratch_48k.clear();
            if let Some(stage_a) = &mut self.stage_to_48k {
                stage_a.push_and_process(input, &mut self.scratch_48k)?;
            } else {
                self.scratch_48k.extend_from_slice(input);
            }

            self.rnnoise_fifo.extend_from_slice(&self.scratch_48k);
            self.scratch_denoised_48k.clear();

            #[cfg(feature = "rnnoise")]
            if let Some(denoise) = &mut self.denoise {
                let mut consumed = 0usize;
                let mut vad_max = 0.0_f32;
                let mut ran_any = false;

                while self.rnnoise_fifo.len() - consumed >= RNNOISE_FRAME_SIZE {
                    for i in 0..RNNOISE_FRAME_SIZE {
                        let scaled = (self.rnnoise_fifo[consumed + i] * I16_SCALE)
                            .clamp(-32_768.0, 32_767.0);
                        self.rnnoise_in[i] = scaled;
                    }
                    consumed += RNNOISE_FRAME_SIZE;

                    let vad = denoise.process_frame(&mut self.rnnoise_out, &self.rnnoise_in);
                    vad_max = vad_max.max(vad);
                    ran_any = true;

                    for &y in &self.rnnoise_out {
                        self.scratch_denoised_48k
                            .push((y / I16_SCALE).clamp(-1.0, 1.0));
                    }
                }
                if consumed > 0 {
                    self.rnnoise_fifo.drain(..consumed);
                }
                if ran_any {
                    rnnoise_vad = Some(vad_max);
                }
            }

            if !self.scratch_denoised_48k.is_empty() {
                if let Some(stage_c) = &mut self.stage_to_16k {
                    stage_c.push_and_process(&self.scratch_denoised_48k, &mut self.out_16k)?;
                }
            }
        } else if let Some(stage_c) = &mut self.stage_to_16k {
            stage_c.push_and_process(input, &mut self.out_16k)?;
        } else {
            self.out_16k.extend_from_slice(input);
        }

        self.hpf.process_in_place(&mut self.out_16k);

        Ok(DspOutput {
            samples_16khz: &self.out_16k,
            rnnoise_vad,
            rnnoise_active: self.rnnoise_active,
        })
    }
}
