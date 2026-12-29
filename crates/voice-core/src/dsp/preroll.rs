/// Exact 300.0 ms circular pre-roll buffer at 16,000 Hz (`4,800` samples).
///
/// Continuously stores recent mono 16 kHz audio while waiting for speech onset so
/// initial plosives and fricatives (e.g. Persian `پ`, `ت`, `ک`, `س`, `ش`) are never clipped.
pub const PREROLL_SAMPLES_16KHZ: usize = 4_800;

pub struct PreRollBuffer {
    buf: [f32; PREROLL_SAMPLES_16KHZ],
    write_idx: usize,
    filled: usize,
}

impl Default for PreRollBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl PreRollBuffer {
    pub fn new() -> Self {
        Self {
            buf: [0.0; PREROLL_SAMPLES_16KHZ],
            write_idx: 0,
            filled: 0,
        }
    }

    /// Resets the buffer state without reallocating.
    pub fn reset(&mut self) {
        self.write_idx = 0;
        self.filled = 0;
    }

    /// Number of valid pre-roll samples currently stored (`<= 4800`).
    pub fn len(&self) -> usize {
        self.filled
    }

    pub fn is_empty(&self) -> bool {
        self.filled == 0
    }

    /// Appends 16 kHz samples, overwriting the oldest samples when full.
    pub fn push_slice(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        if samples.len() >= PREROLL_SAMPLES_16KHZ {
            let tail = &samples[samples.len() - PREROLL_SAMPLES_16KHZ..];
            self.buf.copy_from_slice(tail);
            self.write_idx = 0;
            self.filled = PREROLL_SAMPLES_16KHZ;
            return;
        }

        let first_space = PREROLL_SAMPLES_16KHZ - self.write_idx;
        if samples.len() <= first_space {
            self.buf[self.write_idx..self.write_idx + samples.len()].copy_from_slice(samples);
            self.write_idx = (self.write_idx + samples.len()) % PREROLL_SAMPLES_16KHZ;
        } else {
            self.buf[self.write_idx..].copy_from_slice(&samples[..first_space]);
            let rem = samples.len() - first_space;
            self.buf[..rem].copy_from_slice(&samples[first_space..]);
            self.write_idx = rem;
        }
        self.filled = (self.filled + samples.len()).min(PREROLL_SAMPLES_16KHZ);
    }

    /// Drains all buffered samples in chronological (oldest → newest) order into `sink`,
    /// then clears the buffer so zero samples can be duplicated.
    pub fn drain_into<F: FnMut(&[f32])>(&mut self, mut sink: F) -> usize {
        let count = self.filled;
        if count == 0 {
            return 0;
        }
        if count < PREROLL_SAMPLES_16KHZ {
            let start = (self.write_idx + PREROLL_SAMPLES_16KHZ - count) % PREROLL_SAMPLES_16KHZ;
            if start < self.write_idx {
                sink(&self.buf[start..self.write_idx]);
            } else {
                sink(&self.buf[start..]);
                if self.write_idx > 0 {
                    sink(&self.buf[..self.write_idx]);
                }
            }
        } else {
            // Buffer is full: oldest sample is at `write_idx`.
            sink(&self.buf[self.write_idx..]);
            if self.write_idx > 0 {
                sink(&self.buf[..self.write_idx]);
            }
        }
        self.reset();
        count
    }
}
