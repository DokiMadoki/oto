pub mod audio_capture;
pub mod clipboard;

#[cfg(windows)]
pub mod win32;
#[cfg(windows)]
pub use win32::*;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors raised by OS integration helpers.
#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("audio error: {0}")]
    Audio(String),

    #[error("clipboard error: {0}")]
    Clipboard(String),

    #[error("hotkey error: {0}")]
    Hotkey(String),

    #[error("input injection error: {0}")]
    Input(String),

    #[error("unsupported on this platform: {0}")]
    Unsupported(&'static str),
}

/// Events emitted by the global talk-key listener.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HotkeyEvent {
    RecordingStart { locked: bool },
    RecordingStop,
    CycleStyle,
    UndoLastPaste,
    HookStatus { ok: bool, message: String },
}

/// Work area bounds (excluding taskbar) of a display monitor in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Information about the currently focused application window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveAppInfo {
    pub process_name: String,
    pub window_title: String,
}

impl From<ActiveAppInfo> for voice_flow_core::pipeline::ActiveAppContext {
    fn from(v: ActiveAppInfo) -> Self {
        Self {
            process_name: v.process_name,
            window_title: v.window_title,
        }
    }
}

/// Input audio device metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// Recorded 16 kHz mono WAV buffer + duration.
#[derive(Debug, Clone)]
pub struct RecordedAudio {
    pub wav_bytes: Vec<u8>,
    pub duration_secs: f64,
}
