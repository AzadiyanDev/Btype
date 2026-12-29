pub mod mock;
pub mod stabilizer;
#[cfg(feature = "tinyasr-engine")]
pub mod tinyasr_engine;

use crate::error::SttError;
use crate::types::{EngineCapabilities, RawSttEvent, SessionConfig};

/// Pluggable speech-to-text backend abstraction.
///
/// `SttEngine` is `Send + Sync` so a single loaded model container (e.g., `tinyasr::Models`)
/// can be held in `Arc<dyn SttEngine>` across threads while creating lifetime-borrowed
/// per-utterance sessions on Thread 3 with zero `unsafe` code.
pub trait SttEngine: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> EngineCapabilities;

    /// Creates a recognition session bound to `&self` for the duration of one recording.
    fn create_session<'a>(
        &'a self,
        config: &SessionConfig,
    ) -> Result<Box<dyn SttSession + 'a>, SttError>;
}

/// Active streaming or chunked recognition session running on Thread 3 (`stt-worker`).
///
/// Intentionally does not require `Send` so engines with thread-local closures (such as
/// `tinyasr::Session<'m>`) integrate directly with zero `unsafe`.
pub trait SttSession {
    fn push_audio(&mut self, samples_16khz: &[f32]) -> Result<Vec<RawSttEvent>, SttError>;
    fn finish(&mut self) -> Result<Vec<RawSttEvent>, SttError>;
}

pub use mock::MockSttEngine;
pub use stabilizer::{SlidingWindowStabilizer, StreamingStabilizer};
#[cfg(feature = "tinyasr-engine")]
pub use tinyasr_engine::{inspect_tzf_header, TinyAsrEngine, TinyAsrLoadConfig, TzfHeaderInfo};
