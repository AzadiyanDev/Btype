use crate::commands::DictationSource;
use crate::config::{AppConfig, AppConfigPatch, InjectionSettingsPatch, SttSettingsPatch};
use crate::error::AppError;
use crate::injector::InjectionMode;
use crate::{open_or_focus_studio, AppState};
use std::sync::{Arc, Mutex};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use voice_core::{DigitPolicy, PipelineState, WritingStyle};

pub const TRAY_ID: &str = "btype-main-tray";

const ICON_IDLE_PNG: &[u8] = include_bytes!("../icons/tray-idle.png");
const ICON_ACTIVE_PNG: &[u8] = include_bytes!("../icons/tray-active.png");

const MENU_TOGGLE_DICTATION: &str = "tray_toggle_dictation";
const MENU_OPEN_STUDIO: &str = "tray_open_studio";
const MENU_MODE_AUTO_TYPE: &str = "tray_mode_auto_type";
const MENU_MODE_CLIPBOARD_SAFE: &str = "tray_mode_clipboard_safe";
const MENU_MODE_OVERLAY_ONLY: &str = "tray_mode_overlay_only";
const MENU_STYLE_STANDARD: &str = "tray_style_standard";
const MENU_STYLE_FORMAL: &str = "tray_style_formal";
const MENU_STYLE_CASUAL: &str = "tray_style_casual";
const MENU_STYLE_CODE: &str = "tray_style_code";
const MENU_QUIT: &str = "tray_quit";

#[derive(Debug, Clone, PartialEq, Eq)]
struct TraySnapshot {
    active: bool,
    error: bool,
    state_label: &'static str,
    toggle_text: String,
    mode: InjectionMode,
    writing_style: WritingStyle,
}

/// Retained tray menu item handles, pre-decoded icon bitmaps, and diff state so runtime
/// transitions avoid repeated PNG decoding and redundant GTK/Win32 tray mutations.
pub struct TrayHandles {
    toggle_item: MenuItem<Wry>,
    mode_auto_type: CheckMenuItem<Wry>,
    mode_clipboard_safe: CheckMenuItem<Wry>,
    mode_overlay_only: CheckMenuItem<Wry>,
    style_standard: CheckMenuItem<Wry>,
    style_formal: CheckMenuItem<Wry>,
    style_casual: CheckMenuItem<Wry>,
    style_code: CheckMenuItem<Wry>,
    icon_idle: Image<'static>,
    icon_active: Image<'static>,
    last_applied: Mutex<Option<TraySnapshot>>,
}

impl TrayHandles {
    /// Clears the cached diff snapshot so the next `sync_tray_state` re-asserts OS menu checkmarks
    /// (needed when a user clicks an already-checked native `CheckMenuItem`, which toggles it off).
    pub fn invalidate_snapshot(&self) {
        if let Ok(mut guard) = self.last_applied.lock() {
            *guard = None;
        }
    }
}

fn writing_style_preset_patch(style: WritingStyle) -> SttSettingsPatch {
    match style {
        WritingStyle::Standard => SttSettingsPatch {
            writing_style: Some(WritingStyle::Standard),
            zwnj_enabled: Some(true),
            zwnj_ast_after_he: Some(true),
            persian_compounds_enabled: Some(true),
            persian_punctuation_enabled: Some(true),
            digit_policy: Some(DigitPolicy::PreserveModel),
            auto_capitalize_enabled: Some(true),
            english_contractions_enabled: Some(true),
            tech_vocabulary_enabled: Some(true),
            auto_end_punctuation: Some(false),
            remove_filler_words: Some(false),
            ..Default::default()
        },
        WritingStyle::Formal => SttSettingsPatch {
            writing_style: Some(WritingStyle::Formal),
            zwnj_enabled: Some(true),
            zwnj_ast_after_he: Some(true),
            persian_compounds_enabled: Some(true),
            persian_punctuation_enabled: Some(true),
            digit_policy: Some(DigitPolicy::PreserveModel),
            auto_capitalize_enabled: Some(true),
            english_contractions_enabled: Some(true),
            tech_vocabulary_enabled: Some(true),
            auto_end_punctuation: Some(true),
            remove_filler_words: Some(true),
            ..Default::default()
        },
        WritingStyle::Casual => SttSettingsPatch {
            writing_style: Some(WritingStyle::Casual),
            zwnj_enabled: Some(true),
            zwnj_ast_after_he: Some(true),
            persian_compounds_enabled: Some(true),
            persian_punctuation_enabled: Some(true),
            digit_policy: Some(DigitPolicy::PreserveModel),
            auto_capitalize_enabled: Some(false),
            english_contractions_enabled: Some(true),
            tech_vocabulary_enabled: Some(true),
            auto_end_punctuation: Some(false),
            remove_filler_words: Some(false),
            ..Default::default()
        },
        WritingStyle::Code => SttSettingsPatch {
            writing_style: Some(WritingStyle::Code),
            zwnj_enabled: Some(true),
            zwnj_ast_after_he: Some(true),
            persian_compounds_enabled: Some(false),
            persian_punctuation_enabled: Some(false),
            digit_policy: Some(DigitPolicy::AsciiDigits),
            auto_capitalize_enabled: Some(false),
            english_contractions_enabled: Some(false),
            tech_vocabulary_enabled: Some(true),
            auto_end_punctuation: Some(false),
            remove_filler_words: Some(false),
            ..Default::default()
        },
    }
}

pub fn build_system_tray(app: &AppHandle, config: &AppConfig) -> Result<TrayHandles, AppError> {
    let shortcut_hint = config.shortcuts.active_label();
    let toggle_label = if shortcut_hint.is_empty() {
        "Start Dictation".to_string()
    } else {
        format!("Start Dictation ({shortcut_hint})")
    };

    let toggle_item = MenuItem::with_id(
        app,
        MENU_TOGGLE_DICTATION,
        &toggle_label,
        true,
        None::<&str>,
    )?;
    let open_studio_item =
        MenuItem::with_id(app, MENU_OPEN_STUDIO, "Open Btype", true, None::<&str>)?;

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

    let style_standard = CheckMenuItem::with_id(
        app,
        MENU_STYLE_STANDARD,
        "Standard",
        true,
        config.stt.writing_style == WritingStyle::Standard,
        None::<&str>,
    )?;
    let style_formal = CheckMenuItem::with_id(
        app,
        MENU_STYLE_FORMAL,
        "Formal",
        true,
        config.stt.writing_style == WritingStyle::Formal,
        None::<&str>,
    )?;
    let style_casual = CheckMenuItem::with_id(
        app,
        MENU_STYLE_CASUAL,
        "Casual",
        true,
        config.stt.writing_style == WritingStyle::Casual,
        None::<&str>,
    )?;
    let style_code = CheckMenuItem::with_id(
        app,
        MENU_STYLE_CODE,
        "Code",
        true,
        config.stt.writing_style == WritingStyle::Code,
        None::<&str>,
    )?;

    let style_submenu = Submenu::with_items(
        app,
        "Writing Style",
        true,
        &[&style_standard, &style_formal, &style_casual, &style_code],
    )?;

    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Quit Btype", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &open_studio_item,
            &injection_submenu,
            &style_submenu,
            &separator,
            &quit_item,
        ],
    )?;

    // Decode both PNG tray icons once at startup and cache owned bitmaps in `TrayHandles`.
    let icon_idle: Image<'static> = Image::from_bytes(ICON_IDLE_PNG)?;
    let icon_active: Image<'static> = Image::from_bytes(ICON_ACTIVE_PNG)?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon_idle.clone())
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
                    state.invalidate_tray_snapshot();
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
                    state.invalidate_tray_snapshot();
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
                    state.invalidate_tray_snapshot();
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
                MENU_STYLE_STANDARD => {
                    state.invalidate_tray_snapshot();
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            stt: Some(writing_style_preset_patch(WritingStyle::Standard)),
                            ..Default::default()
                        },
                    );
                }
                MENU_STYLE_FORMAL => {
                    state.invalidate_tray_snapshot();
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            stt: Some(writing_style_preset_patch(WritingStyle::Formal)),
                            ..Default::default()
                        },
                    );
                }
                MENU_STYLE_CASUAL => {
                    state.invalidate_tray_snapshot();
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            stt: Some(writing_style_preset_patch(WritingStyle::Casual)),
                            ..Default::default()
                        },
                    );
                }
                MENU_STYLE_CODE => {
                    state.invalidate_tray_snapshot();
                    let _ = state.apply_config_patch(
                        app_handle,
                        AppConfigPatch {
                            stt: Some(writing_style_preset_patch(WritingStyle::Code)),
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

    let initial_snapshot = TraySnapshot {
        active: false,
        error: false,
        state_label: "Idle",
        toggle_text: toggle_label,
        mode: config.injection.mode,
        writing_style: config.stt.writing_style,
    };

    Ok(TrayHandles {
        toggle_item,
        mode_auto_type,
        mode_clipboard_safe,
        mode_overlay_only,
        style_standard,
        style_formal,
        style_casual,
        style_code,
        icon_idle,
        icon_active,
        last_applied: Mutex::new(Some(initial_snapshot)),
    })
}

/// Synchronizes tray icon artwork, tooltip, Start/Stop text, Injection Mode, and Writing Style
/// checkmarks, diffing against `last_applied` so unchanged properties perform zero OS tray calls.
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
    let error = pipeline_state == PipelineState::Error;
    let state_label = match pipeline_state {
        PipelineState::Idle => "Idle",
        PipelineState::Listening => "Listening",
        PipelineState::Speaking => "Speaking",
        PipelineState::Processing => "Processing",
        PipelineState::Error => "Error",
    };

    let hint = config.shortcuts.active_label();
    let verb = if active {
        "Stop Dictation"
    } else {
        "Start Dictation"
    };
    let toggle_text = if hint.is_empty() {
        verb.to_string()
    } else {
        format!("{verb} ({hint})")
    };
    let mode = config.injection.mode;
    let writing_style = config.stt.writing_style;

    let next = TraySnapshot {
        active,
        error,
        state_label,
        toggle_text,
        mode,
        writing_style,
    };

    let prev = {
        let Ok(mut guard) = handles.last_applied.lock() else {
            return;
        };
        if guard.as_ref() == Some(&next) {
            return;
        }
        guard.replace(next.clone())
    };

    let use_active_icon = next.active || next.error;
    let icon_changed = prev
        .as_ref()
        .map(|p| (p.active || p.error) != use_active_icon)
        .unwrap_or(true);
    let tooltip_changed = prev
        .as_ref()
        .map(|p| p.state_label != next.state_label)
        .unwrap_or(true);
    let text_changed = prev
        .as_ref()
        .map(|p| p.toggle_text != next.toggle_text)
        .unwrap_or(true);
    let mode_changed = prev.as_ref().map(|p| p.mode != next.mode).unwrap_or(true);
    let style_changed = prev
        .as_ref()
        .map(|p| p.writing_style != next.writing_style)
        .unwrap_or(true);

    if icon_changed || tooltip_changed {
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            if icon_changed {
                let img = if use_active_icon {
                    handles.icon_active.clone()
                } else {
                    handles.icon_idle.clone()
                };
                let _ = tray.set_icon(Some(img));
            }
            if tooltip_changed {
                let _ = tray.set_tooltip(Some(format!(
                    "Btype — Offline Voice-to-Text ({})",
                    next.state_label
                )));
            }
        }
    }

    if text_changed {
        let _ = handles.toggle_item.set_text(&next.toggle_text);
    }

    if mode_changed {
        let _ = handles
            .mode_auto_type
            .set_checked(next.mode == InjectionMode::AutoType);
        let _ = handles
            .mode_clipboard_safe
            .set_checked(next.mode == InjectionMode::ClipboardSafe);
        let _ = handles
            .mode_overlay_only
            .set_checked(next.mode == InjectionMode::OverlayOnly);
    }

    if style_changed {
        let _ = handles
            .style_standard
            .set_checked(next.writing_style == WritingStyle::Standard);
        let _ = handles
            .style_formal
            .set_checked(next.writing_style == WritingStyle::Formal);
        let _ = handles
            .style_casual
            .set_checked(next.writing_style == WritingStyle::Casual);
        let _ = handles
            .style_code
            .set_checked(next.writing_style == WritingStyle::Code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_style_preset_patches_match_curated_profiles() {
        let standard = writing_style_preset_patch(WritingStyle::Standard);
        assert_eq!(standard.writing_style, Some(WritingStyle::Standard));
        assert_eq!(standard.zwnj_enabled, Some(true));
        assert_eq!(standard.zwnj_ast_after_he, Some(true));
        assert_eq!(standard.persian_compounds_enabled, Some(true));
        assert_eq!(standard.persian_punctuation_enabled, Some(true));
        assert_eq!(standard.digit_policy, Some(DigitPolicy::PreserveModel));
        assert_eq!(standard.auto_capitalize_enabled, Some(true));
        assert_eq!(standard.english_contractions_enabled, Some(true));
        assert_eq!(standard.tech_vocabulary_enabled, Some(true));
        assert_eq!(standard.auto_end_punctuation, Some(false));
        assert_eq!(standard.remove_filler_words, Some(false));

        let formal = writing_style_preset_patch(WritingStyle::Formal);
        assert_eq!(formal.writing_style, Some(WritingStyle::Formal));
        assert_eq!(formal.zwnj_enabled, Some(true));
        assert_eq!(formal.zwnj_ast_after_he, Some(true));
        assert_eq!(formal.persian_compounds_enabled, Some(true));
        assert_eq!(formal.persian_punctuation_enabled, Some(true));
        assert_eq!(formal.digit_policy, Some(DigitPolicy::PreserveModel));
        assert_eq!(formal.auto_capitalize_enabled, Some(true));
        assert_eq!(formal.english_contractions_enabled, Some(true));
        assert_eq!(formal.tech_vocabulary_enabled, Some(true));
        assert_eq!(formal.auto_end_punctuation, Some(true));
        assert_eq!(formal.remove_filler_words, Some(true));

        let casual = writing_style_preset_patch(WritingStyle::Casual);
        assert_eq!(casual.writing_style, Some(WritingStyle::Casual));
        assert_eq!(casual.zwnj_enabled, Some(true));
        assert_eq!(casual.zwnj_ast_after_he, Some(true));
        assert_eq!(casual.persian_compounds_enabled, Some(true));
        assert_eq!(casual.persian_punctuation_enabled, Some(true));
        assert_eq!(casual.digit_policy, Some(DigitPolicy::PreserveModel));
        assert_eq!(casual.auto_capitalize_enabled, Some(false));
        assert_eq!(casual.english_contractions_enabled, Some(true));
        assert_eq!(casual.tech_vocabulary_enabled, Some(true));
        assert_eq!(casual.auto_end_punctuation, Some(false));
        assert_eq!(casual.remove_filler_words, Some(false));

        let code = writing_style_preset_patch(WritingStyle::Code);
        assert_eq!(code.writing_style, Some(WritingStyle::Code));
        assert_eq!(code.zwnj_enabled, Some(true));
        assert_eq!(code.zwnj_ast_after_he, Some(true));
        assert_eq!(code.persian_compounds_enabled, Some(false));
        assert_eq!(code.persian_punctuation_enabled, Some(false));
        assert_eq!(code.digit_policy, Some(DigitPolicy::AsciiDigits));
        assert_eq!(code.auto_capitalize_enabled, Some(false));
        assert_eq!(code.english_contractions_enabled, Some(false));
        assert_eq!(code.tech_vocabulary_enabled, Some(true));
        assert_eq!(code.auto_end_punctuation, Some(false));
        assert_eq!(code.remove_filler_words, Some(false));
    }
}
