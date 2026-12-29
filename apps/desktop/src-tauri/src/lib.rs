pub mod commands;
pub mod config;
pub mod error;
pub mod history;
pub mod hotkeys;
pub mod injector;
pub mod models;
pub mod tray;

use crate::commands::{DictationSource, EngineStatusDto};
use crate::config::{
    default_config_path, load_config_from, save_config_to, AppConfig, AppConfigPatch, CustomAnchor,
    OverlayAnchor, OverlaySettings, OverlaySettingsPatch, SttSettingsPatch,
};
use crate::error::AppError;
use crate::history::{HistoryStore, SaveHistoryItemInput};
use crate::injector::{
    InjectionMode, InjectionNotice, InjectionNoticeKind, InjectionRequest, InjectorWorker,
};
use crate::models::ModelManager;
use crate::tray::{build_system_tray, sync_tray_state, TrayHandles};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::Channel;
use tauri::window::Color;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, RunEvent, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use uuid::Uuid;
use voice_core::{
    AudioTelemetry, CorePipeline, ModelInfo, PipelineEvent, PipelineState, SessionConfig,
};

pub const EVENT_STATE_CHANGED: &str = "btype://state-changed";
pub const EVENT_TRANSCRIPT_UPDATE: &str = "btype://transcript-update";
pub const EVENT_INJECTION_NOTICE: &str = "btype://injection-notice";
pub const EVENT_CONFIG_UPDATED: &str = "btype://config-updated";
pub const EVENT_OVERLAY_LIFECYCLE: &str = "btype://overlay-lifecycle";

const OVERLAY_SAFE_MARGIN_PX: f64 = 48.0;
const PARTIAL_EMIT_MIN_INTERVAL: Duration = Duration::from_millis(66); // <= 15 Hz

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OverlayLifecyclePayload {
    action: &'static str,
}

#[derive(Debug, Clone)]
struct ActiveSessionMeta {
    started_at: Instant,
    cancelled: bool,
    model_id: String,
    injection_mode: InjectionMode,
    detected_language: Option<String>,
    accumulated_text: String,
}

/// Shared runtime state owned by the Tauri desktop backend.
pub struct AppState {
    config: RwLock<AppConfig>,
    config_path: PathBuf,
    pipeline: CorePipeline,
    models: Mutex<ModelManager>,
    pub history: HistoryStore,
    injector: InjectorWorker,
    telemetry_subscribers: Mutex<HashMap<String, Channel<AudioTelemetry>>>,
    pipeline_state: RwLock<PipelineState>,
    active_session: Mutex<Option<ActiveSessionMeta>>,
    overlay_drag_unlocked: AtomicBool,
    quitting: AtomicBool,
    tray_handles: Mutex<Option<TrayHandles>>,
}

impl AppState {
    fn new(app_handle: AppHandle) -> Result<Arc<Self>, AppError> {
        let config_path = default_config_path();
        let mut config = load_config_from(&config_path).unwrap_or_default();
        config.sanitize();

        let history_path = HistoryStore::default_db_path();
        let history = HistoryStore::open(&history_path)?;
        if config.history.retention_days > 0 {
            let _ = history.prune_older_than_days(config.history.retention_days);
        }

        let mut model_search_dirs = Vec::new();
        if let Ok(res_dir) = app_handle.path().resource_dir() {
            model_search_dirs.push(res_dir.join("resources").join("models"));
            model_search_dirs.push(res_dir.join("models"));
        }
        // Development workspace fallback when running `cargo tauri dev`
        let dev_models = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("models");
        if dev_models.exists() {
            model_search_dirs.push(dev_models);
        }
        model_search_dirs.push(ModelManager::legacy_vtot_models_dir());

        let mut models = ModelManager::with_search_dirs(
            ModelManager::default_models_dir(),
            model_search_dirs,
            ModelManager::default_cache_dir(),
        );
        let startup_engine = models
            .load_engine_for_language(&config.stt.language_mode, config.stt.threads as usize);
        config.stt.active_model_id = models.active_model_id().to_string();

        let pipeline = CorePipeline::new(startup_engine, config.audio.to_voice_core());

        let notice_app = app_handle.clone();
        let injector = InjectorWorker::spawn(Arc::new(move |notice: InjectionNotice| {
            let _ = notice_app.emit(EVENT_INJECTION_NOTICE, notice);
        }));

        let state = Arc::new(Self {
            config: RwLock::new(config),
            config_path,
            pipeline,
            models: Mutex::new(models),
            history,
            injector,
            telemetry_subscribers: Mutex::new(HashMap::new()),
            pipeline_state: RwLock::new(PipelineState::Idle),
            active_session: Mutex::new(None),
            overlay_drag_unlocked: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
            tray_handles: Mutex::new(None),
        });

        spawn_telemetry_pump(Arc::clone(&state), app_handle.clone());
        spawn_pipeline_event_pump(Arc::clone(&state), app_handle);

        Ok(state)
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::Acquire)
    }

    pub fn current_config(&self) -> AppConfig {
        self.config.read().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn current_pipeline_state(&self) -> PipelineState {
        self.pipeline_state
            .read()
            .map(|s| *s)
            .unwrap_or(PipelineState::Idle)
    }

    pub fn set_tray_handles(&self, handles: TrayHandles) {
        if let Ok(mut guard) = self.tray_handles.lock() {
            *guard = Some(handles);
        }
    }

    pub fn register_telemetry_channel(&self, label: String, channel: Channel<AudioTelemetry>) {
        if let Ok(mut subs) = self.telemetry_subscribers.lock() {
            subs.insert(label, channel);
        }
    }

    pub fn unregister_telemetry_channel(&self, label: &str) {
        if let Ok(mut subs) = self.telemetry_subscribers.lock() {
            subs.remove(label);
        }
    }

    pub fn start_dictation(
        &self,
        app: &AppHandle,
        source: DictationSource,
    ) -> Result<(), AppError> {
        let cur = self.current_pipeline_state();
        if matches!(
            cur,
            PipelineState::Listening | PipelineState::Speaking | PipelineState::Processing
        ) {
            return Ok(());
        }

        let cfg = self.current_config();
        let active_model_id = self
            .models
            .lock()
            .map(|m| m.active_model_id().to_string())
            .unwrap_or_else(|_| cfg.stt.active_model_id.clone());

        let session_id = Uuid::now_v7().to_string();
        let session_cfg = SessionConfig {
            session_id,
            languages: cfg.stt.session_languages(),
            commit_granularity: if source == DictationSource::PushToTalk
                && cfg.injection.mode != InjectionMode::ClipboardSafe
            {
                voice_core::CommitGranularity::LivePrefixLock
            } else {
                cfg.injection.resolved_commit_granularity()
            },
            postproc: cfg.stt.to_postproc_config(),
            beam_width: 0,
            low_cpu: false,
        };

        if let Ok(mut guard) = self.active_session.lock() {
            *guard = Some(ActiveSessionMeta {
                started_at: Instant::now(),
                cancelled: false,
                model_id: active_model_id,
                injection_mode: cfg.injection.mode,
                detected_language: None,
                accumulated_text: String::new(),
            });
        }

        self.pipeline.update_audio_config(cfg.audio.to_voice_core());
        self.injector.begin_dictation();
        if let Err(err) = self.pipeline.start_session(session_cfg) {
            if let Ok(mut session) = self.active_session.lock() {
                *session = None;
            }
            return Err(err.into());
        }

        self.show_overlay_for_dictation(app, &cfg.overlay);
        Ok(())
    }

    pub fn stop_dictation(&self, _app: &AppHandle) -> Result<(), AppError> {
        let cur = self.current_pipeline_state();
        if cur == PipelineState::Idle && !self.active_session.lock().is_ok_and(|s| s.is_some()) {
            return Ok(());
        }
        self.pipeline.stop_session();
        Ok(())
    }

    pub fn cancel_dictation(&self, app: &AppHandle) -> Result<(), AppError> {
        if let Ok(mut guard) = self.active_session.lock() {
            if let Some(meta) = guard.as_mut() {
                meta.cancelled = true;
            }
        }
        self.pipeline.cancel_session();
        self.injector.end_dictation();
        self.trigger_overlay_dismiss(app, false);
        Ok(())
    }

    pub fn toggle_dictation(
        &self,
        app: &AppHandle,
        source: DictationSource,
    ) -> Result<(), AppError> {
        match self.current_pipeline_state() {
            PipelineState::Idle | PipelineState::Error => self.start_dictation(app, source),
            PipelineState::Listening | PipelineState::Speaking | PipelineState::Processing => {
                self.stop_dictation(app)
            }
        }
    }

    pub fn start_mic_test(&self) -> Result<(), AppError> {
        let cfg = self.current_config();
        self.pipeline.update_audio_config(cfg.audio.to_voice_core());
        self.pipeline.start_mic_test().map_err(AppError::from)
    }

    pub fn stop_mic_test(&self) {
        self.pipeline.stop_mic_test();
    }

    pub fn engine_status(&self) -> EngineStatusDto {
        let cfg = self.current_config();
        let state = self.current_pipeline_state();
        if let Ok(mgr) = self.models.lock() {
            let list = mgr.list_models();
            let active = list.iter().find(|m| m.loaded);
            EngineStatusDto {
                backend: mgr.active_backend().to_string(),
                active_model_id: Some(mgr.active_model_id().to_string()),
                active_model_name: active.map(|m| m.name.clone()),
                loaded: true,
                estimated_ram_mb: mgr.active_ram_mb(),
                state,
                supported_languages: active
                    .map(|m| m.languages.clone())
                    .unwrap_or_else(|| vec!["fa".to_string(), "en".to_string()]),
                rnnoise_active: cfg.audio.rnnoise_enabled,
            }
        } else {
            EngineStatusDto {
                backend: self.pipeline.current_engine_id().to_string(),
                active_model_id: Some(cfg.stt.active_model_id),
                active_model_name: None,
                loaded: false,
                estimated_ram_mb: 0,
                state,
                supported_languages: vec!["fa".to_string()],
                rnnoise_active: cfg.audio.rnnoise_enabled,
            }
        }
    }

    pub fn list_models(&self) -> Result<Vec<ModelInfo>, AppError> {
        let mgr = self
            .models
            .lock()
            .map_err(|_| AppError::Pipeline("model manager lock poisoned".into()))?;
        Ok(mgr.list_models())
    }

    pub fn load_model(&self, app: &AppHandle, model_id: &str) -> Result<ModelInfo, AppError> {
        let threads = self.current_config().stt.threads as usize;
        let (engine, info) = {
            let mut mgr = self
                .models
                .lock()
                .map_err(|_| AppError::Pipeline("model manager lock poisoned".into()))?;
            mgr.load_model(model_id, threads)?
        };
        self.pipeline.swap_engine(engine);
        let _ = self.apply_config_patch(
            app,
            AppConfigPatch {
                stt: Some(SttSettingsPatch {
                    active_model_id: Some(info.id.clone()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        Ok(info)
    }

    pub fn unload_model(&self, app: &AppHandle) -> Result<ModelInfo, AppError> {
        let (engine, info) = {
            let mut mgr = self
                .models
                .lock()
                .map_err(|_| AppError::Pipeline("model manager lock poisoned".into()))?;
            mgr.unload_model()
        };
        self.pipeline.swap_engine(engine);
        let _ = self.apply_config_patch(
            app,
            AppConfigPatch {
                stt: Some(SttSettingsPatch {
                    active_model_id: Some(info.id.clone()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        Ok(info)
    }

    pub fn import_model(&self, source_path: &Path) -> Result<ModelInfo, AppError> {
        let mgr = self
            .models
            .lock()
            .map_err(|_| AppError::Pipeline("model manager lock poisoned".into()))?;
        mgr.import_model(source_path)
    }

    pub fn apply_config_patch(
        &self,
        app: &AppHandle,
        patch: AppConfigPatch,
    ) -> Result<AppConfig, AppError> {
        let shortcuts_changed = patch.shortcuts.is_some();
        let overlay_changed = patch.overlay.is_some();
        let audio_changed = patch.audio.is_some();
        let stt_changed = patch.stt.is_some();
        let history_changed = patch.history.is_some();

        let updated = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| AppError::Config("config lock poisoned".into()))?;
            guard.apply_patch(patch);
            guard.clone()
        };

        save_config_to(&self.config_path, &updated)?;

        if audio_changed {
            self.pipeline
                .update_audio_config(updated.audio.to_voice_core());
        }
        if stt_changed {
            self.pipeline
                .update_postproc_config(updated.stt.to_postproc_config());
            self.sync_engine_for_language(&updated.stt.language_mode, updated.stt.threads as usize);
        }
        if history_changed && updated.history.retention_days > 0 {
            let _ = self
                .history
                .prune_older_than_days(updated.history.retention_days);
        }
        if shortcuts_changed {
            let _ = hotkeys::register_shortcuts(app, &updated.shortcuts);
        }
        if overlay_changed {
            if let Some(overlay) = app.get_webview_window("overlay") {
                apply_overlay_geometry(&overlay, &updated.overlay);
            }
        }

        self.sync_tray(app);
        let _ = app.emit(EVENT_CONFIG_UPDATED, &updated);
        Ok(updated)
    }

    pub fn reset_config(&self, app: &AppHandle) -> Result<AppConfig, AppError> {
        let mut defaults = AppConfig::default();
        defaults.sanitize();
        if let Ok(mut guard) = self.config.write() {
            // Preserve the currently active background model pack ID so dictation stays loaded
            defaults.stt.active_model_id = guard.stt.active_model_id.clone();
            *guard = defaults.clone();
        }
        save_config_to(&self.config_path, &defaults)?;
        self.pipeline
            .update_audio_config(defaults.audio.to_voice_core());
        self.pipeline
            .update_postproc_config(defaults.stt.to_postproc_config());
        self.sync_engine_for_language(&defaults.stt.language_mode, defaults.stt.threads as usize);
        let _ = hotkeys::register_shortcuts(app, &defaults.shortcuts);
        if let Some(overlay) = app.get_webview_window("overlay") {
            apply_overlay_geometry(&overlay, &defaults.overlay);
        }
        self.sync_tray(app);
        let _ = app.emit(EVENT_CONFIG_UPDATED, &defaults);
        Ok(defaults)
    }

    /// Automatically swaps between dedicated Persian (`fa.tzf.gz`) and bilingual English/Persian
    /// (`en-fa.tzf.gz`) packs whenever the user changes dictation language — zero model picker UI.
    fn sync_engine_for_language(&self, language_mode: &str, threads: usize) {
        let swapped = {
            let Ok(mut mgr) = self.models.lock() else {
                return;
            };
            let target_id = mgr.select_model_id_for_language(language_mode);
            if mgr.active_model_id() == target_id {
                return;
            }
            match mgr.load_model(&target_id, threads) {
                Ok((engine, info)) => Some((engine, info.id)),
                Err(err) => {
                    eprintln!("[btype] warning: failed to switch model to {target_id}: {err}");
                    None
                }
            }
        };

        if let Some((engine, model_id)) = swapped {
            self.pipeline.swap_engine(engine);
            if let Ok(mut guard) = self.config.write() {
                guard.stt.active_model_id = model_id;
            }
        }
    }

    pub fn set_overlay_drag_mode(&self, app: &AppHandle, unlocked: bool) -> Result<(), AppError> {
        self.overlay_drag_unlocked
            .store(unlocked, Ordering::Release);

        let Some(overlay) = app.get_webview_window("overlay") else {
            return Ok(());
        };

        if unlocked {
            let cfg = self.current_config();
            show_overlay(&overlay, &cfg.overlay, true);
            let _ = app.emit(
                EVENT_OVERLAY_LIFECYCLE,
                OverlayLifecyclePayload { action: "appear" },
            );
        } else {
            // Persist current monitor-relative position as `custom` anchor when locking back
            if let Some(custom) = capture_custom_anchor(&overlay) {
                let _ = self.apply_config_patch(
                    app,
                    AppConfigPatch {
                        overlay: Some(OverlaySettingsPatch {
                            anchor: Some(OverlayAnchor::Custom),
                            custom_anchor: Some(Some(custom)),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                );
            }
            if overlay.is_visible().unwrap_or(false) {
                let _ = overlay.set_ignore_cursor_events(true);
            }
            if self.current_pipeline_state() == PipelineState::Idle {
                // Emit `dismiss` so Overlay stops its 60 fps rAF & calls `hide_overlay_window()`,
                // and Studio clears `overlayVisible` so Live Studio resumes cleanly.
                self.trigger_overlay_dismiss(app, false);
            }
        }

        Ok(())
    }

    pub fn hide_overlay_if_idle(&self, app: &AppHandle) {
        if self.overlay_drag_unlocked.load(Ordering::Acquire) {
            return;
        }
        if self.current_pipeline_state() == PipelineState::Idle {
            if let Some(overlay) = app.get_webview_window("overlay") {
                let _ = overlay.hide();
            }
        }
    }

    fn show_overlay_for_dictation(&self, app: &AppHandle, overlay_cfg: &OverlaySettings) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let unlocked = self.overlay_drag_unlocked.load(Ordering::Acquire);
            show_overlay(&overlay, overlay_cfg, unlocked);
        }
        let _ = app.emit(
            EVENT_OVERLAY_LIFECYCLE,
            OverlayLifecyclePayload { action: "appear" },
        );
    }

    fn trigger_overlay_dismiss(&self, app: &AppHandle, is_error: bool) {
        let _ = app.emit(
            EVENT_OVERLAY_LIFECYCLE,
            OverlayLifecyclePayload { action: "dismiss" },
        );
        // Safety timeout in case frontend doesn't invoke `hide_overlay_window` after its dissolve
        // (280 ms normal dissolve, or 240 ms error flash + 280 ms dissolve on error).
        let delay_ms = if is_error { 680 } else { 420 };
        let app_clone = app.clone();
        let _ = thread::Builder::new()
            .name("vtot-overlay-hide".into())
            .spawn(move || {
                thread::sleep(Duration::from_millis(delay_ms));
                let state = app_clone.state::<Arc<AppState>>();
                state.hide_overlay_if_idle(&app_clone);
            });
    }

    fn sync_tray(&self, app: &AppHandle) {
        let cfg = self.current_config();
        let st = self.current_pipeline_state();
        if let Ok(guard) = self.tray_handles.lock() {
            if let Some(handles) = guard.as_ref() {
                sync_tray_state(app, handles, st, &cfg);
            }
        }
    }

    pub fn initiate_shutdown(&self, app: &AppHandle) {
        self.quitting.store(true, Ordering::Release);
        self.pipeline.cancel_session();
        self.pipeline.shutdown();
        self.injector.shutdown();
        self.history.flush();
        #[cfg(unix)]
        hotkeys::cleanup_unix_socket();
        app.exit(0);
    }
}

/// Pumps 60 Hz `AudioTelemetry` from `voice-core` strictly to visible subscribed windows.
/// When both Overlay and Studio are hidden, zero IPC serialization occurs.
fn spawn_telemetry_pump(state: Arc<AppState>, app: AppHandle) {
    let rx = state.pipeline.telemetry_receiver();
    let _ = thread::Builder::new()
        .name("vtot-telemetry-pump".into())
        .spawn(move || {
            while let Ok(frame) = rx.recv() {
                if state.is_quitting() {
                    break;
                }
                let Ok(mut subs) = state.telemetry_subscribers.lock() else {
                    continue;
                };
                if subs.is_empty() {
                    continue;
                }
                let mut dead_labels = Vec::new();
                for (label, channel) in subs.iter() {
                    let visible = app
                        .get_webview_window(label)
                        .and_then(|w| w.is_visible().ok())
                        .unwrap_or(false);
                    if !visible {
                        continue;
                    }
                    if channel.send(frame).is_err() {
                        dead_labels.push(label.clone());
                    }
                }
                for label in dead_labels {
                    subs.remove(&label);
                }
            }
        });
}

/// Pumps `PipelineEvent`s (`StateChanged`, `Transcript`, `Error`) from `voice-core` to UI,
/// Thread 4 `InjectorWorker`, and SQLite `HistoryStore`.
fn spawn_pipeline_event_pump(state: Arc<AppState>, app: AppHandle) {
    let rx = state.pipeline.event_receiver();
    let _ = thread::Builder::new()
        .name("vtot-event-pump".into())
        .spawn(move || {
            let mut last_partial_emit = Instant::now()
                .checked_sub(PARTIAL_EMIT_MIN_INTERVAL)
                .unwrap_or_else(Instant::now);

            while let Ok(ev) = rx.recv() {
                if state.is_quitting() {
                    break;
                }

                match ev {
                    PipelineEvent::StateChanged(next_state) => {
                        if matches!(next_state, PipelineState::Idle | PipelineState::Error) {
                            state.injector.end_dictation();
                        }
                        if next_state == PipelineState::Idle {
                            finalize_session_to_history(&state);
                        }
                        if let Ok(mut guard) = state.pipeline_state.write() {
                            *guard = next_state;
                        }
                        let _ = app.emit(EVENT_STATE_CHANGED, next_state);
                        state.sync_tray(&app);

                        if next_state == PipelineState::Idle {
                            state.trigger_overlay_dismiss(&app, false);
                        } else if next_state == PipelineState::Error {
                            // `EVENT_STATE_CHANGED(Error)` already triggers `OverlayApp`'s 240 ms
                            // crimson warning flash followed by dissolve & `hide_overlay_window()`.
                            // Avoid emitting a competing `dismiss` event immediately.
                        }
                    }
                    PipelineEvent::Transcript(delta) => {
                        let mut stream_to_cursor = false;
                        // Track accumulated transcript & detected language for History auto-save
                        if let Ok(mut guard) = state.active_session.lock() {
                            if let Some(meta) = guard.as_mut() {
                                stream_to_cursor = !meta.cancelled;
                                if !delta.full_committed.is_empty() {
                                    meta.accumulated_text = delta.full_committed.clone();
                                }
                                if let Some(lang) = &delta.detected_language {
                                    meta.detected_language = Some(lang.clone());
                                }
                            }
                        }

                        // Append-only OS cursor injection on committed deltas ONLY (never on Replace!)
                        if stream_to_cursor && !delta.is_replace {
                            if let Some(text) = &delta.committed_delta {
                                inject_external(&state, &app, text, state.current_config().injection.mode);
                            }
                        }

                        if delta.divergence_detected {
                            let _ = app.emit(
                                EVENT_INJECTION_NOTICE,
                                InjectionNotice {
                                    kind: InjectionNoticeKind::DivergenceInfo,
                                    message: "Earlier phrase refined in Studio/History; external cursor preserved append-only.".into(),
                                },
                            );
                        }

                        // Emit Commit/Replace immediately; throttle pure Partial frames to <= 15 Hz
                        let is_important =
                            delta.committed_delta.is_some() || delta.is_replace;
                        let now = Instant::now();
                        if is_important || now.duration_since(last_partial_emit) >= PARTIAL_EMIT_MIN_INTERVAL {
                            last_partial_emit = now;
                            let _ = app.emit(EVENT_TRANSCRIPT_UPDATE, &delta);
                        }
                    }
                    PipelineEvent::Error(msg) => {
                        eprintln!("[vtot] pipeline error: {msg}");
                    }
                }
            }
        });
}

fn inject_external(state: &AppState, app: &AppHandle, text: &str, mode: InjectionMode) {
    if text.is_empty()
        || mode == InjectionMode::OverlayOnly
        || app
            .get_webview_window("studio")
            .is_some_and(|studio| studio.is_focused().unwrap_or(true))
    {
        return;
    }
    let cfg = state.current_config().injection;
    let payload = if cfg.append_trailing_space && !text.ends_with([' ', '\n']) {
        format!("{text} ")
    } else {
        text.to_owned()
    };
    state.injector.enqueue(InjectionRequest {
        text: payload,
        mode,
        force_terminal_paste: cfg.force_terminal_paste,
        clipboard_restore_delay_ms: cfg.clipboard_restore_delay_ms,
    });
}

fn finalize_session_to_history(state: &AppState) {
    let finished = state
        .active_session
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());

    let Some(meta) = finished else {
        return;
    };
    if meta.cancelled || meta.accumulated_text.trim().is_empty() {
        return;
    }

    let cfg = state.current_config();
    if cfg.injection.auto_copy_on_finish {
        let _ = crate::injector::clipboard::write_text_arboard(&meta.accumulated_text);
    }

    if !cfg.history.save_history {
        return;
    }

    let duration_ms = meta.started_at.elapsed().as_millis() as u64;
    let language =
        detect_history_language(&meta.accumulated_text, meta.detected_language.as_deref());
    let mode_str = match meta.injection_mode {
        InjectionMode::AutoType => "auto_type",
        InjectionMode::ClipboardSafe => "clipboard_safe",
        InjectionMode::OverlayOnly => "overlay_only",
    };

    let created_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let _ = state.history.save_item(SaveHistoryItemInput {
        id: None,
        created_at_ms: Some(created_at_ms),
        duration_ms,
        language,
        model_id: meta.model_id,
        injection_mode: mode_str.to_string(),
        raw_text: meta.accumulated_text.clone(),
        formatted_text: meta.accumulated_text,
    });
    if cfg.history.retention_days > 0 {
        let _ = state
            .history
            .prune_older_than_days(cfg.history.retention_days);
    }
}

fn detect_history_language(text: &str, hint: Option<&str>) -> String {
    let mut has_persian = false;
    let mut has_latin = false;
    for ch in text.chars() {
        if ('\u{0600}'..='\u{06FF}').contains(&ch) {
            has_persian = true;
        } else if ch.is_ascii_alphabetic() {
            has_latin = true;
        }
    }
    match (has_persian, has_latin) {
        (true, true) => "mixed".to_string(),
        (true, false) => "fa".to_string(),
        (false, true) => "en".to_string(),
        (false, false) => hint.unwrap_or("fa").to_string(),
    }
}

fn show_overlay(overlay: &WebviewWindow, cfg: &OverlaySettings, drag_unlocked: bool) {
    apply_overlay_geometry(overlay, cfg);
    // GTK creates the native GDK window on first show. Tao's click-through
    // handler needs that window, so queue it after show, never during setup.
    if overlay.show().is_ok() {
        let _ = overlay.set_ignore_cursor_events(!drag_unlocked);
    }
}

/// Applies logical size, anchor preset (with 48 px safe margin),
/// and platform focus-safety styles (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` on Windows).
fn apply_overlay_geometry(overlay: &WebviewWindow, cfg: &OverlaySettings) {
    let (win_w, win_h) = cfg.logical_window_size();
    let _ = overlay.set_size(LogicalSize::new(win_w, win_h));
    let _ = overlay.set_background_color(Some(Color(0, 0, 0, 0)));

    #[cfg(target_os = "windows")]
    apply_windows_overlay_exstyle(overlay);

    let monitor = overlay
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| overlay.primary_monitor().ok().flatten());

    let Some(mon) = monitor else {
        return;
    };

    let scale = mon.scale_factor().max(1.0);
    let mon_x = mon.position().x as f64 / scale;
    let mon_y = mon.position().y as f64 / scale;
    let mon_w = mon.size().width as f64 / scale;
    let mon_h = mon.size().height as f64 / scale;

    let (x, y) = match cfg.anchor {
        OverlayAnchor::BottomCenter => (
            mon_x + (mon_w - win_w) * 0.5,
            mon_y + mon_h - win_h - OVERLAY_SAFE_MARGIN_PX,
        ),
        OverlayAnchor::TopCenter => (
            mon_x + (mon_w - win_w) * 0.5,
            mon_y + OVERLAY_SAFE_MARGIN_PX,
        ),
        OverlayAnchor::BottomRight => (
            mon_x + mon_w - win_w - OVERLAY_SAFE_MARGIN_PX,
            mon_y + mon_h - win_h - OVERLAY_SAFE_MARGIN_PX,
        ),
        OverlayAnchor::BottomLeft => (
            mon_x + OVERLAY_SAFE_MARGIN_PX,
            mon_y + mon_h - win_h - OVERLAY_SAFE_MARGIN_PX,
        ),
        OverlayAnchor::Custom => {
            if let Some(custom) = &cfg.custom_anchor {
                let max_x = (mon_w - win_w).max(0.0);
                let max_y = (mon_h - win_h).max(0.0);
                (
                    mon_x + custom.x_pct.clamp(0.0, 1.0) * max_x,
                    mon_y + custom.y_pct.clamp(0.0, 1.0) * max_y,
                )
            } else {
                (
                    mon_x + (mon_w - win_w) * 0.5,
                    mon_y + mon_h - win_h - OVERLAY_SAFE_MARGIN_PX,
                )
            }
        }
    };

    let _ = overlay.set_position(LogicalPosition::new(x.round(), y.round()));
}

fn capture_custom_anchor(overlay: &WebviewWindow) -> Option<CustomAnchor> {
    let mon = overlay
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| overlay.primary_monitor().ok().flatten())?;
    let pos = overlay.outer_position().ok()?;
    let size = overlay.outer_size().ok()?;
    let scale = mon.scale_factor().max(1.0);

    let mon_x = mon.position().x as f64 / scale;
    let mon_y = mon.position().y as f64 / scale;
    let mon_w = mon.size().width as f64 / scale;
    let mon_h = mon.size().height as f64 / scale;
    let win_x = pos.x as f64 / scale;
    let win_y = pos.y as f64 / scale;
    let win_w = size.width as f64 / scale;
    let win_h = size.height as f64 / scale;

    let avail_x = (mon_w - win_w).max(1.0);
    let avail_y = (mon_h - win_h).max(1.0);

    Some(CustomAnchor {
        monitor_id: mon.name().cloned().unwrap_or_else(|| "primary".to_string()),
        x_pct: ((win_x - mon_x) / avail_x).clamp(0.0, 1.0),
        y_pct: ((win_y - mon_y) / avail_y).clamp(0.0, 1.0),
    })
}

#[cfg(target_os = "windows")]
fn apply_windows_overlay_exstyle(overlay: &WebviewWindow) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    if let Ok(hwnd) = overlay.hwnd() {
        let raw_hwnd = hwnd.0 as HWND;
        unsafe {
            let ex_style = GetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE);
            let updated = ex_style | (WS_EX_NOACTIVATE as isize) | (WS_EX_TOOLWINDOW as isize);
            SetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE, updated);
        }
    }
}

/// Raises the existing `studio` window or cleanly re-instantiates it after close-to-tray destruction.
pub fn open_or_focus_studio(app: &AppHandle) -> Result<(), AppError> {
    if let Some(studio) = app.get_webview_window("studio") {
        let _ = studio.unminimize();
        let _ = studio.show();
        let _ = studio.set_focus();
        return Ok(());
    }

    let studio = WebviewWindowBuilder::new(app, "studio", WebviewUrl::App("index.html".into()))
        .title("Btype")
        .inner_size(960.0, 640.0)
        .min_inner_size(820.0, 540.0)
        .resizable(true)
        .decorations(true)
        .visible(true)
        .background_color(Color(17, 17, 19, 255))
        .build()?;

    let _ = studio.set_focus();
    Ok(())
}

/// Launches the Tauri v2 desktop application.
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let state = app.state::<Arc<AppState>>();
            if argv.iter().any(|a| a == "--toggle") {
                let _ = state.toggle_dictation(app, DictationSource::Cli);
            } else if argv.iter().any(|a| a == "--start") {
                let _ = state.start_dictation(app, DictationSource::Cli);
            } else if argv.iter().any(|a| a == "--stop") {
                let _ = state.stop_dictation(app);
            } else if argv.iter().any(|a| a == "--cancel") {
                let _ = state.cancel_dictation(app);
            } else {
                let _ = open_or_focus_studio(app);
            }
        }))
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(handle.clone())
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            let initial_cfg = state.current_config();

            app.manage(Arc::clone(&state));
            if initial_cfg.ui.start_minimized_to_tray
                || std::env::args().any(|arg| arg == "--background")
            {
                if let Some(studio) = handle.get_webview_window("studio") {
                    studio.destroy()?;
                }
            }

            // Configure geometry and transparency while keeping the overlay hidden.
            if let Some(overlay) = app.get_webview_window("overlay") {
                apply_overlay_geometry(&overlay, &initial_cfg.overlay);
            }

            // Build system tray icon & menu
            match build_system_tray(&handle, &initial_cfg) {
                Ok(handles) => state.set_tray_handles(handles),
                Err(err) => eprintln!("[btype] warning: system tray unavailable: {err}"),
            }

            // Register global shortcuts (best-effort on Wayland where CLI socket takes over)
            if let Err(err) = hotkeys::register_shortcuts(&handle, &initial_cfg.shortcuts) {
                eprintln!("[btype] warning: {err}");
            }

            // Start `$XDG_RUNTIME_DIR/btype.sock` listener for `< 5 ms` Wayland compositor shortcuts
            #[cfg(unix)]
            hotkeys::spawn_unix_socket_server(handle);

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<Arc<AppState>>();
                if state.is_quitting() {
                    return;
                }
                match window.label() {
                    "studio" => {
                        // Destroy Studio WebView on close-to-tray to honor `< 100 MB` RAM budget!
                        api.prevent_close();
                        state.unregister_telemetry_channel("studio");
                        let _ = window.destroy();
                    }
                    "overlay" => {
                        // Keep overlay's telemetry channel registered (hidden windows already skip
                        // sends via `is_visible()`) so re-showing overlay keeps 60 Hz reactivity.
                        api.prevent_close();
                        state.trigger_overlay_dismiss(app, false);
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::subscribe_telemetry,
            commands::start_dictation,
            commands::stop_dictation,
            commands::cancel_dictation,
            commands::get_engine_status,
            commands::list_models,
            commands::load_model,
            commands::unload_model,
            commands::import_model,
            commands::list_audio_devices,
            commands::set_audio_device,
            commands::start_mic_test,
            commands::stop_mic_test,
            commands::get_config,
            commands::update_config,
            commands::get_platform_capabilities,
            commands::list_history,
            commands::save_history_item,
            commands::delete_history_item,
            commands::restore_history_item,
            commands::export_history,
            commands::set_overlay_drag_mode,
            commands::hide_overlay_window,
            commands::clear_history,
            commands::reset_config,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build Btype Tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            let state = app_handle.state::<Arc<AppState>>();
            // Keep VtoT running silently in the system tray when Studio WebView is destroyed
            if code.is_none() && !state.is_quitting() {
                api.prevent_exit();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_history_language_classifies_fa_en_and_mixed() {
        assert_eq!(detect_history_language("سلام دنیا", None), "fa");
        assert_eq!(detect_history_language("Hello WebGL2", None), "en");
        assert_eq!(
            detect_history_language("تست WebGL2 خیلی خوب است", None),
            "mixed"
        );
        assert_eq!(detect_history_language("12345", Some("en")), "en");
    }
}
