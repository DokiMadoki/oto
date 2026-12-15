use crate::keyring_store::KeyringSecretStore;
use chrono::Local;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use voice_flow_core::config::{PersistedState, StyleMode};
use voice_flow_core::models::{list_model_statuses, OfflineModelStatus};
use voice_flow_core::providers::offline::offline_gpu_enabled;
use voice_flow_core::providers::AiClient;
use voice_flow_core::secrets::{SecretStatus, SecretStore};
use voice_flow_platform::audio_capture::AudioRecorder;
use voice_flow_platform::{ActiveAppInfo, AudioDeviceInfo, HotkeyListener};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationPhase {
    Idle,
    Recording,
    Processing,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationStatusPayload {
    pub phase: DictationPhase,
    pub message: String,
    pub active_app: Option<ActiveAppInfo>,
    pub effective_mode: Option<StyleMode>,
    pub active_style_label: Option<String>,
    pub rule_name: Option<String>,
    pub locked: bool,
    pub is_meeting: bool,
    pub started_at_ms: Option<i64>,
    pub last_output: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookStatusDto {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapState {
    pub persisted: PersistedState,
    pub secrets: SecretStatus,
    pub microphones: Vec<AudioDeviceInfo>,
    pub hook_status: HookStatusDto,
    pub logs: Vec<String>,
    pub data_dir: String,
    pub autostart_enabled: bool,
    pub offline_models: Vec<OfflineModelStatus>,
    pub offline_gpu_enabled: bool,
    pub app_version: String,
}

pub struct AppRuntime {
    pub data_path: PathBuf,
    pub models_dir: PathBuf,
    pub persisted: Mutex<PersistedState>,
    pub phase: Mutex<DictationPhase>,
    pub active_app_at_start: Mutex<Option<ActiveAppInfo>>,
    pub style_override: Mutex<Option<(String, StyleMode, Option<String>)>>,
    pub recording_meeting: Mutex<bool>,
    pub media_paused_by_oto: Mutex<bool>,
    pub pill_drag_mode: Mutex<bool>,
    pub recorder: AudioRecorder,
    pub hotkey: Mutex<Option<HotkeyListener>>,
    pub ai: AiClient,
    pub secrets: KeyringSecretStore,
    pub hook_status: Mutex<HookStatusDto>,
    pub logs: Mutex<Vec<String>>,
}

impl AppRuntime {
    pub fn load() -> Self {
        let dirs = ProjectDirs::from("dev", "voiceflow", "VoiceFlow");
        let data_dir = dirs
            .as_ref()
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(".voiceflow")
            });
        let models_dir = dirs
            .as_ref()
            .map(|d| d.data_local_dir().join("models"))
            .unwrap_or_else(|| data_dir.join("models"));

        let _ = fs::create_dir_all(&data_dir);
        let _ = fs::create_dir_all(&models_dir);
        let data_path = data_dir.join("state.json");

        let persisted = fs::read_to_string(&data_path)
            .ok()
            .and_then(|s| serde_json::from_str::<PersistedState>(&s).ok())
            .unwrap_or_default();

        Self {
            data_path,
            models_dir,
            persisted: Mutex::new(persisted),
            phase: Mutex::new(DictationPhase::Idle),
            active_app_at_start: Mutex::new(None),
            style_override: Mutex::new(None),
            recording_meeting: Mutex::new(false),
            media_paused_by_oto: Mutex::new(false),
            pill_drag_mode: Mutex::new(false),
            recorder: AudioRecorder::new(),
            hotkey: Mutex::new(None),
            ai: AiClient::new(),
            secrets: KeyringSecretStore,
            hook_status: Mutex::new(HookStatusDto {
                ok: false,
                message: "Initializing keyboard listener...".to_string(),
            }),
            logs: Mutex::new(Vec::new()),
        }
    }

    pub fn save_persisted(&self) -> Result<(), String> {
        let snapshot = {
            let guard = self
                .persisted
                .lock()
                .map_err(|_| "state lock poisoned".to_string())?;
            serde_json::to_string_pretty(&*guard).map_err(|e| e.to_string())?
        };
        if let Some(parent) = self.data_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&self.data_path, snapshot).map_err(|e| e.to_string())
    }

    pub fn push_log(&self, msg: impl AsRef<str>) -> String {
        let stamp = Local::now().format("%H:%M:%S");
        let line = format!("{stamp}  {}", msg.as_ref().trim());
        if let Ok(mut logs) = self.logs.lock() {
            logs.insert(0, line.clone());
            logs.truncate(50);
        }
        line
    }

    pub fn bootstrap(&self, autostart_enabled: bool) -> Result<BootstrapState, String> {
        let persisted = self
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?
            .clone();
        let secrets = self.secrets.status();
        let microphones = AudioRecorder::list_input_devices().unwrap_or_default();
        let hook_status = self
            .hook_status
            .lock()
            .map(|g| g.clone())
            .unwrap_or(HookStatusDto {
                ok: false,
                message: "Unknown".to_string(),
            });
        let logs = self.logs.lock().map(|g| g.clone()).unwrap_or_default();
        let data_dir = self
            .data_path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        let offline_models = list_model_statuses(&self.models_dir);

        Ok(BootstrapState {
            persisted,
            secrets,
            microphones,
            hook_status,
            logs,
            data_dir,
            autostart_enabled,
            offline_models,
            offline_gpu_enabled: offline_gpu_enabled(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        })
    }
}
