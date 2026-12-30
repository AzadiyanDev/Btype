use crate::error::AppError;
use flate2::read::GzDecoder;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use voice_core::{
    inspect_tzf_header, MockSttEngine, ModelInfo, SttEngine, TinyAsrEngine, TinyAsrLoadConfig,
    TzfHeaderInfo,
};

pub const MOCK_MODEL_ID: &str = "mock-streaming";
pub const FA_MODEL_ID: &str = "tinyasr-fa-tzf7";
pub const EN_FA_MODEL_ID: &str = "tinyasr-en-fa-tzf7";
const GZIP_MAGIC: [u8; 2] = [0x1F, 0x8B];
const HEADER_PEEK_BYTES: usize = 64 * 1024;

/// Manages local & bundled `.tzf`/`.tzf.gz` + `silero_vad.onnx[.gz]` discovery and automatic
/// Persian (`fa`), English (`en`), and bilingual (`auto`) model routing.
pub struct ModelManager {
    models_dir: PathBuf,
    search_dirs: Vec<PathBuf>,
    cache_dir: PathBuf,
    active_model_id: String,
    active_backend: String,
    active_ram_mb: u32,
    cached_models: Mutex<Option<Vec<ModelInfo>>>,
}

impl ModelManager {
    pub fn default_models_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("btype")
            .join("models")
    }

    pub fn legacy_vtot_models_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vtot")
            .join("models")
    }

    pub fn default_cache_dir() -> PathBuf {
        dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("btype")
            .join("models")
    }

    pub fn new(models_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self::with_search_dirs(models_dir, Vec::new(), cache_dir)
    }

    pub fn with_search_dirs(
        models_dir: PathBuf,
        extra_search_dirs: Vec<PathBuf>,
        cache_dir: PathBuf,
    ) -> Self {
        let mut search_dirs = Vec::with_capacity(extra_search_dirs.len() + 1);
        search_dirs.push(models_dir.clone());
        for dir in extra_search_dirs {
            if !search_dirs.contains(&dir) {
                search_dirs.push(dir);
            }
        }
        Self {
            models_dir,
            search_dirs,
            cache_dir,
            active_model_id: MOCK_MODEL_ID.to_string(),
            active_backend: "mock".to_string(),
            active_ram_mb: 1,
            cached_models: Mutex::new(None),
        }
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    pub fn active_model_id(&self) -> &str {
        &self.active_model_id
    }

    pub fn active_backend(&self) -> &str {
        &self.active_backend
    }

    pub fn active_ram_mb(&self) -> u32 {
        self.active_ram_mb
    }

    pub fn vad_path(&self) -> PathBuf {
        for dir in &self.search_dirs {
            let plain = dir.join("silero_vad.onnx");
            if plain.exists() {
                return plain;
            }
            let gz = dir.join("silero_vad.onnx.gz");
            if gz.exists() {
                return gz;
            }
        }
        self.models_dir.join("silero_vad.onnx.gz")
    }

    pub fn vad_present(&self) -> bool {
        self.vad_path().exists()
    }

    /// Clears the cached model inventory so the next `list_models()` rescans disk packs.
    pub fn invalidate_cache(&self) {
        if let Ok(mut guard) = self.cached_models.lock() {
            *guard = None;
        }
    }

    /// Forces a fresh filesystem scan of installed & bundled TinyASR model packs.
    pub fn refresh_models(&self) -> Vec<ModelInfo> {
        self.invalidate_cache();
        self.list_models()
    }

    /// Discovers installed & bundled TinyASR model packs across all search dirs plus the mock engine.
    /// Results are cached in memory until invalidated on load/unload/import or explicit refresh.
    pub fn list_models(&self) -> Vec<ModelInfo> {
        if let Ok(guard) = self.cached_models.lock() {
            if let Some(cached) = guard.as_ref() {
                return cached.clone();
            }
        }

        let mut models = Vec::new();
        let mut seen_ids = HashSet::new();

        for dir in &self.search_dirs {
            if let Ok(entries) = fs::read_dir(dir) {
                let mut paths: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| is_tzf_filename(p))
                    .collect();
                paths.sort();

                for path in paths {
                    let id = canonical_model_id(&path);
                    if seen_ids.insert(id) {
                        if let Some(info) = self.inspect_pack_info(&path) {
                            models.push(info);
                        }
                    }
                }
            }
        }

        models.push(self.mock_model_info());
        if let Ok(mut guard) = self.cached_models.lock() {
            *guard = Some(models.clone());
        }
        models
    }

    /// Selects the optimal bundled/installed model ID for the user's chosen dictation language:
    /// - `"fa"` -> dedicated Persian `fa.tzf.gz` (5.5 WER), falling back to bilingual `en-fa.tzf.gz`
    /// - `"en"` / `"auto"` -> bilingual `en-fa.tzf.gz` (English + Persian), or any English pack
    pub fn select_model_id_for_language(&self, language_mode: &str) -> String {
        let mode = language_mode.trim().to_ascii_lowercase();
        let installed = self.list_models();
        let has = |id: &str| installed.iter().any(|m| m.id == id);

        match mode.as_str() {
            "en" => {
                if has(EN_FA_MODEL_ID) {
                    return EN_FA_MODEL_ID.to_string();
                }
                if let Some(en_pack) = installed
                    .iter()
                    .find(|m| m.backend == "tinyasr" && m.languages.iter().any(|l| l == "en"))
                {
                    return en_pack.id.clone();
                }
                if has(FA_MODEL_ID) {
                    return FA_MODEL_ID.to_string();
                }
                MOCK_MODEL_ID.to_string()
            }
            "auto" | "" => {
                if has(EN_FA_MODEL_ID) {
                    return EN_FA_MODEL_ID.to_string();
                }
                if let Some(bilingual) = installed.iter().find(|m| {
                    m.backend == "tinyasr"
                        && m.languages.iter().any(|l| l == "fa")
                        && m.languages.iter().any(|l| l == "en")
                }) {
                    return bilingual.id.clone();
                }
                if has(FA_MODEL_ID) {
                    return FA_MODEL_ID.to_string();
                }
                installed
                    .iter()
                    .find(|m| m.backend == "tinyasr")
                    .map(|m| m.id.clone())
                    .unwrap_or_else(|| MOCK_MODEL_ID.to_string())
            }
            _ => {
                // Dedicated Persian (`fa`) prefers pure `fa.tzf.gz` for highest Persian accuracy.
                if has(FA_MODEL_ID) {
                    return FA_MODEL_ID.to_string();
                }
                if has(EN_FA_MODEL_ID) {
                    return EN_FA_MODEL_ID.to_string();
                }
                installed
                    .iter()
                    .find(|m| m.backend == "tinyasr")
                    .map(|m| m.id.clone())
                    .unwrap_or_else(|| MOCK_MODEL_ID.to_string())
            }
        }
    }

    /// Loads the optimal engine automatically for `language_mode` (`"fa"`, `"en"`, or `"auto"`).
    pub fn load_engine_for_language(
        &mut self,
        language_mode: &str,
        threads: usize,
    ) -> Arc<dyn SttEngine> {
        let target_id = self.select_model_id_for_language(language_mode);
        self.load_startup_engine(&target_id, threads)
    }

    /// Attempts to auto-load `preferred_model_id` (falling back seamlessly to `MockSttEngine`).
    pub fn load_startup_engine(
        &mut self,
        preferred_model_id: &str,
        threads: usize,
    ) -> Arc<dyn SttEngine> {
        if preferred_model_id != MOCK_MODEL_ID {
            if let Ok((engine, _)) = self.load_model(preferred_model_id, threads) {
                return engine;
            }
            for fallback in [EN_FA_MODEL_ID, FA_MODEL_ID] {
                if preferred_model_id != fallback {
                    if let Ok((engine, _)) = self.load_model(fallback, threads) {
                        return engine;
                    }
                }
            }
        }
        self.active_model_id = MOCK_MODEL_ID.to_string();
        self.active_backend = "mock".to_string();
        self.active_ram_mb = 1;
        self.invalidate_cache();
        Arc::new(MockSttEngine::new_persian_bilingual())
    }

    /// Loads a model pack by ID and returns the ready `Arc<dyn SttEngine>` + updated `ModelInfo`.
    pub fn load_model(
        &mut self,
        model_id: &str,
        threads: usize,
    ) -> Result<(Arc<dyn SttEngine>, ModelInfo), AppError> {
        if model_id == MOCK_MODEL_ID {
            self.active_model_id = MOCK_MODEL_ID.to_string();
            self.active_backend = "mock".to_string();
            self.active_ram_mb = 1;
            self.invalidate_cache();
            let engine: Arc<dyn SttEngine> = Arc::new(MockSttEngine::new_persian_bilingual());
            return Ok((engine, self.mock_model_info()));
        }

        let target_path = self.find_pack_path_by_id(model_id).ok_or_else(|| {
            AppError::NotFound(format!(
                "model '{model_id}' not found in configured model directories"
            ))
        })?;

        let vad_path = self.vad_path();
        let engine = TinyAsrEngine::load(&TinyAsrLoadConfig {
            model_path: target_path.clone(),
            vad_path,
            cache_dir: Some(self.cache_dir.clone()),
            threads,
        })?;

        let disk_size_bytes = fs::metadata(&target_path).map(|m| m.len()).unwrap_or(0);
        let ram_mb = estimate_ram_mb(disk_size_bytes, &target_path);

        self.active_model_id = model_id.to_string();
        self.active_backend = "tinyasr".to_string();
        self.active_ram_mb = ram_mb;
        self.invalidate_cache();

        let info = self
            .inspect_pack_info(&target_path)
            .unwrap_or_else(|| ModelInfo {
                id: model_id.to_string(),
                name: model_id.to_string(),
                backend: "tinyasr".to_string(),
                path: Some(target_path.display().to_string()),
                languages: engine.header().languages.clone(),
                disk_size_bytes,
                estimated_ram_mb: ram_mb,
                loaded: true,
            });

        Ok((Arc::new(engine), info))
    }

    /// Unloads any heavyweight TinyASR pack and reverts to lightweight `MockSttEngine`.
    pub fn unload_model(&mut self) -> (Arc<dyn SttEngine>, ModelInfo) {
        self.active_model_id = MOCK_MODEL_ID.to_string();
        self.active_backend = "mock".to_string();
        self.active_ram_mb = 1;
        self.invalidate_cache();
        let engine: Arc<dyn SttEngine> = Arc::new(MockSttEngine::new_persian_bilingual());
        (engine, self.mock_model_info())
    }

    /// Validates and imports a local `.tzf`, `.tzf.gz`, or `silero_vad.onnx` file into `models_dir`.
    pub fn import_model(&self, source_path: &Path) -> Result<ModelInfo, AppError> {
        if !source_path.exists() || !source_path.is_file() {
            return Err(AppError::NotFound(format!(
                "import file does not exist: {}",
                source_path.display()
            )));
        }

        let file_name = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AppError::InvalidArgument("invalid model filename".into()))?;

        fs::create_dir_all(&self.models_dir)?;

        if is_tzf_filename(source_path) {
            let _header = peek_tzf_header(source_path)?;
            let dest = self.models_dir.join(file_name);
            copy_atomic(source_path, &dest)?;
            self.invalidate_cache();
            self.inspect_pack_info(&dest).ok_or_else(|| {
                AppError::InvalidModelFormat("imported pack failed metadata inspection".into())
            })
        } else if is_onnx_filename(source_path) {
            let meta = fs::metadata(source_path)?;
            if meta.len() < 64 {
                return Err(AppError::InvalidModelFormat(
                    "ONNX file is unexpectedly small or empty".into(),
                ));
            }
            let dest_name = if file_name.to_ascii_lowercase().ends_with(".onnx.gz") {
                "silero_vad.onnx.gz"
            } else {
                "silero_vad.onnx"
            };
            let dest = self.models_dir.join(dest_name);
            copy_atomic(source_path, &dest)?;
            self.invalidate_cache();
            Ok(ModelInfo {
                id: "silero-vad".to_string(),
                name: "Silero VAD Companion (ONNX)".to_string(),
                backend: "vad".to_string(),
                path: Some(dest.display().to_string()),
                languages: Vec::new(),
                disk_size_bytes: meta.len(),
                estimated_ram_mb: 4,
                loaded: true,
            })
        } else {
            Err(AppError::InvalidModelFormat(format!(
                "unsupported file extension for '{file_name}'; expected .tzf, .tzf.gz, or .onnx"
            )))
        }
    }

    fn mock_model_info(&self) -> ModelInfo {
        ModelInfo {
            id: MOCK_MODEL_ID.to_string(),
            name: "Mock Streaming Engine (Offline Test)".to_string(),
            backend: "mock".to_string(),
            path: None,
            languages: vec!["fa".to_string(), "en".to_string()],
            disk_size_bytes: 0,
            estimated_ram_mb: 1,
            loaded: self.active_model_id == MOCK_MODEL_ID,
        }
    }

    fn find_pack_path_by_id(&self, model_id: &str) -> Option<PathBuf> {
        for dir in &self.search_dirs {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if is_tzf_filename(&p) && canonical_model_id(&p) == model_id {
                    return Some(p);
                }
            }
        }
        None
    }

    fn inspect_pack_info(&self, path: &Path) -> Option<ModelInfo> {
        let id = canonical_model_id(path);
        let disk_size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let estimated_ram_mb = estimate_ram_mb(disk_size_bytes, path);
        let header = peek_tzf_header(path).ok();
        let languages = header
            .as_ref()
            .filter(|h| !h.languages.is_empty())
            .map(|h| h.languages.clone())
            .unwrap_or_else(|| infer_languages_from_filename(path));

        let arch_label = header
            .as_ref()
            .map(|h| format!("{} {}", h.magic, capitalize(&h.arch)))
            .unwrap_or_else(|| "TZF7 Zapformer".to_string());

        let lang_label = languages
            .iter()
            .map(|l| l.to_uppercase())
            .collect::<Vec<_>>()
            .join("/");

        let name = format!("TinyASR {lang_label} ({arch_label})");

        Some(ModelInfo {
            loaded: self.active_model_id == id,
            id,
            name,
            backend: "tinyasr".to_string(),
            path: Some(path.display().to_string()),
            languages,
            disk_size_bytes,
            estimated_ram_mb,
        })
    }
}

fn is_tzf_filename(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    lower.ends_with(".tzf") || lower.ends_with(".tzf.gz")
}

fn is_onnx_filename(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    lower.ends_with(".onnx") || lower.ends_with(".onnx.gz")
}

pub fn canonical_model_id(path: &Path) -> String {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("pack")
        .to_ascii_lowercase();
    let stem = fname
        .strip_suffix(".tzf.gz")
        .or_else(|| fname.strip_suffix(".tzf"))
        .unwrap_or(&fname);
    format!("tinyasr-{stem}-tzf7")
}

fn infer_languages_from_filename(path: &Path) -> Vec<String> {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let stem = fname
        .strip_suffix(".tzf.gz")
        .or_else(|| fname.strip_suffix(".tzf"))
        .unwrap_or(&fname);
    let langs: Vec<String> = stem
        .split(['-', '_'])
        .filter(|s| s.len() == 2 && s.chars().all(|c| c.is_ascii_alphabetic()))
        .map(str::to_string)
        .collect();
    if langs.is_empty() {
        vec!["fa".to_string()]
    } else {
        langs
    }
}

fn estimate_ram_mb(disk_size_bytes: u64, path: &Path) -> u32 {
    let mb = (disk_size_bytes as f64) / (1024.0 * 1024.0);
    let is_gz = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gz"));
    let est = if is_gz { mb * 1.35 } else { mb * 1.15 };
    (est.round() as u32).max(8)
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// Reads up to 64 KiB (decompressing gzip on the fly) to validate and inspect a TZF header quickly.
fn peek_tzf_header(path: &Path) -> Result<TzfHeaderInfo, AppError> {
    let mut file = File::open(path)?;
    let mut magic = [0u8; 2];
    let n = file.read(&mut magic)?;
    if n < 2 {
        return Err(AppError::InvalidModelFormat(
            "model file is truncated or empty".into(),
        ));
    }

    let mut file = File::open(path)?;
    let mut buf = vec![0u8; HEADER_PEEK_BYTES];
    let read_len = if magic == GZIP_MAGIC {
        let mut decoder = GzDecoder::new(file);
        read_up_to(&mut decoder, &mut buf)?
    } else {
        read_up_to(&mut file, &mut buf)?
    };
    buf.truncate(read_len);
    inspect_tzf_header(&buf).map_err(AppError::from)
}

fn read_up_to<R: Read>(reader: &mut R, dst: &mut [u8]) -> Result<usize, std::io::Error> {
    let mut total = 0;
    while total < dst.len() {
        match reader.read(&mut dst[total..]) {
            Ok(0) => break,
            Ok(k) => total += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

fn copy_atomic(src: &Path, dst: &Path) -> Result<(), AppError> {
    let tmp = dst.with_extension("btype-import.tmp");
    fs::copy(src, &tmp)?;
    fs::rename(&tmp, dst)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_id_matches_design_spec() {
        assert_eq!(
            canonical_model_id(Path::new("/home/u/.local/share/btype/models/fa.tzf.gz")),
            "tinyasr-fa-tzf7"
        );
        assert_eq!(
            canonical_model_id(Path::new("/models/en-fa.tzf.gz")),
            "tinyasr-en-fa-tzf7"
        );
    }

    #[test]
    fn list_models_always_includes_mock_and_rejects_corrupt_import() {
        let tmp = std::env::temp_dir().join(format!("btype-models-test-{}", uuid::Uuid::now_v7()));
        let mgr = ModelManager::new(tmp.join("models"), tmp.join("cache"));
        let list = mgr.list_models();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, MOCK_MODEL_ID);
        assert!(list[0].loaded);

        fs::create_dir_all(&tmp).unwrap();
        let bad_file = tmp.join("corrupt.tzf");
        fs::write(&bad_file, b"NOT_A_TZF_HEADER").unwrap();
        let err = mgr.import_model(&bad_file).unwrap_err();
        assert_eq!(err.code(), "invalid_model_format");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bundled_fa_and_en_fa_models_load_and_route_by_language() {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("models");
        if !bundled.join("fa.tzf.gz").exists() || !bundled.join("en-fa.tzf.gz").exists() {
            return;
        }
        let mut mgr = ModelManager::with_search_dirs(
            ModelManager::default_models_dir(),
            vec![bundled],
            ModelManager::default_cache_dir(),
        );
        assert_eq!(mgr.select_model_id_for_language("fa"), FA_MODEL_ID);
        assert_eq!(mgr.select_model_id_for_language("en"), EN_FA_MODEL_ID);
        assert_eq!(mgr.select_model_id_for_language("auto"), EN_FA_MODEL_ID);

        let (en_engine, en_info) = mgr.load_model(EN_FA_MODEL_ID, 2).expect("load en-fa model");
        assert!(en_info.languages.contains(&"en".to_string()));
        assert!(en_info.languages.contains(&"fa".to_string()));
        assert_eq!(en_engine.id(), "tinyasr");
    }
}
