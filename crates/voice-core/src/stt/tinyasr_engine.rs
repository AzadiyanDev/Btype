use crate::error::SttError;
use crate::stt::{SttEngine, SttSession};
use crate::types::{EngineCapabilities, RawSttEvent, SessionConfig, SttWord};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const GZIP_MAGIC: [u8; 2] = [0x1F, 0x8B];
const TZF_MAGIC_PREFIX: &[u8; 3] = b"TZF";
const EOU_HEAD_TENSOR_NAME: &[u8] = b"eou_head.e.0.weight";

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
    has_eou: bool,
}

impl TinyAsrEngine {
    /// Loads a `.tzf` or `.tzf.gz` TinyASR pack alongside `silero_vad.onnx` (or `.onnx.gz`).
    pub fn load(cfg: &TinyAsrLoadConfig) -> Result<Self, SttError> {
        if !cfg.vad_path.exists() {
            return Err(SttError::MissingVadModel(
                cfg.vad_path.display().to_string(),
            ));
        }

        // Scoped load so raw `.tzf` and `.onnx` byte buffers are freed immediately after
        // `tinyasr::Models::load`, minimizing peak startup RAM.
        let (mut models, header, has_eou) = {
            let asr_bytes = load_or_decompress_cached(&cfg.model_path, cfg.cache_dir.as_deref())?;
            let header = inspect_tzf_header(&asr_bytes)?;
            let has_eou = has_eou_head_tensor(&asr_bytes);

            let vad_raw = fs::read(&cfg.vad_path)?;
            let models = if is_gzip(&vad_raw) {
                let vad_bytes = maybe_gunzip(&vad_raw)?;
                drop(vad_raw);
                tinyasr::Models::load(tinyasr::Files {
                    asr: &asr_bytes,
                    vad: &vad_bytes,
                })
            } else {
                tinyasr::Models::load(tinyasr::Files {
                    asr: &asr_bytes,
                    vad: &vad_raw,
                })
            }
            .map_err(|e| SttError::InitFailed(format!("tinyasr::Models::load failed: {e}")))?;

            (models, header, has_eou)
        };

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

        // Pre-warm the `tinyasr` worker pool with a tiny 40 ms silent frame so the first real
        // utterance experiences zero worker-thread spawn jitter.
        {
            let warmup_lang = supported_languages
                .first()
                .map(String::as_str)
                .unwrap_or("fa");
            let warmup_opts = tinyasr::Options {
                start_lang: warmup_lang.to_string(),
                beam: 1,
                ..Default::default()
            };
            let mut warmup = tinyasr::Session::new(&models, &[warmup_lang], warmup_opts);
            let silence = [0.0_f32; 640];
            let _ = warmup.push(&silence);
            let _ = warmup.finish();
        }

        Ok(Self {
            models,
            supported_languages,
            header,
            has_eou,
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
            emits_eou: self.has_eou,
            emits_replace: false,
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
        // Default live streaming to fast greedy (`beam = 1`) unless caller explicitly overrides.
        opts.beam = if config.beam_width > 0 {
            config.beam_width
        } else {
            1
        };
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

/// Transparently loads a raw `.tzf` or gzipped `.tzf.gz`, caching the decompressed bytes by SHA-256
/// with a lightweight `.meta` (`size:mtime_secs:hash`) sidecar so warm startups skip re-reading and
/// hashing the compressed archive.
fn load_or_decompress_cached(path: &Path, cache_dir: Option<&Path>) -> Result<Vec<u8>, SttError> {
    let file_stat = fs::metadata(path).ok().map(|m| {
        let size = m.len();
        let mtime_secs = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (size, mtime_secs)
    });

    let meta_path = cache_dir.map(|dir| {
        let path_hash = format!("{:x}", Sha256::digest(path.to_string_lossy().as_bytes()));
        dir.join(format!("{}.meta", &path_hash[..16]))
    });

    // Fast path: verify `size:mtime_secs` sidecar -> load cached `.tzf` without hashing `.tzf.gz`.
    if let (Some(dir), Some(mpath), Some((size, mtime_secs))) =
        (cache_dir, meta_path.as_ref(), file_stat)
    {
        if let Ok(meta_str) = fs::read_to_string(mpath) {
            let mut parts = meta_str.trim().splitn(3, ':');
            if let (Some(s_str), Some(mt_str), Some(hash_hex)) =
                (parts.next(), parts.next(), parts.next())
            {
                if s_str.parse::<u64>().ok() == Some(size)
                    && mt_str.parse::<u64>().ok() == Some(mtime_secs)
                    && !hash_hex.is_empty()
                {
                    let cached_path = dir.join(format!("{hash_hex}.tzf"));
                    if let Ok(bytes) = fs::read(&cached_path) {
                        if bytes.len() >= 4 && &bytes[..3] == TZF_MAGIC_PREFIX {
                            return Ok(bytes);
                        }
                    }
                }
            }
        }
    }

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
                    drop(raw);
                    write_meta_sidecar(meta_path.as_deref(), file_stat, &hash_hex);
                    return Ok(bytes);
                }
            }
        }
        let decompressed = maybe_gunzip(&raw)?;
        drop(raw);
        if fs::create_dir_all(dir).is_ok() {
            let tmp_path = dir.join(format!("{hash_hex}.tzf.tmp"));
            if fs::write(&tmp_path, &decompressed).is_ok() {
                let _ = fs::rename(&tmp_path, &cached_path);
            }
            write_meta_sidecar(meta_path.as_deref(), file_stat, &hash_hex);
        }
        return Ok(decompressed);
    }

    maybe_gunzip(&raw)
}

fn write_meta_sidecar(meta_path: Option<&Path>, stat: Option<(u64, u64)>, hash_hex: &str) {
    let (Some(mpath), Some((size, mtime_secs))) = (meta_path, stat) else {
        return;
    };
    let tmp = mpath.with_extension("meta.tmp");
    let content = format!("{size}:{mtime_secs}:{hash_hex}\n");
    if fs::write(&tmp, content).is_ok() {
        let _ = fs::rename(&tmp, mpath);
    }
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

/// Walks the TZF tensor directory (zero-copy) to truthfully detect whether the model ships an
/// end-of-turn head (`eou_head.e.0.weight`), matching `tinyasr::model::Head::load`.
fn has_eou_head_tensor(bytes: &[u8]) -> bool {
    scan_eou_head_tensor(bytes).unwrap_or(false)
}

fn scan_eou_head_tensor(bytes: &[u8]) -> Option<bool> {
    struct SliceRd<'a> {
        b: &'a [u8],
        p: usize,
    }
    impl<'a> SliceRd<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let end = self.p.checked_add(n)?;
            let s = self.b.get(self.p..end)?;
            self.p = end;
            Some(s)
        }
        fn skip(&mut self, n: usize) -> Option<()> {
            let end = self.p.checked_add(n)?;
            if end > self.b.len() {
                return None;
            }
            self.p = end;
            Some(())
        }
        fn align4(&mut self) {
            self.p = self.p.saturating_add((4 - self.p % 4) % 4);
        }
        fn u8(&mut self) -> Option<u8> {
            Some(self.take(1)?[0])
        }
        fn u16(&mut self) -> Option<usize> {
            let s = self.take(2)?;
            Some(u16::from_le_bytes([s[0], s[1]]) as usize)
        }
        fn u32(&mut self) -> Option<usize> {
            let s = self.take(4)?;
            Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
        }
    }

    let mut r = SliceRd { b: bytes, p: 0 };
    let (v2, v3) = match r.take(4)? {
        b"TZF1" => (false, false),
        b"TZF2" => (true, false),
        b"TZF3" | b"TZF4" | b"TZF5" | b"TZF6" | b"TZF7" => (true, true),
        _ => return Some(false),
    };

    let n_int = r.u32()?;
    for _ in 0..n_int {
        let klen = r.u16()?;
        r.skip(klen)?;
        r.skip(4)?;
    }
    if v3 {
        let n_str = r.u32()?;
        for _ in 0..n_str {
            let klen = r.u16()?;
            r.skip(klen)?;
            let vlen = r.u16()?;
            r.skip(vlen)?;
        }
    }

    let n_tensors = r.u32()?;
    for _ in 0..n_tensors {
        let klen = r.u16()?;
        let name = r.take(klen)?;
        if name == EOU_HEAD_TENSOR_NAME {
            return Some(true);
        }
        let integer = v2 && r.u8()? == 1;
        let nd = r.u8()? as usize;
        let mut first_dim = 0usize;
        let mut total_elems = 1usize;
        for di in 0..nd {
            let d = r.u32()?;
            if di == 0 {
                first_dim = d;
            }
            total_elems = total_elems.checked_mul(d)?;
        }

        if !integer {
            r.align4();
            let byte_len = total_elems.checked_mul(4)?;
            r.skip(byte_len)?;
            continue;
        }

        let bits = r.u8()?;
        let group = r.u32()?;
        let st = r.u8()?;
        if nd == 0 || first_dim == 0 || total_elems == 0 || group == 0 {
            return Some(false);
        }
        r.align4();
        let row = (total_elems / first_dim)
            .div_ceil(group)
            .checked_mul(group)?;
        let total = first_dim.checked_mul(row)?;
        let raw_len = match bits {
            8 => total,
            4 => total.div_ceil(2),
            _ => return Some(false),
        };
        r.skip(raw_len)?;
        r.align4();
        let ns = total / group;
        let scale_bytes = if st == 1 {
            ns.checked_mul(2)?
        } else {
            ns.checked_mul(4)?
        };
        r.skip(scale_bytes)?;
    }

    Some(false)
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
