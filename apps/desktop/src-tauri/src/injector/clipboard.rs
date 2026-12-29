use sha2::{Digest, Sha256};

/// Snapshot of user clipboard state captured in Step 1 of the 5-step Clipboard-Swap protocol.
#[derive(Debug, Clone)]
pub struct ClipboardSnapshot {
    pub previous_text: Option<String>,
    pub payload_hash: [u8; 32],
}

/// Reasons why Clipboard-Swap refused or failed before modifying user data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardGuardError {
    BinaryOrFileDropPresent,
    AccessFailed(String),
}

/// Computes SHA-256 digest of a UTF-8 string for Step 5 conditional restore verification.
pub fn content_hash(text: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Returns `true` when the reported MIME type list contains non-restorable file-drop
/// or binary-only clipboard content that MUST NOT be clobbered silently.
pub fn has_binary_or_file_drop_mime(mimes: &[&str]) -> bool {
    if mimes.is_empty() {
        return false;
    }

    let mut has_plain_text = false;
    let mut has_file_drop = false;
    let mut has_binary = false;

    for raw in mimes {
        let m = raw.trim().to_ascii_lowercase();
        if m.is_empty() {
            continue;
        }
        if m == "text/uri-list"
            || m == "x-special/gnome-copied-files"
            || m == "application/x-kde-cutselection"
        {
            has_file_drop = true;
        } else if m == "text/plain"
            || m == "text/plain;charset=utf-8"
            || m == "utf8_string"
            || m == "string"
        {
            has_plain_text = true;
        } else if m.starts_with("image/")
            || m == "application/octet-stream"
            || m.starts_with("audio/")
            || m.starts_with("video/")
        {
            has_binary = true;
        }
    }

    // File drops ALWAYS carry file metadata that plain text cannot restore;
    // pure binary/image clipboards without text also must not be clobbered.
    has_file_drop || (has_binary && !has_plain_text)
}

/// Step 5 decision logic: restore original snapshot ONLY when the clipboard still contains
/// our exact injected payload (never overwrite if the user manually copied something new).
pub fn should_restore_clipboard(
    current_text: Option<&str>,
    expected_payload_hash: &[u8; 32],
) -> bool {
    match current_text {
        Some(text) => &content_hash(text) == expected_payload_hash,
        None => false,
    }
}

/// Reads plain UTF-8 text from an existing `arboard::Clipboard`, detecting pure image clipboards.
pub fn snapshot_with_clipboard(
    cb: &mut arboard::Clipboard,
) -> Result<Option<String>, ClipboardGuardError> {
    // A file selection may also offer a plain-text path. Preserve the file metadata
    // even when a native MIME probe (wl-paste or xclip) isn't available.
    if cb.get().file_list().is_ok_and(|files| !files.is_empty()) {
        return Err(ClipboardGuardError::BinaryOrFileDropPresent);
    }
    match cb.get_text() {
        Ok(text) => Ok(Some(text)),
        Err(arboard::Error::ContentNotAvailable) => {
            // Check whether non-restorable binary image data sits on the clipboard
            if cb.get_image().is_ok() {
                return Err(ClipboardGuardError::BinaryOrFileDropPresent);
            }
            Ok(None)
        }
        Err(e) => Err(ClipboardGuardError::AccessFailed(e.to_string())),
    }
}

/// Reads plain UTF-8 text from the OS clipboard via `arboard`, detecting pure image clipboards.
pub fn snapshot_arboard_text() -> Result<Option<String>, ClipboardGuardError> {
    let mut cb =
        arboard::Clipboard::new().map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?;
    snapshot_with_clipboard(&mut cb)
}

/// Writes UTF-8 text using an existing `arboard::Clipboard` (keeping X11 selection owner alive).
pub fn write_text_with_clipboard(
    cb: &mut arboard::Clipboard,
    text: &str,
) -> Result<(), ClipboardGuardError> {
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        cb.set()
            .exclude_from_history()
            .text(text.to_owned())
            .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))
    }

    #[cfg(not(target_os = "linux"))]
    {
        cb.set_text(text.to_owned())
            .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))
    }
}

/// Writes UTF-8 text to the OS clipboard via `arboard`, requesting history exclusion where supported.
pub fn write_text_arboard(text: &str) -> Result<(), ClipboardGuardError> {
    let mut cb =
        arboard::Clipboard::new().map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?;
    write_text_with_clipboard(&mut cb, text)
}

/// Step 5 restore using an existing `arboard::Clipboard` handle with hash guard.
pub fn conditional_restore_with_clipboard(
    cb: &mut arboard::Clipboard,
    snapshot: &ClipboardSnapshot,
) {
    let current = cb.get_text().ok();
    if !should_restore_clipboard(current.as_deref(), &snapshot.payload_hash) {
        return;
    }
    match &snapshot.previous_text {
        Some(prev) => {
            let _ = write_text_with_clipboard(cb, prev);
        }
        None => {
            let _ = cb.clear();
        }
    }
}

/// Clears the clipboard via `arboard` (used when restoring an originally empty clipboard).
pub fn clear_arboard() -> Result<(), ClipboardGuardError> {
    let mut cb =
        arboard::Clipboard::new().map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))?;
    cb.clear()
        .map_err(|e| ClipboardGuardError::AccessFailed(e.to_string()))
}

/// Step 5 restore via `arboard` with hash guard.
pub fn conditional_restore_arboard(snapshot: &ClipboardSnapshot) {
    let current = arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok());
    if !should_restore_clipboard(current.as_deref(), &snapshot.payload_hash) {
        return;
    }
    match &snapshot.previous_text {
        Some(prev) => {
            let _ = write_text_arboard(prev);
        }
        None => {
            let _ = clear_arboard();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_and_file_drop_mime_detection_protects_non_restorable_clipboard() {
        assert!(has_binary_or_file_drop_mime(&[
            "text/uri-list",
            "text/plain;charset=utf-8"
        ]));
        assert!(has_binary_or_file_drop_mime(&[
            "x-special/gnome-copied-files",
            "UTF8_STRING"
        ]));
        assert!(has_binary_or_file_drop_mime(&["image/png"]));
        assert!(has_binary_or_file_drop_mime(&["application/octet-stream"]));

        // Plain text and rich HTML+text are restorable
        assert!(!has_binary_or_file_drop_mime(&[
            "text/plain;charset=utf-8",
            "UTF8_STRING"
        ]));
        assert!(!has_binary_or_file_drop_mime(&["text/html", "text/plain"]));
        assert!(!has_binary_or_file_drop_mime(&[]));
    }

    #[test]
    fn conditional_restore_aborts_if_user_copied_new_text() {
        let injected = "سلام می‌خواهم تست کنم";
        let hash = content_hash(injected);

        // Unchanged clipboard -> safe to restore
        assert!(should_restore_clipboard(Some(injected), &hash));
        // User manually copied something else during settle delay -> DO NOT clobber!
        assert!(!should_restore_clipboard(Some("user manual copy"), &hash));
        assert!(!should_restore_clipboard(None, &hash));
    }
}
