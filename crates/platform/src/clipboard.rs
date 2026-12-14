use crate::PlatformError;
use arboard::Clipboard;

/// Best-effort snapshot of the user's previous text clipboard contents.
#[derive(Debug, Clone, Default)]
pub struct ClipboardSnapshot {
    pub text: Option<String>,
}

/// Capture the current clipboard text (if any) before overwriting it.
pub fn snapshot_text() -> ClipboardSnapshot {
    let text = Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok());
    ClipboardSnapshot { text }
}

/// Read the current clipboard text.
pub fn get_text() -> Result<Option<String>, PlatformError> {
    let mut cb = Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
    match cb.get_text() {
        Ok(s) => Ok(Some(s)),
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(e) => Err(PlatformError::Clipboard(e.to_string())),
    }
}

/// Write plain UTF-8 text to the system clipboard.
pub fn set_text(text: &str) -> Result<(), PlatformError> {
    let mut cb = Clipboard::new().map_err(|e| PlatformError::Clipboard(e.to_string()))?;
    cb.set_text(text.to_string())
        .map_err(|e| PlatformError::Clipboard(e.to_string()))
}

/// Restore a previous clipboard snapshot, only if the clipboard still contains `expected_current`.
pub fn restore_if_unchanged(snapshot: ClipboardSnapshot, expected_current: &str) {
    let Ok(mut cb) = Clipboard::new() else {
        return;
    };
    if let Ok(current) = cb.get_text() {
        if current != expected_current {
            return;
        }
    }
    if let Some(prev) = snapshot.text {
        let _ = cb.set_text(prev);
    } else {
        let _ = cb.clear();
    }
}
