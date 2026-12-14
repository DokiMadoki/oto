use crate::state::{AppRuntime, BootstrapState};
use crate::{
    cancel_recording_flow, emit_bootstrap, emit_log, polish_raw_text, refresh_tray_menu,
    restart_hotkey_listener, start_recording_flow, stop_and_process_flow,
};
use chrono::Utc;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;
use voice_flow_core::audio::{decode_audio_file_to_wav_16k, split_wav_16k_chunks};
use voice_flow_core::config::{
    AppConfig, AppStyleRule, BackupBundle, DictEntry, HistoryEntry, Snippet, StyleMode, UsageRecord,
};
use voice_flow_core::models::{
    delete_model, download_model, list_model_statuses, OfflineModelStatus,
};
use voice_flow_core::pipeline::build_whisper_hint;
use voice_flow_core::providers::offline::clear_cached_model;
use voice_flow_core::secrets::{
    check_key_prefix_warning, sanitize_api_key, SecretKey, SecretStatus, SecretStore,
};
use voice_flow_platform::audio_capture::AudioRecorder;
use voice_flow_platform::{paste_text_preserving_clipboard, AudioDeviceInfo};

#[tauri::command]
pub fn get_bootstrap_state(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
) -> Result<BootstrapState, String> {
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn update_config(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    config: AppConfig,
) -> Result<BootstrapState, String> {
    let (restart_keys, prev_mode, prev_hands, prev_theme, new_theme) = {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let keys_changed = guard.config.hold_keys != config.hold_keys
            || guard.config.style_cycle_keys != config.style_cycle_keys
            || guard.config.hands_free != config.hands_free;
        let prev_mode = guard.config.mode;
        let prev_hands = guard.config.hands_free;
        let prev_theme = guard.config.theme.clone();
        let new_theme = config.theme.clone();
        guard.config = config;
        (keys_changed, prev_mode, prev_hands, prev_theme, new_theme)
    };
    runtime.save_persisted()?;

    if restart_keys || prev_hands != runtime.persisted.lock().map(|g| g.config.hands_free).unwrap_or(true) {
        restart_hotkey_listener(&app, &runtime);
    }
    if prev_mode != runtime.persisted.lock().map(|g| g.config.mode).unwrap_or(prev_mode) {
        refresh_tray_menu(&app, &runtime);
    }
    if prev_theme != new_theme {
        crate::apply_main_window_theme(&app, &new_theme);
    }
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn save_dictionary(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    dictionary: Vec<DictEntry>,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.dictionary = dictionary;
    }
    runtime.save_persisted()?;
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn save_snippets(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    snippets: Vec<Snippet>,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.snippets = snippets;
    }
    runtime.save_persisted()?;
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn save_app_rules(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    app_rules: Vec<AppStyleRule>,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.app_rules = app_rules;
    }
    runtime.save_persisted()?;
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn delete_history_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.history.retain(|h| h.id != id);
    }
    runtime.save_persisted()?;
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn clear_history(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.history.clear();
    }
    runtime.save_persisted()?;
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveKeyResponse {
    pub secrets: SecretStatus,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProgressPayload {
    pub model_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
}

#[tauri::command]
pub fn set_api_key(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    provider: SecretKey,
    value: String,
) -> Result<SaveKeyResponse, String> {
    let clean = sanitize_api_key(&value);
    let warning = check_key_prefix_warning(provider, &clean);
    runtime
        .secrets
        .set(provider, &clean)
        .map_err(|e| e.to_string())?;
    emit_log(
        &app,
        &runtime,
        format!("Saved {} API key in OS credential vault", provider.display_name()),
    );
    emit_bootstrap(&app, &runtime);
    Ok(SaveKeyResponse {
        secrets: runtime.secrets.status(),
        warning,
    })
}

#[tauri::command]
pub async fn test_api_key(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    provider: SecretKey,
) -> Result<String, String> {
    let res = runtime
        .ai
        .test_api_key(provider, &runtime.secrets)
        .await
        .map_err(|e| e.to_string());
    match &res {
        Ok(msg) => emit_log(&app, &runtime, msg),
        Err(err) => emit_log(
            &app,
            &runtime,
            format!("{} key check failed: {err}", provider.display_name()),
        ),
    }
    res
}

#[tauri::command]
pub fn clear_api_key(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    provider: SecretKey,
) -> Result<SecretStatus, String> {
    runtime
        .secrets
        .delete(provider)
        .map_err(|e| e.to_string())?;
    emit_log(
        &app,
        &runtime,
        format!("Removed {} API key from OS credential vault", provider.display_name()),
    );
    emit_bootstrap(&app, &runtime);
    Ok(runtime.secrets.status())
}

#[tauri::command]
pub fn list_microphones() -> Result<Vec<AudioDeviceInfo>, String> {
    AudioRecorder::list_input_devices().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_talk_keys(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    keys: Vec<String>,
) -> Result<BootstrapState, String> {
    if keys.is_empty() {
        return Err("At least one talk key is required".to_string());
    }
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.config.hold_keys = keys.clone();
    }
    runtime.save_persisted()?;
    restart_hotkey_listener(&app, &runtime);
    emit_log(
        &app,
        &runtime,
        format!("Talk shortcut updated to {}", keys.join(" + ")),
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn set_style_cycle_keys(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    keys: Vec<String>,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.config.style_cycle_keys = keys.clone();
    }
    runtime.save_persisted()?;
    restart_hotkey_listener(&app, &runtime);
    emit_log(
        &app,
        &runtime,
        if keys.is_empty() {
            "Quick-style cycle shortcut disabled".to_string()
        } else {
            format!("Quick-style cycle shortcut updated to {}", keys.join(" + "))
        },
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn pause_hotkey_listener(runtime: State<'_, AppRuntime>, paused: bool) -> Result<(), String> {
    if let Ok(guard) = runtime.hotkey.lock() {
        if let Some(listener) = guard.as_ref() {
            listener.set_paused(paused);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn start_manual_recording(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<(), String> {
    start_recording_flow(&app, &runtime, true);
    Ok(())
}

#[tauri::command]
pub fn stop_manual_recording(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<(), String> {
    stop_and_process_flow(&app, &runtime);
    Ok(())
}

#[tauri::command]
pub fn cancel_recording(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<(), String> {
    cancel_recording_flow(&app, &runtime);
    Ok(())
}

#[tauri::command]
pub fn test_paste(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<(), String> {
    repaste_text(app, runtime, "Hello from Oto (音)!".to_string(), Some(3000))
}

#[tauri::command]
pub fn repaste_text(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    text: String,
    delay_ms: Option<u64>,
) -> Result<(), String> {
    let restore = runtime
        .persisted
        .lock()
        .map(|g| g.config.restore_clipboard)
        .unwrap_or(true);
    let wait = delay_ms.unwrap_or(3000).min(10000);
    let app_handle = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(wait));
        let rt: State<'_, AppRuntime> = app_handle.state();
        match paste_text_preserving_clipboard(&text, restore, false) {
            Ok(()) => emit_log(&app_handle, &rt, "Pasted text at cursor"),
            Err(e) => emit_log(&app_handle, &rt, format!("Paste failed: {e}")),
        }
    });
    Ok(())
}

#[tauri::command]
pub fn list_offline_models(runtime: State<'_, AppRuntime>) -> Vec<OfflineModelStatus> {
    list_model_statuses(&runtime.models_dir)
}

#[tauri::command]
pub async fn download_offline_model(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    model_id: String,
) -> Result<BootstrapState, String> {
    emit_log(
        &app,
        &runtime,
        format!("Downloading offline Whisper model '{model_id}'..."),
    );
    let app_for_prog = app.clone();
    let id_for_prog = model_id.clone();
    download_model(runtime.ai.http(), &runtime.models_dir, &model_id, |dl, tot| {
        let pct = if tot > 0 {
            ((dl as f64 / tot as f64) * 100.0).min(100.0) as u8
        } else {
            0
        };
        let _ = app_for_prog.emit(
            "model-download-progress",
            ModelProgressPayload {
                model_id: id_for_prog.clone(),
                downloaded_bytes: dl,
                total_bytes: tot,
                percent: pct,
            },
        );
    })
    .await
    .map_err(|e| e.to_string())?;

    emit_log(
        &app,
        &runtime,
        format!("Downloaded offline Whisper model '{model_id}'"),
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn delete_offline_model(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    model_id: String,
) -> Result<BootstrapState, String> {
    clear_cached_model();
    delete_model(&runtime.models_dir, &model_id).map_err(|e| e.to_string())?;
    emit_log(
        &app,
        &runtime,
        format!("Removed offline Whisper model '{model_id}'"),
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn export_backup(runtime: State<'_, AppRuntime>, path: String) -> Result<(), String> {
    let bundle = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        BackupBundle::from_state(&guard, Utc::now().timestamp_millis())
    };
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Failed to write backup: {e}"))?;
    runtime.push_log(format!("Exported secret-free backup to {path}"));
    Ok(())
}

#[tauri::command]
pub fn import_backup(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    path: String,
) -> Result<BootstrapState, String> {
    let raw = fs::read_to_string(&path).map_err(|e| format!("Failed to read backup: {e}"))?;
    let bundle: BackupBundle =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid backup file: {e}"))?;
    if bundle.schema_version != BackupBundle::CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported backup schema version {}",
            bundle.schema_version
        ));
    }
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        bundle.apply_to_state(&mut guard);
    }
    runtime.save_persisted()?;
    restart_hotkey_listener(&app, &runtime);
    refresh_tray_menu(&app, &runtime);
    emit_log(&app, &runtime, format!("Imported backup from {path}"));
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn set_autostart(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    enabled: bool,
) -> Result<BootstrapState, String> {
    let mgr = app.autolaunch();
    if enabled {
        mgr.enable().map_err(|e| e.to_string())?;
    } else {
        mgr.disable().map_err(|e| e.to_string())?;
    }
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.config.launch_at_startup = enabled;
    }
    runtime.save_persisted()?;
    emit_log(
        &app,
        &runtime,
        if enabled {
            "Enabled launch at Windows startup"
        } else {
            "Disabled launch at Windows startup"
        },
    );
    emit_bootstrap(&app, &runtime);
    let actual = mgr.is_enabled().unwrap_or(enabled);
    runtime.bootstrap(actual)
}

#[tauri::command]
pub async fn repolish_history_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
    mode: StyleMode,
) -> Result<BootstrapState, String> {
    let (raw, config, dict, snippets) = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let entry = guard
            .history
            .iter()
            .find(|h| h.id == id)
            .ok_or_else(|| "History entry not found".to_string())?;
        (
            entry.raw.clone(),
            guard.config.clone(),
            guard.dictionary.clone(),
            guard.snippets.clone(),
        )
    };

    let (polished, _) = polish_raw_text(
        &app, &runtime, &config, &dict, &snippets, &raw, mode, false, None, None,
    )
    .await;

    let out_words = polished.split_whitespace().count();
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(entry) = guard.history.iter_mut().find(|h| h.id == id) {
            entry.output = polished;
            entry.mode = mode;
            entry.words = out_words;
        }
    }
    runtime.save_persisted()?;
    emit_log(
        &app,
        &runtime,
        format!("Re-polished entry into {} style", mode.label()),
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub async fn transcribe_audio_file(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    path: String,
    mode: Option<StyleMode>,
) -> Result<HistoryEntry, String> {
    let file_path = PathBuf::from(&path);
    if !file_path.exists() {
        return Err("Selected audio file does not exist".to_string());
    }
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio")
        .to_string();

    let (config, dict, snippets) = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        (
            guard.config.clone(),
            guard.dictionary.clone(),
            guard.snippets.clone(),
        )
    };
    let effective_mode = mode.unwrap_or(StyleMode::Notes);
    let trim_silence = config.trim_silence;

    emit_log(&app, &runtime, format!("Importing audio file '{file_name}'…"));

    let path_clone = file_path.clone();
    let (wav_bytes, duration_secs) = tokio::task::spawn_blocking(move || {
        decode_audio_file_to_wav_16k(&path_clone, trim_silence)
    })
    .await
    .map_err(|e| format!("Audio decode task failed: {e}"))?
    .map_err(|e| e.to_string())?;

    let chunks = split_wav_16k_chunks(&wav_bytes, 420).map_err(|e| e.to_string())?;
    let hint = build_whisper_hint(&dict, None);
    let mut parts = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let text = runtime
            .ai
            .transcribe(&config, &runtime.secrets, &chunk, &hint, Some(&runtime.models_dir))
            .await
            .map_err(|e| format!("Audio transcription failed: {e}"))?;
        if !text.trim().is_empty() {
            parts.push(text.trim().to_string());
        }
    }

    let raw = parts.join(" ");
    if raw.trim().is_empty() {
        return Err("No speech was detected in that audio file.".to_string());
    }
    let raw_words = raw.split_whitespace().count();

    let (final_text, _) = polish_raw_text(
        &app,
        &runtime,
        &config,
        &dict,
        &snippets,
        &raw,
        effective_mode,
        false,
        None,
        None,
    )
    .await;

    let now_ms = Utc::now().timestamp_millis();
    let entry = HistoryEntry {
        id: Uuid::new_v4().to_string(),
        timestamp_ms: now_ms,
        raw,
        words: final_text.split_whitespace().count(),
        raw_words,
        output: final_text,
        duration_secs,
        mode: effective_mode,
        app_name: Some(file_name.clone()),
        stt_provider: config.stt_provider,
    };

    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.history.insert(0, entry.clone());
        guard.history.truncate(500);
        guard.usage.push(UsageRecord {
            timestamp_ms: now_ms,
            duration_secs,
            provider: config.stt_provider,
        });
        let cutoff = now_ms - 86_400_000;
        guard.usage.retain(|u| u.timestamp_ms >= cutoff);
    }
    runtime.save_persisted()?;
    emit_log(
        &app,
        &runtime,
        format!(
            "Imported '{}' ({:.1}s, {} words, {})",
            file_name,
            duration_secs,
            entry.words,
            effective_mode.label()
        ),
    );
    emit_bootstrap(&app, &runtime);
    Ok(entry)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub configured: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub notes: Option<String>,
}

fn is_valid_github_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !name.is_empty()
        && !name.contains('/')
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn parse_semver(raw: &str) -> (u64, u64, u64) {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next().unwrap_or("");
    let mut nums = core.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    (
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
    )
}

#[tauri::command]
pub async fn check_for_updates(
    runtime: State<'_, AppRuntime>,
) -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let repo = runtime
        .persisted
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?
        .config
        .update_repo
        .trim()
        .to_string();

    if repo.is_empty() {
        return Ok(UpdateCheckResult {
            configured: false,
            current_version,
            latest_version: None,
            update_available: false,
            release_url: None,
            notes: Some("Enter a GitHub repository (owner/repo) above first.".to_string()),
        });
    }

    if !is_valid_github_repo(&repo) {
        return Err("Invalid repository format. Use owner/repo (for example: myname/oto).".to_string());
    }

    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let res = runtime
        .ai
        .http()
        .get(&url)
        .header("User-Agent", format!("Oto/{current_version}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Failed to reach GitHub: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", res.status()));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("Invalid GitHub response: {e}"))?;
    let tag = json["tag_name"].as_str().unwrap_or("").trim().to_string();
    let release_url = json["html_url"].as_str().map(ToString::to_string);
    let notes = json["name"]
        .as_str()
        .or_else(|| json["body"].as_str())
        .map(|s| s.lines().next().unwrap_or("").to_string());

    let latest_clean = tag.trim_start_matches(['v', 'V']).to_string();
    let update_available =
        !latest_clean.is_empty() && parse_semver(&latest_clean) > parse_semver(&current_version);

    Ok(UpdateCheckResult {
        configured: true,
        current_version,
        latest_version: if latest_clean.is_empty() {
            None
        } else {
            Some(latest_clean)
        },
        update_available,
        release_url,
        notes,
    })
}
