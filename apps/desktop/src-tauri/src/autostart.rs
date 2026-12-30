use crate::error::AppError;
#[cfg(any(target_os = "linux", test))]
use std::fs;
#[cfg(any(target_os = "linux", test))]
use std::io::Write;
#[cfg(any(target_os = "linux", test))]
use std::path::Path;
#[cfg(any(target_os = "linux", test))]
use std::path::PathBuf;

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const VALUE_NAME: &str = "Btype";
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Returns whether user-level Launch-at-Login autostart is currently enabled.
#[cfg(target_os = "linux")]
pub fn is_enabled() -> bool {
    is_enabled_at(&desktop_entry_path())
}

/// Enables or disables user-level Launch-at-Login autostart without admin privileges.
#[cfg(target_os = "linux")]
pub fn set_enabled(enabled: bool) -> Result<bool, AppError> {
    let exe = resolve_linux_exec();
    set_enabled_at(&desktop_entry_path(), enabled, &exe)
}

#[cfg(target_os = "linux")]
fn desktop_entry_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("autostart")
        .join("btype.desktop")
}

#[cfg(any(target_os = "linux", test))]
fn resolve_linux_exec_from(appimage: Option<&str>, installed_path: &Path) -> String {
    if let Some(raw) = appimage {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return trimmed.to_string();
        }
    }
    if installed_path.is_file() {
        if let Some(path_str) = installed_path.to_str() {
            return path_str.to_string();
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(path_str) = exe.to_str() {
            if !path_str.is_empty() {
                return path_str.to_string();
            }
        }
    }
    "btype".to_string()
}

#[cfg(target_os = "linux")]
fn resolve_linux_exec() -> String {
    let appimage = std::env::var("APPIMAGE").ok();
    resolve_linux_exec_from(appimage.as_deref(), Path::new("/usr/bin/btype"))
}

#[cfg(any(target_os = "linux", test))]
fn format_desktop_exec(exe: &str) -> String {
    let needs_quotes = exe.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\''
                    | '\\'
                    | '>'
                    | '<'
                    | '~'
                    | '|'
                    | '&'
                    | ';'
                    | '$'
                    | '*'
                    | '?'
                    | '#'
                    | '('
                    | ')'
                    | '`'
            )
    });
    if needs_quotes {
        let mut escaped = String::with_capacity(exe.len() + 8);
        for ch in exe.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '"' => escaped.push_str("\\\""),
                '$' => escaped.push_str("\\$"),
                '`' => escaped.push_str("\\`"),
                '%' => escaped.push_str("%%"),
                other => escaped.push(other),
            }
        }
        format!("\"{escaped}\" --background")
    } else {
        let escaped = exe.replace('%', "%%");
        format!("{escaped} --background")
    }
}

#[cfg(any(target_os = "linux", test))]
fn render_desktop_entry(exe: &str) -> String {
    let exec_line = format_desktop_exec(exe);
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Btype\n\
         Comment=Offline real-time Persian & English voice-to-text\n\
         Exec={exec_line}\n\
         Icon=btype\n\
         Terminal=false\n\
         Categories=Utility;AudioVideo;\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

#[cfg(any(target_os = "linux", test))]
fn parse_desktop_entry_enabled(contents: &str) -> bool {
    let mut has_exec = false;
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim();
            let val = val.trim();
            if key.eq_ignore_ascii_case("Exec") && !val.is_empty() {
                has_exec = true;
            }
            if key.eq_ignore_ascii_case("Hidden") && val.eq_ignore_ascii_case("true") {
                return false;
            }
            if key.eq_ignore_ascii_case("X-GNOME-Autostart-enabled")
                && val.eq_ignore_ascii_case("false")
            {
                return false;
            }
        }
    }
    has_exec
}

#[cfg(any(target_os = "linux", test))]
fn is_enabled_at(path: &Path) -> bool {
    match fs::read_to_string(path) {
        Ok(contents) => parse_desktop_entry_enabled(&contents),
        Err(_) => false,
    }
}

#[cfg(any(target_os = "linux", test))]
fn set_enabled_at(path: &Path, enabled: bool, exe: &str) -> Result<bool, AppError> {
    if enabled {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = render_desktop_entry(exe);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("btype.desktop");
        let tmp_name = format!(
            "{file_name}.{}.{}.tmp",
            std::process::id(),
            uuid::Uuid::now_v7()
        );
        let tmp_path = match path.parent() {
            Some(parent) => parent.join(tmp_name),
            None => PathBuf::from(tmp_name),
        };
        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            fs::rename(&tmp_path, path)?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(AppError::Io(err));
        }
        Ok(true)
    } else {
        match fs::remove_file(path) {
            Ok(()) => Ok(false),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(AppError::Io(err)),
        }
    }
}

/// Returns whether user-level Launch-at-Login autostart is currently enabled.
#[cfg(target_os = "windows")]
pub fn is_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    Command::new("reg")
        .args(["query", RUN_KEY, "/v", VALUE_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Enables or disables user-level Launch-at-Login autostart without admin privileges.
#[cfg(target_os = "windows")]
pub fn set_enabled(enabled: bool) -> Result<bool, AppError> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    if enabled {
        let exe = std::env::current_exe().map_err(|e| {
            AppError::Config(format!("failed to resolve current executable path: {e}"))
        })?;
        let value = format!("\"{}\" --background", exe.to_string_lossy());
        let output = Command::new("reg")
            .args([
                "add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &value, "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = if stderr.trim().is_empty() {
                String::from_utf8_lossy(&output.stdout).trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            return Err(AppError::Config(format!(
                "failed to enable Windows autostart: {detail}"
            )));
        }
        Ok(true)
    } else {
        let output = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !output.status.success() && is_enabled() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = if stderr.trim().is_empty() {
                String::from_utf8_lossy(&output.stdout).trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            return Err(AppError::Config(format!(
                "failed to disable Windows autostart: {detail}"
            )));
        }
        Ok(false)
    }
}

/// Fallback for unsupported operating systems.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn is_enabled() -> bool {
    false
}

/// Fallback for unsupported operating systems.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn set_enabled(_enabled: bool) -> Result<bool, AppError> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_desktop_entry_generation_parsing_and_toggle_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("btype-autostart-test-{}", uuid::Uuid::now_v7()));
        let desktop_path = dir.join("autostart").join("btype.desktop");

        assert!(!is_enabled_at(&desktop_path));

        let enabled =
            set_enabled_at(&desktop_path, true, "/usr/bin/btype").expect("enable autostart entry");
        assert!(enabled);
        assert!(is_enabled_at(&desktop_path));

        let written = fs::read_to_string(&desktop_path).expect("read desktop entry");
        assert!(written.contains("[Desktop Entry]\n"));
        assert!(written.contains("Name=Btype\n"));
        assert!(written.contains("Exec=/usr/bin/btype --background\n"));
        assert!(written.contains("X-GNOME-Autostart-enabled=true\n"));

        // Hidden=true and X-GNOME-Autostart-enabled=false disable autostart
        fs::write(&desktop_path, format!("{written}Hidden=true\n")).expect("write hidden");
        assert!(!is_enabled_at(&desktop_path));

        fs::write(
            &desktop_path,
            "[Desktop Entry]\nName=Btype\nX-GNOME-Autostart-enabled=false\n",
        )
        .expect("write gnome disabled");
        assert!(!is_enabled_at(&desktop_path));

        // Empty or Exec-less desktop entries are treated as disabled
        assert!(!parse_desktop_entry_enabled(""));
        assert!(!parse_desktop_entry_enabled(
            "[Desktop Entry]\nName=Btype\n"
        ));

        // Comments must not trigger false negatives
        assert!(parse_desktop_entry_enabled(
            "[Desktop Entry]\n# Hidden=true\nExec=/usr/bin/btype --background\n"
        ));

        // Spaces, special FreeDesktop Exec characters ($, `, \, "), and % field codes are escaped
        assert_eq!(
            format_desktop_exec("/opt/My Apps/btype"),
            "\"/opt/My Apps/btype\" --background"
        );
        assert_eq!(
            format_desktop_exec("/opt/100%/btype"),
            "/opt/100%%/btype --background"
        );
        assert_eq!(
            format_desktop_exec("/opt/my $app `v1` 100%/btype"),
            "\"/opt/my \\$app \\`v1\\` 100%%/btype\" --background"
        );

        // APPIMAGE takes precedence over installed binary when present as a real file
        let fake_appimage = dir.join("Btype.AppImage");
        let fake_installed = dir.join("installed-btype");
        fs::write(&fake_appimage, b"appimage").expect("write fake appimage");
        fs::write(&fake_installed, b"bin").expect("write fake installed");
        assert_eq!(
            resolve_linux_exec_from(fake_appimage.to_str(), &fake_installed),
            fake_appimage.to_string_lossy()
        );
        assert_eq!(
            resolve_linux_exec_from(Some(""), &fake_installed),
            fake_installed.to_string_lossy()
        );
        assert_eq!(
            resolve_linux_exec_from(Some("/nonexistent/Btype.AppImage"), &fake_installed),
            fake_installed.to_string_lossy()
        );

        // Disabling removes the file and stays idempotent when already absent
        let disabled =
            set_enabled_at(&desktop_path, false, "/usr/bin/btype").expect("disable autostart");
        assert!(!disabled);
        assert!(!desktop_path.exists());
        assert!(!is_enabled_at(&desktop_path));

        let disabled_again =
            set_enabled_at(&desktop_path, false, "/usr/bin/btype").expect("idempotent disable");
        assert!(!disabled_again);

        let _ = fs::remove_dir_all(&dir);
    }
}
