use crate::error::SttError;
use crate::stt::{SttEngine, SttSession};
use crate::types::{EngineCapabilities, RawSttEvent, SessionConfig, SttWord};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

const GZIP_MAGIC: [u8; 2] = [0x1F, 0x8B];
const TZF_MAGIC_PREFIX: &[u8; 3] = b"TZF";

/// Parsed metadata from a `TZF7` (or `TZF*`) TinyASR binary header.
#[derive(Debug, Clone)]
pub struct TzfHeaderInfo {
    pub magic: String,
    pub arch: String,
    pub languages: Vec<String>,
    pub int_params: HashMap<String, i32>,
    pub tensor_count: u32,
}

/// Configuration for loading a `TinyAsrEngine` from disk (`.tzf` or `.tzf.gz` + `silero_vad.onnx`).
#[derive(Debug, Clone)]
pub struct TinyAsrLoadConfig {
    pub model_path: PathBuf,
    pub vad_path: PathBuf,
    /// Optional cache directory for decompressed `.tzf` files (`$APP_CACHE/models/`).
    pub cache_dir: Option<PathBuf>,
    /// Inference thread count (`0` = automatic `(physical_cores / 2).clamp(1, 4)`).
    pub threads: usize,
}

/// Pure-Rust Telegram `TinyASR` (`TZF7` INT4 Zapformer + built-in Silero VAD) STT backend.
pub struct TinyAsrEngine {
    models: tinyasr::Models,
    supported_languages: Vec<String>,
    header: TzfHeaderInfo,
}

impl TinyAsrEngine {
    /// Loads a `.tzf` or `.tzf.gz` TinyASR pack alongside `silero_vad.onnx` (or `.onnx.gz`).
    pub fn load(cfg: &TinyAsrLoadConfig) -> Result<Self, SttError> {
        if !cfg.vad_path.exists() {
            return Err(SttError::MissingVadModel(
                cfg.vad_path.display().to_string(),
            ));
        }

        let asr_bytes = load_or_decompress_cached(&cfg.model_path, cfg.cache_dir.as_deref())?;
        let header = inspect_tzf_header(&asr_bytes)?;

        let vad_raw = fs::read(&cfg.vad_path)?;
        let vad_bytes = maybe_gunzip(&vad_raw)?;

        let mut models = tinyasr::Models::load(tinyasr::Files {
            asr: &asr_bytes,
            vad: &vad_bytes,
        })
        .map_err(|e| SttError::InitFailed(format!("tinyasr::Models::load failed: {e}")))?;

        let threads = if cfg.threads == 0 {
            let cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4);
            (cores / 2).clamp(1, 4)
        } else {
            cfg.threads.clamp(1, 8)
        };
        models.set_threads(threads);

        let supported_languages = if header.languages.is_empty() {
            vec!["fa".to_string()]
        } else {
            header.languages.clone()
        };

        Ok(Self {
            models,
            supported_languages,
            header,
        })
    }

    pub fn header(&self) -> &TzfHeaderInfo {
        &self.header
    }
}

impl SttEngine for TinyAsrEngine {
    fn id(&self) -> &'static str {
        "tinyasr"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            native_streaming: true,
            built_in_vad: true,
            emits_eou: true,
            emits_replace: true,
            required_sample_rate_hz: tinyasr::SAMPLE_RATE,
            supported_languages: self.supported_languages.clone(),
        }
    }

    fn create_session<'a>(
        &'a self,
        config: &SessionConfig,
    ) -> Result<Box<dyn SttSession + 'a>, SttError> {
        let lang_refs: Vec<&str> = if config.languages.is_empty()
            || config
                .languages
                .iter()
                .any(|l| l.eq_ignore_ascii_case("auto"))
        {
            self.supported_languages
                .iter()
                .map(String::as_str)
                .collect()
        } else {
            config.languages.iter().map(String::as_str).collect()
        };

        let mut opts = tinyasr::Options::default();
        if let Some(first) = lang_refs.first() {
            opts.start_lang = (*first).to_string();
        }
        if config.beam_width > 0 {
            opts.beam = config.beam_width;
        }
        opts.low_cpu = config.low_cpu;

        let session = tinyasr::Session::new(&self.models, &lang_refs, opts);
        Ok(Box::new(TinyAsrSession { session }))
    }
}

struct TinyAsrSession<'m> {
    session: tinyasr::Session<'m>,
}

impl<'m> SttSession for TinyAsrSession<'m> {
    fn push_audio(&mut self, samples_16khz: &[f32]) -> Result<Vec<RawSttEvent>, SttError> {
        let events = self.session.push(samples_16khz);
        Ok(events.into_iter().map(map_tinyasr_event).collect())
    }

    fn finish(&mut self) -> Result<Vec<RawSttEvent>, SttError> {
        let events = self.session.finish();
        Ok(events.into_iter().map(map_tinyasr_event).collect())
    }
}

fn map_tinyasr_word(w: tinyasr::Word) -> SttWord {
    SttWord {
        text: w.text,
        start_ms: (w.start.max(0.0) * 1000.0).round() as u32,
        end_ms: (w.end.max(0.0) * 1000.0).round() as u32,
        confidence: None,
        join: w.join,
    }
}

fn map_tinyasr_event(ev: tinyasr::Event) -> RawSttEvent {
    match ev {
        tinyasr::Event::Partial { open, tail } => RawSttEvent::Partial {
            open: open.into_iter().map(map_tinyasr_word).collect(),
            tail: tail.into_iter().map(map_tinyasr_word).collect(),
        },
        tinyasr::Event::Commit(words) => {
            RawSttEvent::Commit(words.into_iter().map(map_tinyasr_word).collect())
        }
        tinyasr::Event::Replace(words) => {
            RawSttEvent::Replace(words.into_iter().map(map_tinyasr_word).collect())
        }
        tinyasr::Event::Language(code) => RawSttEvent::LanguageDetected(code),
        tinyasr::Event::Eou { at, p } => RawSttEvent::EndOfUtterance {
            at_ms: (at.max(0.0) * 1000.0).round() as u32,
            probability: p,
        },
    }
}

/// Transparently loads a raw `.tzf` or gzipped `.tzf.gz`, caching the decompressed bytes by SHA-256.
fn load_or_decompress_cached(path: &Path, cache_dir: Option<&Path>) -> Result<Vec<u8>, SttError> {
    let raw = fs::read(path)?;
    if !is_gzip(&raw) {
        return Ok(raw);
    }

    let hash_hex = format!("{:x}", Sha256::digest(&raw));
    if let Some(dir) = cache_dir {
        let cached_path = dir.join(format!("{hash_hex}.tzf"));
        if cached_path.exists() {
            if let Ok(bytes) = fs::read(&cached_path) {
                if bytes.len() >= 4 && &bytes[..3] == TZF_MAGIC_PREFIX {
                    return Ok(bytes);
                }
            }
        }
        let decompressed = maybe_gunzip(&raw)?;
        if fs::create_dir_all(dir).is_ok() {
            let tmp_path = dir.join(format!("{hash_hex}.tzf.tmp"));
            if fs::write(&tmp_path, &decompressed).is_ok() {
                let _ = fs::rename(&tmp_path, &cached_path);
            }
        }
        return Ok(decompressed);
    }

    maybe_gunzip(&raw)
}

fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == GZIP_MAGIC[0] && bytes[1] == GZIP_MAGIC[1]
}

/// Hard cap on decompressed `.tzf.gz` / `.onnx.gz` bytes (512 MiB decompression-bomb guard).
const MAX_DECOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;

fn maybe_gunzip(bytes: &[u8]) -> Result<Vec<u8>, SttError> {
    if !is_gzip(bytes) {
        return Ok(bytes.to_vec());
    }
    let decoder = GzDecoder::new(Cursor::new(bytes));
    let mut limited = decoder.take(MAX_DECOMPRESSED_BYTES + 1);
    let mut out = Vec::with_capacity((bytes.len() * 2).min(64 * 1024 * 1024));
    limited.read_to_end(&mut out)?;
    if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
        return Err(SttError::InvalidModelFormat(
            "compressed model exceeds 512 MiB safety limit".into(),
        ));
    }
    Ok(out)
}

/// Parses and validates a TinyASR `TZF*` binary header (e.g., `TZF7` `zapformer`).
pub fn inspect_tzf_header(bytes: &[u8]) -> Result<TzfHeaderInfo, SttError> {
    if bytes.len() < 8 || &bytes[..3] != TZF_MAGIC_PREFIX {
        return Err(SttError::InvalidModelFormat(
            "missing TZF magic header (expected TZF1..TZF7)".into(),
        ));
    }

    let mut cur = Cursor::new(bytes);
    let mut magic_buf = [0u8; 4];
    cur.read_exact(&mut magic_buf)?;
    let magic = String::from_utf8_lossy(&magic_buf).to_string();

    let n_int_kv = read_u32(&mut cur)?;
    if n_int_kv > 2048 {
        return Err(SttError::InvalidModelFormat(
            "unreasonable int KV count".into(),
        ));
    }

    let mut int_params = HashMap::with_capacity(n_int_kv as usize);
    for _ in 0..n_int_kv {
        let klen = read_u16(&mut cur)? as usize;
        let key = read_utf8(&mut cur, klen)?;
        let val = read_i32(&mut cur)?;
        int_params.insert(key, val);
    }

    let n_str_kv = read_u32(&mut cur)?;
    if n_str_kv > 2048 {
        return Err(SttError::InvalidModelFormat(
            "unreasonable str KV count".into(),
        ));
    }

    let mut arch = "zipformer".to_string();
    let mut languages = Vec::new();
    for _ in 0..n_str_kv {
        let klen = read_u16(&mut cur)? as usize;
        let key = read_utf8(&mut cur, klen)?;
        let vlen = read_u16(&mut cur)? as usize;
        let val = read_utf8(&mut cur, vlen)?;
        if key == "arch" {
            arch = val;
        } else if key
            .strip_prefix("lang.")
            .is_some_and(|rest| !rest.is_empty() && !rest.contains('.'))
        {
            languages.push(val);
        }
    }

    let tensor_count = read_u32(&mut cur)?;

    Ok(TzfHeaderInfo {
        magic,
        arch,
        languages,
        int_params,
        tensor_count,
    })
}

fn read_u16(cur: &mut Cursor<&[u8]>) -> Result<u16, SttError> {
    let mut b = [0u8; 2];
    cur.read_exact(&mut b)?;
    Ok(u16::from_le_bytes(b))
}

fn read_u32(cur: &mut Cursor<&[u8]>) -> Result<u32, SttError> {
    let mut b = [0u8; 4];
    cur.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_i32(cur: &mut Cursor<&[u8]>) -> Result<i32, SttError> {
    let mut b = [0u8; 4];
    cur.read_exact(&mut b)?;
    Ok(i32::from_le_bytes(b))
}

fn read_utf8(cur: &mut Cursor<&[u8]>, len: usize) -> Result<String, SttError> {
    let mut buf = vec![0u8; len];
    cur.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}
