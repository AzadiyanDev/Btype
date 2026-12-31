//! Universal cross-platform in-app auto-updater for Btype.
//!
//! Checks GitHub Releases (`AzadiyanDev/Btype`), verifies downloaded packages with SHA-256
//! against release `SHA256SUMS-*.txt` when published, emits live `btype://update-progress`
//! events, and performs seamless in-place updates + auto-relaunch across:
//! - Windows NSIS (`.exe`) & WiX (`.msi`)
//! - Linux AppImage (`.AppImage`)
//! - Linux Fedora/RHEL/Nobara (`.rpm` via `pkexec dnf`)
//! - Linux Ubuntu/Debian/Pop!_OS (`.deb` via `pkexec apt-get`)

use crate::error::AppError;
use crate::AppState;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT_UPDATE_PROGRESS: &str = "btype://update-progress";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/AzadiyanDev/Btype/releases/latest";
const GITHUB_RELEASES_PAGE: &str = "https://github.com/AzadiyanDev/Btype/releases/latest";

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static UPDATE_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static LAST_UPDATE_INFO: OnceLock<RwLock<Option<UpdateInfoDto>>> = OnceLock::new();

fn last_info_store() -> &'static RwLock<Option<UpdateInfoDto>> {
    LAST_UPDATE_INFO.get_or_init(|| RwLock::new(None))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    WindowsNsis,
    WindowsMsi,
    LinuxAppimage,
    LinuxRpm,
    LinuxDeb,
    Manual,
}

impl InstallKind {
    pub fn supports_auto_install(self) -> bool {
        !matches!(self, Self::Manual)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfoDto {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_name: String,
    pub release_notes: String,
    pub release_url: String,
    pub published_at: Option<String>,
    pub install_kind: InstallKind,
    pub auto_install_supported: bool,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size_bytes: u64,
    pub checksum_url: Option<String>,
    pub checked_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressDto {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Returns the cached result from the most recent update check (if any).
pub fn last_update_info() -> Option<UpdateInfoDto> {
    last_info_store().read().ok().and_then(|g| g.clone())
}

fn store_update_info(info: &UpdateInfoDto) {
    if let Ok(mut guard) = last_info_store().write() {
        *guard = Some(info.clone());
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Parses a semantic version string (`v1.2.0` or `1.2.0`, ignoring build/prerelease suffix).
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` strictly when `latest` is a higher semantic version than `current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Validates that an updater download URL uses HTTPS and points strictly to GitHub hosts.
pub fn is_allowed_download_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        host.as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    )
}

/// Parses a `SHA256SUMS` file and returns the 64-char lowercase hex digest matching `target_name`.
pub fn lookup_sha256_for_asset(sums_text: &str, target_name: &str) -> Option<String> {
    let target_lower = target_name.trim().to_ascii_lowercase();
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((hash, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let filename_raw = rest.trim();
        if filename_raw.is_empty() {
            continue;
        }
        let filename = filename_raw.trim_start_matches('*');
        let base = filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(filename)
            .to_ascii_lowercase();
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && base == target_lower
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Detects how Btype is installed on the current machine so the updater selects the exact
/// native package format (`.exe`, `.msi`, `.AppImage`, `.rpm`, `.deb`, or `manual`).
pub fn detect_install_kind() -> InstallKind {
    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = std::env::current_exe() {
            let lower = exe.to_string_lossy().to_ascii_lowercase();
            if lower.contains("\\target\\debug\\") || lower.contains("\\target\\release\\") {
                return InstallKind::Manual;
            }
            if let Some(dir) = exe.parent() {
                if dir.join("uninstall.exe").is_file() {
                    return InstallKind::WindowsNsis;
                }
                if lower.contains("\\program files\\") {
                    return InstallKind::WindowsMsi;
                }
            }
        }
        InstallKind::WindowsNsis
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            let trimmed = appimage.trim();
            if !trimmed.is_empty() && Path::new(trimmed).is_file() {
                return InstallKind::LinuxAppimage;
            }
        }

        if let Ok(exe) = std::env::current_exe() {
            let exe_str = exe.to_string_lossy();
            if exe_str.contains("/target/debug/") || exe_str.contains("/target/release/") {
                return InstallKind::Manual;
            }
            if Command::new("rpm")
                .args(["-qf", exe_str.as_ref()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return InstallKind::LinuxRpm;
            }
            if Command::new("dpkg")
                .args(["-S", exe_str.as_ref()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return InstallKind::LinuxDeb;
            }
        }

        InstallKind::Manual
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        InstallKind::Manual
    }
}

fn select_asset_for_kind(
    assets: &[GithubAsset],
    kind: InstallKind,
) -> Option<&GithubAsset> {
    let find_ext = |ext: &str| {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(ext))
    };

    match kind {
        InstallKind::WindowsNsis => find_ext("-setup.exe")
            .or_else(|| find_ext(".exe"))
            .or_else(|| find_ext(".msi")),
        InstallKind::WindowsMsi => find_ext(".msi")
            .or_else(|| find_ext("-setup.exe"))
            .or_else(|| find_ext(".exe")),
        InstallKind::LinuxAppimage => find_ext(".appimage"),
        InstallKind::LinuxRpm => find_ext(".rpm"),
        InstallKind::LinuxDeb => find_ext(".deb"),
        InstallKind::Manual => {
            #[cfg(target_os = "windows")]
            {
                find_ext("-setup.exe").or_else(|| find_ext(".msi"))
            }
            #[cfg(target_os = "linux")]
            {
                if Path::new("/etc/fedora-release").exists()
                    || Path::new("/etc/redhat-release").exists()
                {
                    find_ext(".rpm").or_else(|| find_ext(".appimage"))
                } else if Path::new("/etc/debian_version").exists() {
                    find_ext(".deb").or_else(|| find_ext(".appimage"))
                } else {
                    find_ext(".appimage")
                        .or_else(|| find_ext(".rpm"))
                        .or_else(|| find_ext(".deb"))
                }
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            {
                assets.first()
            }
        }
    }
}

fn select_checksum_asset(assets: &[GithubAsset], kind: InstallKind) -> Option<&GithubAsset> {
    let preferred = match kind {
        InstallKind::WindowsNsis | InstallKind::WindowsMsi => "sha256sums-windows.txt",
        InstallKind::LinuxAppimage | InstallKind::LinuxRpm | InstallKind::LinuxDeb => {
            "sha256sums-linux.txt"
        }
        InstallKind::Manual => {
            if cfg!(target_os = "windows") {
                "sha256sums-windows.txt"
            } else {
                "sha256sums-linux.txt"
            }
        }
    };
    assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(preferred))
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case("sha256sums.txt"))
        })
}

fn http_get_text(url: &str, accept_github_json: bool) -> Result<String, AppError> {
    let clean_url = url.trim();
    if !is_allowed_download_url(clean_url) {
        return Err(AppError::Config(format!(
            "blocked disallowed update URL: {url}"
        )));
    }

    let user_agent = format!("Btype/{CURRENT_VERSION}");
    let mut cmd = Command::new(curl_binary());
    cmd.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--tlsv1.2",
        "--connect-timeout",
        "10",
        "--max-time",
        "20",
        "-H",
        &format!("User-Agent: {user_agent}"),
    ]);
    if accept_github_json {
        cmd.args(["-H", "Accept: application/vnd.github+json"]);
    }
    cmd.arg(clean_url);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd.output();
    match output {
        Ok(out) if out.status.success() => String::from_utf8(out.stdout)
            .map_err(|e| AppError::Config(format!("invalid UTF-8 update response: {e}"))),
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(AppError::Config(if stderr.is_empty() {
                "Unable to reach GitHub Releases — check your internet connection.".into()
            } else {
                format!("Update check failed: {stderr}")
            }))
        }
        Err(_) => {
            #[cfg(target_os = "linux")]
            {
                python_http_get_text(url, &user_agent, accept_github_json)
            }
            #[cfg(not(target_os = "linux"))]
            {
                Err(AppError::Config(
                    "System curl.exe is unavailable for update checks.".into(),
                ))
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn python_http_get_text(
    url: &str,
    user_agent: &str,
    accept_github_json: bool,
) -> Result<String, AppError> {
    const SCRIPT: &str = r#"
import sys, urllib.request
url, ua, accept = sys.argv[1], sys.argv[2], sys.argv[3]
headers = {"User-Agent": ua}
if accept:
    headers["Accept"] = accept
req = urllib.request.Request(url, headers=headers)
with urllib.request.urlopen(req, timeout=15) as resp:
    sys.stdout.write(resp.read().decode("utf-8"))
"#;
    let accept = if accept_github_json {
        "application/vnd.github+json"
    } else {
        ""
    };
    let out = Command::new("python3")
        .args(["-c", SCRIPT, url, user_agent, accept])
        .output()
        .map_err(|e| AppError::Config(format!("update check failed: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(AppError::Config(format!("update check failed: {err}")));
    }
    String::from_utf8(out.stdout)
        .map_err(|e| AppError::Config(format!("invalid UTF-8 update response: {e}")))
}

fn curl_binary() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "curl.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "curl"
    }
}

/// Queries GitHub Releases for the latest Btype version and caches the result.
pub fn check_for_updates() -> Result<UpdateInfoDto, AppError> {
    let body = http_get_text(GITHUB_LATEST_RELEASE_URL, true)?;
    let release: GithubRelease = serde_json::from_str(&body)
        .map_err(|e| AppError::Config(format!("failed to parse GitHub release metadata: {e}")))?;

    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let kind = detect_install_kind();
    let update_available =
        !release.draft && !release.prerelease && is_newer_version(CURRENT_VERSION, &latest_version);

    let asset = select_asset_for_kind(&release.assets, kind);
    let checksum_asset = select_checksum_asset(&release.assets, kind);

    let info = UpdateInfoDto {
        current_version: CURRENT_VERSION.to_string(),
        latest_version,
        update_available,
        release_name: release
            .name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| release.tag_name.clone()),
        release_notes: release.body.unwrap_or_default(),
        release_url: release
            .html_url
            .filter(|u| is_allowed_download_url(u))
            .unwrap_or_else(|| GITHUB_RELEASES_PAGE.to_string()),
        published_at: release.published_at,
        install_kind: kind,
        auto_install_supported: kind.supports_auto_install() && asset.is_some(),
        asset_name: asset.map(|a| a.name.clone()),
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        asset_size_bytes: asset.map(|a| a.size).unwrap_or(0),
        checksum_url: checksum_asset.map(|a| a.browser_download_url.clone()),
        checked_at_ms: now_unix_ms(),
    };

    store_update_info(&info);
    Ok(info)
}

fn emit_progress(
    app: &AppHandle,
    stage: &str,
    downloaded_bytes: u64,
    total_bytes: u64,
    message: impl Into<String>,
) {
    let percent = if let Some(p) = downloaded_bytes.saturating_mul(100).checked_div(total_bytes) {
        p.min(100) as u8
    } else if stage == "verifying" || stage == "installing" || stage == "restarting" {
        100
    } else {
        0
    };
    let _ = app.emit(
        EVENT_UPDATE_PROGRESS,
        UpdateProgressDto {
            stage: stage.to_string(),
            downloaded_bytes,
            total_bytes,
            percent,
            message: message.into(),
        },
    );
}

fn updates_cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("btype")
        .join("updates")
}

fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("btype-update");
    let cleaned: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cleaned.is_empty() || cleaned.starts_with('.') {
        "btype-update.bin".to_string()
    } else {
        cleaned
    }
}

fn download_with_progress(
    app: &AppHandle,
    url: &str,
    dest_path: &Path,
    expected_total_bytes: u64,
) -> Result<(), AppError> {
    let clean_url = url.trim();
    if !is_allowed_download_url(clean_url) {
        return Err(AppError::Config(format!(
            "refused non-GitHub download URL: {url}"
        )));
    }
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let part_path = dest_path.with_extension("part");
    let _ = fs::remove_file(&part_path);

    let user_agent = format!("Btype/{CURRENT_VERSION}");
    let mut cmd = Command::new(curl_binary());
    cmd.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--tlsv1.2",
        "--connect-timeout",
        "15",
        "--max-time",
        "900",
        "-H",
        &format!("User-Agent: {user_agent}"),
        "-o",
    ]);
    cmd.arg(&part_path);
    cmd.arg(clean_url);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::Config(format!("failed to start update download: {e}")))?;

    emit_progress(app, "downloading", 0, expected_total_bytes, "Downloading update...");

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                let downloaded = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
                emit_progress(
                    app,
                    "downloading",
                    downloaded,
                    expected_total_bytes,
                    "Downloading update...",
                );
                thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = fs::remove_file(&part_path);
                return Err(AppError::Io(e));
            }
        }
    };

    if !status.success() {
        let mut err_buf = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut err_buf);
        }
        let _ = fs::remove_file(&part_path);
        return Err(AppError::Config(format!(
            "Update download failed: {}",
            err_buf.trim()
        )));
    }

    let final_size = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if final_size == 0 {
        let _ = fs::remove_file(&part_path);
        return Err(AppError::Config("Downloaded update file was empty.".into()));
    }
    emit_progress(
        app,
        "downloading",
        final_size,
        expected_total_bytes.max(final_size),
        "Download complete",
    );

    let _ = fs::remove_file(dest_path);
    fs::rename(&part_path, dest_path)?;
    Ok(())
}

fn sha256_file_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

/// Downloads, verifies (SHA-256), installs, and relaunches the latest Btype release.
pub fn install_latest_update(app: &AppHandle) -> Result<String, AppError> {
    if UPDATE_IN_PROGRESS.swap(true, Ordering::AcqRel) {
        return Err(AppError::Config(
            "An update is already in progress.".into(),
        ));
    }

    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            UPDATE_IN_PROGRESS.store(false, Ordering::Release);
        }
    }
    let _reset = ResetGuard;

    let info = match last_update_info() {
        Some(cached) if cached.update_available => cached,
        _ => check_for_updates()?,
    };

    if !info.update_available {
        return Ok(format!(
            "Btype v{} is already up to date.",
            info.current_version
        ));
    }

    let Some(asset_url) = info.asset_url.as_deref() else {
        return Err(AppError::Config(
            "No matching installer was found in the latest GitHub release.".into(),
        ));
    };
    let asset_name = info
        .asset_name
        .as_deref()
        .unwrap_or("btype-update-installer");
    let safe_name = sanitize_filename(asset_name);

    let dest_path = updates_cache_dir().join(&safe_name);
    download_with_progress(app, asset_url, &dest_path, info.asset_size_bytes)?;

    // Fail-closed SHA-256 verification whenever release checksums are published.
    if let Some(sums_url) = info.checksum_url.as_deref() {
        emit_progress(
            app,
            "verifying",
            info.asset_size_bytes,
            info.asset_size_bytes,
            "Verifying SHA-256 checksum...",
        );
        let sums_text = match http_get_text(sums_url, false) {
            Ok(text) => text,
            Err(err) => {
                let _ = fs::remove_file(&dest_path);
                return Err(AppError::Config(format!(
                    "Failed to download SHA-256 checksums for verification: {err}"
                )));
            }
        };
        let Some(expected_hash) = lookup_sha256_for_asset(&sums_text, asset_name) else {
            let _ = fs::remove_file(&dest_path);
            return Err(AppError::Config(format!(
                "SHA-256 checksum entry missing for {asset_name}; update aborted for safety."
            )));
        };
        let actual_hash = sha256_file_hex(&dest_path)?;
        if actual_hash != expected_hash {
            let _ = fs::remove_file(&dest_path);
            return Err(AppError::Config(format!(
                "SHA-256 checksum mismatch for {asset_name} (expected {expected_hash}, got {actual_hash}). Update aborted."
            )));
        }
    }

    emit_progress(
        app,
        "installing",
        info.asset_size_bytes,
        info.asset_size_bytes,
        "Installing update...",
    );

    let result = apply_platform_update(app, info.install_kind, &dest_path, &info.latest_version)?;
    if info.install_kind.supports_auto_install() {
        // Keep `UPDATE_IN_PROGRESS` latched while clean shutdown completes so rapid double-clicks
        // cannot spawn a second installer process during the 250 ms shutdown grace window.
        std::mem::forget(_reset);
    }
    Ok(result)
}

fn apply_platform_update(
    app: &AppHandle,
    kind: InstallKind,
    downloaded_path: &Path,
    version: &str,
) -> Result<String, AppError> {
    match kind {
        #[cfg(target_os = "windows")]
        InstallKind::WindowsNsis | InstallKind::WindowsMsi => {
            apply_windows_update(app, kind, downloaded_path, version)
        }
        #[cfg(target_os = "linux")]
        InstallKind::LinuxAppimage => apply_linux_appimage_update(app, downloaded_path, version),
        #[cfg(target_os = "linux")]
        InstallKind::LinuxRpm => apply_linux_rpm_update(app, downloaded_path, version),
        #[cfg(target_os = "linux")]
        InstallKind::LinuxDeb => apply_linux_deb_update(app, downloaded_path, version),
        _ => Ok(format!(
            "Downloaded v{version} installer to {}",
            downloaded_path.display()
        )),
    }
}

#[cfg(target_os = "windows")]
fn apply_windows_update(
    app: &AppHandle,
    kind: InstallKind,
    downloaded_path: &Path,
    version: &str,
) -> Result<String, AppError> {
    use std::os::windows::process::CommandExt;

    let current_exe = std::env::current_exe()?;
    let pid = std::process::id();

    let script_path = std::env::temp_dir().join(format!(
        "btype-apply-update-{}.ps1",
        uuid::Uuid::now_v7()
    ));

    // Keep the PowerShell script strictly ASCII and pass all filesystem paths via native
    // UTF-16LE process environment variables so spaces, Persian/Unicode usernames, and
    // special characters never break Windows PowerShell 5.1 decoding or quoting.
    let install_cmd = match kind {
        InstallKind::WindowsMsi => {
            "Start-Process -FilePath 'msiexec.exe' -ArgumentList ('/i \"' + $env:BTYPE_UPDATE_INSTALLER + '\" /passive /norestart') -Wait"
        }
        _ => "Start-Process -FilePath $env:BTYPE_UPDATE_INSTALLER -ArgumentList '/S' -Wait",
    };

    let ps_script = format!(
        "$ErrorActionPreference = 'SilentlyContinue'\n\
         Wait-Process -Id {pid} -Timeout 20\n\
         Start-Sleep -Milliseconds 500\n\
         {install_cmd}\n\
         Start-Sleep -Milliseconds 400\n\
         if ($env:BTYPE_UPDATE_EXE -and (Test-Path -LiteralPath $env:BTYPE_UPDATE_EXE)) {{\n\
             Start-Process -FilePath $env:BTYPE_UPDATE_EXE\n\
         }}\n\
         if ($env:BTYPE_UPDATE_INSTALLER) {{\n\
             Remove-Item -LiteralPath $env:BTYPE_UPDATE_INSTALLER -Force\n\
         }}\n\
         Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force\n"
    );

    fs::write(&script_path, ps_script)?;

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path)
        .env("BTYPE_UPDATE_INSTALLER", downloaded_path)
        .env("BTYPE_UPDATE_EXE", &current_exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| AppError::Config(format!("failed to launch Windows updater helper: {e}")))?;

    emit_progress(app, "restarting", 100, 100, "Restarting Btype...");
    schedule_clean_shutdown(app);
    Ok(format!("Installing Btype v{version} and restarting..."))
}

#[cfg(target_os = "linux")]
fn apply_linux_appimage_update(
    app: &AppHandle,
    downloaded_path: &Path,
    version: &str,
) -> Result<String, AppError> {
    use std::os::unix::fs::PermissionsExt;

    let target_str = std::env::var("APPIMAGE").map_err(|_| {
        AppError::Config("APPIMAGE environment variable is not set for AppImage update.".into())
    })?;
    let target_path = PathBuf::from(target_str);
    let staging_path = target_path.with_extension("AppImage.new");

    let stage_res = (|| -> io::Result<()> {
        fs::copy(downloaded_path, &staging_path)?;
        fs::set_permissions(&staging_path, fs::Permissions::from_mode(0o755))?;
        fs::rename(&staging_path, &target_path)?;
        Ok(())
    })();
    if let Err(err) = stage_res {
        let _ = fs::remove_file(&staging_path);
        return Err(AppError::Io(err));
    }
    let _ = fs::remove_file(downloaded_path);

    // Delay relaunch until after the current single-instance lock releases, and clear
    // inherited AppImage FUSE env vars so the updated image mounts cleanly.
    relaunch_linux_binary(&target_path, true);
    emit_progress(app, "restarting", 100, 100, "Restarting Btype...");
    schedule_clean_shutdown(app);
    Ok(format!("Updated AppImage to v{version} and restarting..."))
}

#[cfg(target_os = "linux")]
fn apply_linux_rpm_update(
    app: &AppHandle,
    downloaded_path: &Path,
    version: &str,
) -> Result<String, AppError> {
    let status = if Path::new("/usr/bin/dnf").is_file() {
        Command::new("pkexec")
            .args(["dnf", "install", "-y"])
            .arg(downloaded_path)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| AppError::Config(format!("failed to invoke pkexec dnf: {e}")))?
    } else {
        Command::new("pkexec")
            .args(["rpm", "-Uvh", "--replacepkgs"])
            .arg(downloaded_path)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| AppError::Config(format!("failed to invoke pkexec rpm: {e}")))?
    };

    if !status.success() {
        return Err(AppError::Config(
            "RPM package upgrade was cancelled or failed. Your current version is unchanged.".into(),
        ));
    }

    let _ = fs::remove_file(downloaded_path);
    relaunch_linux_binary(Path::new("/usr/bin/btype"), false);
    emit_progress(app, "restarting", 100, 100, "Restarting Btype...");
    schedule_clean_shutdown(app);
    Ok(format!("Updated Btype to v{version} and restarting..."))
}

#[cfg(target_os = "linux")]
fn apply_linux_deb_update(
    app: &AppHandle,
    downloaded_path: &Path,
    version: &str,
) -> Result<String, AppError> {
    let status = Command::new("pkexec")
        .args(["apt-get", "install", "-y"])
        .arg(downloaded_path)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| AppError::Config(format!("failed to invoke pkexec apt-get: {e}")))?;

    if !status.success() {
        return Err(AppError::Config(
            "DEB package upgrade was cancelled or failed. Your current version is unchanged.".into(),
        ));
    }

    let _ = fs::remove_file(downloaded_path);
    relaunch_linux_binary(Path::new("/usr/bin/btype"), false);
    emit_progress(app, "restarting", 100, 100, "Restarting Btype...");
    schedule_clean_shutdown(app);
    Ok(format!("Updated Btype to v{version} and restarting..."))
}

#[cfg(target_os = "linux")]
fn relaunch_linux_binary(path: &Path, clear_appimage_env: bool) {
    // Pass the target path strictly as positional `$1` (never interpolated into shell code)
    // and wait briefly so the current single-instance lock releases cleanly.
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "sleep 0.8 && exec \"$1\"", "--"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if clear_appimage_env {
        cmd.env_remove("APPIMAGE").env_remove("APPDIR");
    }
    let _ = cmd.spawn();
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn schedule_clean_shutdown(app: &AppHandle) {
    let handle = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(250));
        let state = handle.state::<Arc<AppState>>();
        state.initiate_shutdown(&handle);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_handles_v_prefix_and_ordering() {
        assert_eq!(parse_semver("v1.2.0"), Some((1, 2, 0)));
        assert_eq!(parse_semver("1.1.0"), Some((1, 1, 0)));
        assert_eq!(parse_semver("v2.0.1-rc1"), Some((2, 0, 1)));
        assert_eq!(parse_semver("not-a-version"), None);

        assert!(is_newer_version("1.1.0", "v1.2.0"));
        assert!(is_newer_version("1.1.0", "1.1.1"));
        assert!(is_newer_version("1.9.9", "2.0.0"));
        assert!(!is_newer_version("1.2.0", "v1.2.0"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
    }

    #[test]
    fn download_url_allowlist_permits_only_github_https() {
        assert!(is_allowed_download_url(
            "https://api.github.com/repos/AzadiyanDev/Btype/releases/latest"
        ));
        assert!(is_allowed_download_url(
            "https://github.com/AzadiyanDev/Btype/releases/download/v1.2.0/Btype_1.2.0_x64-setup.exe"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo"
        ));
        assert!(!is_allowed_download_url(
            "http://github.com/AzadiyanDev/Btype/releases/latest"
        ));
        assert!(!is_allowed_download_url("https://evil.example.com/btype.exe"));
        assert!(!is_allowed_download_url("file:///etc/passwd"));
    }

    #[test]
    fn sha256sums_parser_matches_exact_asset_basename() {
        let sums = "\
a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2  Btype_1.2.0_x64-setup.exe
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *Btype-1.2.0-1.x86_64.rpm
";
        assert_eq!(
            lookup_sha256_for_asset(sums, "Btype_1.2.0_x64-setup.exe").as_deref(),
            Some("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2")
        );
        assert_eq!(
            lookup_sha256_for_asset(sums, "Btype-1.2.0-1.x86_64.rpm").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(lookup_sha256_for_asset(sums, "missing.deb"), None);
    }

    #[test]
    fn asset_selector_matches_each_install_kind() {
        let assets = vec![
            GithubAsset {
                name: "Btype_1.2.0_x64-setup.exe".into(),
                browser_download_url: "https://github.com/a".into(),
                size: 100,
            },
            GithubAsset {
                name: "Btype_1.2.0_x64_en-US.msi".into(),
                browser_download_url: "https://github.com/b".into(),
                size: 100,
            },
            GithubAsset {
                name: "Btype_1.2.0_amd64.AppImage".into(),
                browser_download_url: "https://github.com/c".into(),
                size: 100,
            },
            GithubAsset {
                name: "Btype-1.2.0-1.x86_64.rpm".into(),
                browser_download_url: "https://github.com/d".into(),
                size: 100,
            },
            GithubAsset {
                name: "Btype_1.2.0_amd64.deb".into(),
                browser_download_url: "https://github.com/e".into(),
                size: 100,
            },
        ];

        assert_eq!(
            select_asset_for_kind(&assets, InstallKind::WindowsNsis).map(|a| a.name.as_str()),
            Some("Btype_1.2.0_x64-setup.exe")
        );
        assert_eq!(
            select_asset_for_kind(&assets, InstallKind::WindowsMsi).map(|a| a.name.as_str()),
            Some("Btype_1.2.0_x64_en-US.msi")
        );
        assert_eq!(
            select_asset_for_kind(&assets, InstallKind::LinuxAppimage).map(|a| a.name.as_str()),
            Some("Btype_1.2.0_amd64.AppImage")
        );
        assert_eq!(
            select_asset_for_kind(&assets, InstallKind::LinuxRpm).map(|a| a.name.as_str()),
            Some("Btype-1.2.0-1.x86_64.rpm")
        );
        assert_eq!(
            select_asset_for_kind(&assets, InstallKind::LinuxDeb).map(|a| a.name.as_str()),
            Some("Btype_1.2.0_amd64.deb")
        );
    }
}
