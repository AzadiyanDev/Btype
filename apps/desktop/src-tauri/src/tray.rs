use crate::commands::DictationSource;
use crate::config::{AppConfig, AppConfigPatch, InjectionSettingsPatch};
use crate::error::AppError;
use crate::injector::InjectionMode;
use crate::{open_or_focus_studio, AppState};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use voice_core::PipelineState;

pub const TRAY_ID: &str = "btype-main-tray";

const ICON_IDLE_PNG: &[u8] = include_bytes!("../icons/tray-idle.png");
const ICON_ACTIVE_PNG: &[u8] = include_bytes!("../icons/tray-active.png");

const MENU_TOGGLE_DICTATION: &str = "tray_toggle_dictation";
const MENU_OPEN_STUDIO: &str = "tray_open_studio";
const MENU_MODE_AUTO_TYPE: &str = "tray_mode_auto_type";
const MENU_MODE_CLIPBOARD_SAFE: &str = "tray_mode_clipboard_safe";
const MENU_MODE_OVERLAY_ONLY: &str = "tray_mode_overlay_only";
const MENU_QUIT: &str = "tray_quit";

/// Retained tray menu item handles so runtime state & config changes update labels cleanly.
pub struct TrayHandles {
    toggle_item: MenuItem<Wry>,
    mode_auto_type: CheckMenuItem<Wry>,
    mode_clipboard_safe: CheckMenuItem<Wry>,
    mode_overlay_only: CheckMenuItem<Wry>,
}

pub fn build_system_tray(app: &AppHandle, config: &AppConfig) -> Result<TrayHandles, AppError> {
    let shortcut_hint = config.shortcuts.active_label();
    let toggle_label = if shortcut_hint.is_empty() {
        "Start Dictation".to_string()
    } else {
        format!("Start Dictation ({shortcut_hint})")
    };

    let toggle_item =
        MenuItem::with_id(app, MENU_TOGGLE_DICTATION, toggle_label, true, None::<&str>)?;
    let open_studio_item = MenuItem::with_id(
        app,
        MENU_OPEN_STUDIO,
        "Open Btype",
        true,
        None::<&str>,
    )?;

    let mode_auto_type = CheckMenuItem::with_id(
        app,
        MENU_MODE_AUTO_TYPE,
        "Auto-Type (Live)",
        true,
        config.injection.mode == InjectionMode::AutoType,
        None::<&str>,
    )?;
    let mode_clipboard_safe = CheckMenuItem::with_id(
        app,
        MENU_MODE_CLIPBOARD_SAFE,
        "Clipboard-Safe",
        true,
        config.injection.mode == InjectionMode::ClipboardSafe,
        None::<&str>,
    )?;
    let mode_overlay_only = CheckMenuItem::with_id(
        app,
        MENU_MODE_OVERLAY_ONLY,
        "Overlay-Only",
        true,
        config.injection.mode == InjectionMode::OverlayOnly,
        None::<&str>,
    )?;

    let injection_submenu = Submenu::with_items(
        app,
        "Injection Mode",
        true,
        &[&mode_auto_type, &mode_clipboard_safe, &mode_overlay_only],
    )?;

    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Quit Btype", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &open_studio_item,
            &injection_submenu,
            &separator,
            &quit_item,
        ],
    )?;

    let icon = Image::from_bytes(ICON_IDLE_PNG)?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Btype — Offline Voice-to-Text (Idle)")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| {
            let state = app_handle.state::<Arc<AppState>>();
            match event.id.as_ref() {
                MENU_TOGGLE_DICTATION => {
                    let _ = state.toggle_dictation(app_handle, DictationSource::Tray);
                }
                MENU_OPEN_STUDIO => {
                    let _ = open_or_focus_studio(app_handle);
                }
                MENU_MODE_AUTO_TYPE => {
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            injection: Some(InjectionSettingsPatch {
                                mode: Some(InjectionMode::AutoType),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    );
                }
                MENU_MODE_CLIPBOARD_SAFE => {
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            injection: Some(InjectionSettingsPatch {
                                mode: Some(InjectionMode::ClipboardSafe),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    );
                }
                MENU_MODE_OVERLAY_ONLY => {
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            injection: Some(InjectionSettingsPatch {
                                mode: Some(InjectionMode::OverlayOnly),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    );
                }
                MENU_QUIT => {
                    state.initiate_shutdown(app_handle);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = open_or_focus_studio(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(TrayHandles {
        toggle_item,
        mode_auto_type,
        mode_clipboard_safe,
        mode_overlay_only,
    })
}

/// Synchronizes tray icon artwork, tooltip, Start/Stop text, and Injection Mode checkmarks.
pub fn sync_tray_state(
    app: &AppHandle,
    handles: &TrayHandles,
    pipeline_state: PipelineState,
    config: &AppConfig,
) {
    let active = matches!(
        pipeline_state,
        PipelineState::Listening | PipelineState::Speaking | PipelineState::Processing
    );

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let png_bytes = if active || pipeline_state == PipelineState::Error {
            ICON_ACTIVE_PNG
        } else {
            ICON_IDLE_PNG
        };
        if let Ok(img) = Image::from_bytes(png_bytes) {
            let _ = tray.set_icon(Some(img));
        }
        let state_label = match pipeline_state {
            PipelineState::Idle => "Idle",
            PipelineState::Listening => "Listening",
            PipelineState::Speaking => "Speaking",
            PipelineState::Processing => "Processing",
            PipelineState::Error => "Error",
        };
        let _ = tray.set_tooltip(Some(format!(
            "Btype — Offline Voice-to-Text ({state_label})"
        )));
    }

    let hint = config.shortcuts.active_label();
    let verb = if active {
        "Stop Dictation"
    } else {
        "Start Dictation"
    };
    let text = if hint.is_empty() {
        verb.to_string()
    } else {
        format!("{verb} ({hint})")
    };
    let _ = handles.toggle_item.set_text(text);

    let mode = config.injection.mode;
    let _ = handles
        .mode_auto_type
        .set_checked(mode == InjectionMode::AutoType);
    let _ = handles
        .mode_clipboard_safe
        .set_checked(mode == InjectionMode::ClipboardSafe);
    let _ = handles
        .mode_overlay_only
        .set_checked(mode == InjectionMode::OverlayOnly);
}
