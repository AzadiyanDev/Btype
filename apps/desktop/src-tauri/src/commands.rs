use crate::config::{AppConfig, AppConfigPatch, AudioSettingsPatch};
use crate::error::AppError;
use crate::history::{ExportFormat, HistoryItem, HistoryQuery, SaveHistoryItemInput};
use crate::hotkeys::{probe_platform_capabilities, ShortcutStatusDto};
use crate::updater::UpdateInfoDto;
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::{AppHandle, State, WebviewWindow};
use voice_core::{AudioDeviceInfo, AudioTelemetry, ModelInfo, PipelineState};

/// Origin of a dictation trigger (`hotkey`, `tray`, `studio`, `cli`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DictationSource {
    Hotkey,
    #[serde(skip)]
    PushToTalk,
    Tray,
    #[default]
    Studio,
    Cli,
}

/// Runtime STT engine status snapshot matching `apps/desktop/src/shared/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatusDto {
    pub backend: String,
    pub active_model_id: Option<String>,
    pub active_model_name: Option<String>,
    pub loaded: bool,
    pub estimated_ram_mb: u32,
    pub state: PipelineState,
    pub supported_languages: Vec<String>,
    pub rnnoise_active: bool,
}

/// Host OS, display server, injector ladder, and portal diagnostics matching `types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilitiesDto {
    pub os: String,
    pub display_server: String,
    pub active_injector_tier: String,
    pub available_injector_tiers: Vec<String>,
    pub supports_auto_type: bool,
    pub supports_active_window_query: bool,
    pub wayland_portal_status: String,
    pub cli_trigger_command: String,
    pub nvidia_detected: bool,
    pub dmabuf_disabled: bool,
    pub default_clipboard_restore_delay_ms: u32,
}

/// Live formatting sandbox output returned by `preview_postproc`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostProcPreviewDto {
    pub raw: String,
    pub formatted: String,
    pub applied_commands: Vec<String>,
}

async fn run_blocking<T, F>(f: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, AppError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Pipeline(format!("background command task failed: {e}")))?
}

// ============================================================================
// 28 Canonical Tauri v2 Commands
// ============================================================================

/// 1. Attaches a targeted 60 Hz telemetry stream for the calling window (`overlay` or `studio`).
#[tauri::command]
pub fn subscribe_telemetry(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    on_event: Channel<AudioTelemetry>,
) -> Result<(), AppError> {
    state.register_telemetry_channel(window.label().to_string(), on_event);
    Ok(())
}

/// 2. Starts live microphone capture and streaming dictation.
#[tauri::command]
pub async fn start_dictation(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    source: Option<DictationSource>,
) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.start_dictation(&app, source.unwrap_or(DictationSource::Studio)))
        .await
}

/// 3. Gracefully stops capture, runs `SttSession::finish()`, and flushes pending commits.
#[tauri::command]
pub async fn stop_dictation(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.stop_dictation(&app)).await
}

/// 4. Aborts the active dictation session immediately without injecting tentative draft text.
#[tauri::command]
pub async fn cancel_dictation(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.cancel_dictation(&app)).await
}

/// 5. Returns active STT backend, model metadata, RAM estimate, and current pipeline state.
#[tauri::command]
pub async fn get_engine_status(
    state: State<'_, Arc<AppState>>,
) -> Result<EngineStatusDto, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || Ok(state.engine_status())).await
}

/// 6. Lists all discovered local `.tzf`/`.tzf.gz` model packs plus the built-in mock engine.
#[tauri::command]
pub async fn list_models(state: State<'_, Arc<AppState>>) -> Result<Vec<ModelInfo>, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.list_models()).await
}

/// 7. Loads a local model pack by ID and hot-swaps it into `CorePipeline`.
#[tauri::command]
pub async fn load_model(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    model_id: String,
) -> Result<ModelInfo, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.load_model(&app, &model_id)).await
}

/// 8. Unloads any active TinyASR weights (releasing ~46 MB RAM) and reverts to lightweight mock.
#[tauri::command]
pub async fn unload_model(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<ModelInfo, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.unload_model(&app)).await
}

/// 9. Validates and copies a local `.tzf`, `.tzf.gz`, or `silero_vad.onnx` file into the model directory.
#[tauri::command]
pub async fn import_model(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<ModelInfo, AppError> {
    let trimmed = path.trim().to_string();
    if trimmed.is_empty() {
        return Err(AppError::InvalidArgument("path must not be empty".into()));
    }
    let state = Arc::clone(&*state);
    run_blocking(move || state.import_model(&PathBuf::from(trimmed))).await
}

/// 10. Lists available `cpal` audio capture input devices.
#[tauri::command]
pub async fn list_audio_devices() -> Result<Vec<AudioDeviceInfo>, AppError> {
    run_blocking(|| voice_core::list_input_devices().map_err(AppError::from)).await
}

/// 11. Selects the active `cpal` input device (`None` = OS system default).
#[tauri::command]
pub async fn set_audio_device(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: Option<String>,
) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || {
        let was_mic_test = state.pipeline.is_mic_test_active();
        state.apply_config_patch(
            &app,
            AppConfigPatch {
                audio: Some(AudioSettingsPatch {
                    device_id: Some(device_id),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )?;
        if was_mic_test {
            let _ = state.start_mic_test();
        }
        Ok(())
    })
    .await
}

/// 12. Starts live 60 Hz mic DSP telemetry without waking STT inference.
#[tauri::command]
pub async fn start_mic_test(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.start_mic_test()).await
}

/// 13. Stops live mic test capture.
#[tauri::command]
pub fn stop_mic_test(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    state.stop_mic_test();
    Ok(())
}

/// 14. Returns the current persistent user configuration.
#[tauri::command]
pub fn get_config(state: State<'_, Arc<AppState>>) -> Result<AppConfig, AppError> {
    Ok(state.current_config())
}

/// 15. Applies a partial config patch, persists atomically, and broadcasts `btype://config-updated`.
#[tauri::command]
pub async fn update_config(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    patch: AppConfigPatch,
) -> Result<AppConfig, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.apply_config_patch(&app, patch)).await
}

/// 16. Reports OS, display server, active injector tier, Wayland portal status, and GPU settings.
#[tauri::command]
pub async fn get_platform_capabilities() -> PlatformCapabilitiesDto {
    tauri::async_runtime::spawn_blocking(probe_platform_capabilities)
        .await
        .unwrap_or_else(|_| probe_platform_capabilities())
}

/// 17. Queries SQLite FTS5 transcript history with Persian/Arabic/digit folding.
#[tauri::command]
pub async fn list_history(
    state: State<'_, Arc<AppState>>,
    query: Option<HistoryQuery>,
) -> Result<Vec<HistoryItem>, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.history.list(&query.unwrap_or_default())).await
}

/// 18. Saves a transcript entry into SQLite FTS5 history.
#[tauri::command]
pub async fn save_history_item(
    state: State<'_, Arc<AppState>>,
    input: SaveHistoryItemInput,
) -> Result<HistoryItem, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.history.save_item(input)).await
}

/// 19. Soft-deletes a history record so the Studio undo toast can restore it.
#[tauri::command]
pub async fn delete_history_item(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || {
        let deleted = state.history.delete_item(&id)?;
        if !deleted {
            return Err(AppError::NotFound(format!("history item '{id}' not found")));
        }
        Ok(())
    })
    .await
}

/// 20. Restores a previously soft-deleted history record (undo toast).
#[tauri::command]
pub async fn restore_history_item(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<HistoryItem, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || {
        state
            .history
            .restore_item(&id)?
            .ok_or_else(|| AppError::NotFound(format!("history item '{id}' not found")))
    })
    .await
}

/// 21. Exports matching non-deleted transcript history as `.txt`, `.md`, or `.json` text.
#[tauri::command]
pub async fn export_history(
    state: State<'_, Arc<AppState>>,
    format: ExportFormat,
    query: Option<HistoryQuery>,
) -> Result<String, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || {
        let exported = state
            .history
            .export(format, &query.unwrap_or_default(), None)?;
        Ok(exported.content)
    })
    .await
}

/// 22. Toggles overlay cursor-event pass-through for manual screen repositioning.
#[tauri::command]
pub fn set_overlay_drag_mode(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    unlocked: bool,
) -> Result<(), AppError> {
    state.set_overlay_drag_mode(&app, unlocked)
}

/// 23. Hides the frameless overlay window once its WebGL2 dissolve animation finishes.
#[tauri::command]
pub fn hide_overlay_window(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    state.hide_overlay_if_idle(&app);
    Ok(())
}

/// 24. Permanently clears all transcripts from local SQLite history.
#[tauri::command]
pub async fn clear_history(state: State<'_, Arc<AppState>>) -> Result<usize, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.history.clear_all()).await
}

/// 25. Resets persistent user configuration back to factory defaults.
#[tauri::command]
pub async fn reset_config(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<AppConfig, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || state.reset_config(&app)).await
}

/// 26. Evaluates `PersianPostProcessor` on sample or Studio text using an optional config override.
#[tauri::command]
pub fn preview_postproc(
    state: State<'_, Arc<AppState>>,
    text: String,
    config: Option<voice_core::PostProcConfig>,
) -> Result<PostProcPreviewDto, AppError> {
    let cfg = config.unwrap_or_else(|| state.current_config().stt.to_postproc_config());
    let result = voice_core::PersianPostProcessor::new(cfg).process_utterance(&text);
    Ok(PostProcPreviewDto {
        raw: result.raw,
        formatted: result.formatted,
        applied_commands: result.applied_commands,
    })
}

/// 27. Returns whether native user-level Launch-at-Login autostart is currently enabled.
#[tauri::command]
pub async fn get_autostart_enabled() -> Result<bool, AppError> {
    run_blocking(|| Ok(crate::autostart::is_enabled())).await
}

/// 28. Enables or disables native user-level Launch-at-Login autostart without admin privileges.
#[tauri::command]
pub async fn set_autostart_enabled(enabled: bool) -> Result<bool, AppError> {
    run_blocking(move || crate::autostart::set_enabled(enabled)).await
}

/// 29. Returns live global shortcut registration health, active backend, and remediation hints.
#[tauri::command]
pub fn get_shortcut_status() -> ShortcutStatusDto {
    crate::hotkeys::current_shortcut_status()
}

/// 30. Re-registers the configured global shortcut and returns fresh registration status.
#[tauri::command]
pub async fn retry_shortcut_registration(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<ShortcutStatusDto, AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || {
        let cfg = state.current_config();
        Ok(crate::hotkeys::register_shortcuts(&app, &cfg.shortcuts))
    })
    .await
}

/// 31. Temporarily pauses or resumes global shortcut triggers while Studio records a keybind.
#[tauri::command]
pub async fn set_shortcut_capture_paused(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    paused: bool,
) -> Result<(), AppError> {
    let state = Arc::clone(&*state);
    run_blocking(move || {
        let cfg = state.current_config();
        crate::hotkeys::set_capture_paused_with_app(&app, &cfg.shortcuts, paused);
        Ok(())
    })
    .await
}

/// 32. Enables real-backend shortcut verification mode (emits `btype://shortcut-test-event`
/// without opening the microphone) and returns current registration status.
#[tauri::command]
pub async fn start_shortcut_test(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<ShortcutStatusDto, AppError> {
    let token = crate::hotkeys::begin_test_session();
    let state = Arc::clone(&*state);
    run_blocking(move || {
        let cfg = state.current_config();
        Ok(crate::hotkeys::start_test_session_if_current(
            &app,
            &cfg.shortcuts,
            token,
        ))
    })
    .await
}

/// 33. Exits shortcut verification mode and restores normal dictation dispatch.
#[tauri::command]
pub fn stop_shortcut_test() -> Result<(), AppError> {
    crate::hotkeys::stop_test_mode();
    Ok(())
}

/// 34. Returns the cached update-check result from the current session, if any.
#[tauri::command]
pub fn get_update_status() -> Option<UpdateInfoDto> {
    crate::updater::last_update_info()
}

/// 35. Queries GitHub Releases for a newer Btype version matching this installation type.
#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateInfoDto, AppError> {
    run_blocking(crate::updater::check_for_updates).await
}

/// 36. Downloads, verifies (SHA-256), installs, and relaunches the latest Btype release.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<String, AppError> {
    run_blocking(move || crate::updater::install_latest_update(&app)).await
}
