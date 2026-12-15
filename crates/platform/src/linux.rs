//! Linux platform integration stub.
//!
//! Architecture notes for Linux implementation:
//! - X11: `x11rb` / `XGrabKey` for global talk-key listening, `xdotool` or XTest (`XTestFakeKeyEvent`)
//!   for paste/copy injection, and `_NET_ACTIVE_WINDOW` / `/proc/<pid>/comm` for active app rules.
//! - Wayland: `ashpd` (`xdg-desktop-portal` GlobalShortcuts portal) for global shortcuts,
//!   `wtype` / `ydotool` for input simulation, and `wl-clipboard` / `arboard` for clipboard access.

use crate::{ActiveAppInfo, HotkeyEvent, MonitorWorkArea, PlatformError};
use std::sync::Arc;

pub fn key_code_to_vk(_code: &str) -> Option<u32> {
    None
}

pub struct HotkeyListener;

impl HotkeyListener {
    pub fn start(
        _hold_keys: &[String],
        _cycle_keys: &[String],
        _undo_keys: &[String],
        _hands_free: bool,
        callback: Arc<dyn Fn(HotkeyEvent) + Send + Sync>,
    ) -> Result<Self, PlatformError> {
        callback(HotkeyEvent::HookStatus {
            ok: false,
            message: "Global hotkey listener not yet implemented on Linux".to_string(),
        });
        Ok(Self)
    }

    pub fn set_paused(&self, _paused: bool) {}

    pub fn reset_recording_state(&self) {}
}

pub fn get_active_app() -> Option<ActiveAppInfo> {
    None
}

pub fn paste_text_preserving_clipboard(
    _text: &str,
    _restore_clipboard: bool,
    _press_enter: bool,
) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported(
        "paste injection is not yet implemented on Linux",
    ))
}

pub fn grab_selection_preserving_clipboard() -> Result<String, PlatformError> {
    Err(PlatformError::Unsupported(
        "selection capture is not yet implemented on Linux",
    ))
}

pub fn apply_window_chrome_theme(_hwnd_isize: isize, _dark: bool, _border_rgb: (u8, u8, u8)) {}

pub fn send_undo() -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported(
        "undo injection is not yet implemented on Linux",
    ))
}

pub fn send_media_play_pause() -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported(
        "media control is not yet implemented on Linux",
    ))
}

pub fn is_system_audio_playing() -> bool {
    false
}

pub fn get_active_monitor_work_area() -> Option<MonitorWorkArea> {
    None
}
