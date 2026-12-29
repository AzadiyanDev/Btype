#[cfg(feature = "cpal-capture")]
pub mod capture;

use crate::error::VoiceError;
use crate::types::AudioDeviceInfo;

/// Computes power-of-two Ring Buffer #1 capacity (`500–1024 ms`, min `16_384` samples).
pub fn capture_ring_capacity(sample_rate_hz: u32) -> usize {
    let half_sec = (sample_rate_hz as usize / 2).max(1);
    half_sec.next_power_of_two().max(16_384)
}

/// Lists available OS microphone input devices (`cpal-capture` feature).
pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, VoiceError> {
    #[cfg(feature = "cpal-capture")]
    {
        capture::list_input_devices()
    }
    #[cfg(not(feature = "cpal-capture"))]
    {
        Ok(Vec::new())
    }
}
