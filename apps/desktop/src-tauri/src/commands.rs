use crate::state::{AppRuntime, BootstrapState};
use crate::{
    cancel_recording_flow, emit_bootstrap, emit_log, flash_pill_toast, polish_raw_text,
    refresh_tray_menu, resolve_style_label, restart_hotkey_listener, set_pill_visible,
    start_meeting_recording_flow, start_recording_flow, stop_and_process_flow,
};
use chrono::Utc;
use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;
use voice_flow_core::audio::decode_audio_file_to_wav_16k;
use voice_flow_core::config::{
    AppConfig, AppStyleRule, BackupBundle, CustomStylePreset, DictEntry, HistoryEntry, Snippet,
    StyleMode, UsageRecord,
};
use voice_flow_core::export::{
    format_entries_markdown, format_entries_txt, format_entry_srt, format_entry_vtt,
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
use voice_flow_platform::{paste_text_preserving_clipboard, send_undo, AudioDeviceInfo};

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
    let (restart_keys, prev_mode, prev_custom_id, prev_hands, prev_theme, new_theme) = {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let keys_changed = guard.config.hold_keys != config.hold_keys
            || guard.config.style_cycle_keys != config.style_cycle_keys
            || guard.config.undo_paste_keys != config.undo_paste_keys
            || guard.config.hands_free != config.hands_free;
        let prev_mode = guard.config.mode;
        let prev_custom_id = guard.config.active_custom_style_id.clone();
        let prev_hands = guard.config.hands_free;
        let prev_theme = guard.config.theme.clone();
        let new_theme = config.theme.clone();
        guard.config = config;
        (
            keys_changed,
            prev_mode,
            prev_custom_id,
            prev_hands,
            prev_theme,
            new_theme,
        )
    };
    runtime.save_persisted()?;

    if restart_keys || prev_hands != runtime.persisted.lock().map(|g| g.config.hands_free).unwrap_or(true) {
        restart_hotkey_listener(&app, &runtime);
    }
    let (new_mode, new_custom_id) = runtime
        .persisted
        .lock()
        .map(|g| (g.config.mode, g.config.active_custom_style_id.clone()))
        .unwrap_or((prev_mode, prev_custom_id.clone()));
    if prev_mode != new_mode || prev_custom_id != new_custom_id {
        if let Ok(mut ov) = runtime.style_override.lock() {
            *ov = None;
        }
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
pub fn save_custom_styles(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    custom_styles: Vec<CustomStylePreset>,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.custom_styles = custom_styles;
        if let Some(active_id) = guard.config.active_custom_style_id.clone() {
            if !guard.custom_styles.iter().any(|c| c.id == active_id) {
                guard.config.active_custom_style_id = None;
            }
        }
    }
    runtime.save_persisted()?;
    refresh_tray_menu(&app, &runtime);
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn toggle_pin_history_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(entry) = guard.history.iter_mut().find(|h| h.id == id) {
            entry.pinned = !entry.pinned;
        }
    }
    runtime.save_persisted()?;
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn add_dictionary_entry(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    from: String,
    to: String,
) -> Result<BootstrapState, String> {
    let f = from.trim().to_string();
    let t = to.trim().to_string();
    if f.is_empty() || t.is_empty() {
        return Err("Both 'heard as' and 'write as' fields are required".to_string());
    }
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(existing) = guard
            .dictionary
            .iter_mut()
            .find(|d| d.from.eq_ignore_ascii_case(&f))
        {
            existing.to = t.clone();
        } else {
            guard.dictionary.insert(0, DictEntry { from: f.clone(), to: t.clone() });
        }
    }
    runtime.save_persisted()?;
    emit_log(&app, &runtime, format!("Added dictionary rule: {f} → {t}"));
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn toggle_archive_history_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<BootstrapState, String> {
    let new_state = {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let entry = guard
            .history
            .iter_mut()
            .find(|h| h.id == id)
            .ok_or_else(|| "History entry not found".to_string())?;
        entry.archived = !entry.archived;
        entry.archived
    };
    runtime.save_persisted()?;
    if !new_state {
        let _ = runtime.cleanup_expired_audio(Utc::now().timestamp_millis());
    }
    emit_log(
        &app,
        &runtime,
        if new_state {
            "Archived recording (exempt from 15-day audio auto-delete)"
        } else {
            "Unarchived recording (15-day audio retention active)"
        },
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn save_meeting_audio(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
    path: String,
) -> Result<(), String> {
    let filename = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard
            .history
            .iter()
            .find(|h| h.id == id)
            .and_then(|h| h.audio_file.clone())
            .ok_or_else(|| "No saved audio file found for this recording.".to_string())?
    };
    let src = runtime
        .recording_path(&filename)
        .ok_or_else(|| "Invalid saved audio filename.".to_string())?;
    if !src.exists() {
        return Err("Saved audio file is no longer on disk.".to_string());
    }
    fs::copy(&src, &path).map_err(|e| format!("Failed to save audio copy: {e}"))?;
    emit_log(&app, &runtime, format!("Saved meeting audio copy to {path}"));
    Ok(())
}

#[tauri::command]
pub fn delete_history_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<BootstrapState, String> {
    let audio_files: Vec<String> = {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let removed: Vec<String> = guard
            .history
            .iter()
            .filter(|h| h.id == id)
            .filter_map(|h| h.audio_file.clone())
            .collect();
        guard.history.retain(|h| h.id != id);
        removed
    };
    for file in audio_files {
        runtime.delete_recording_file(&file);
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
    let audio_files: Vec<String> = {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let files: Vec<String> = guard
            .history
            .iter()
            .filter_map(|h| h.audio_file.clone())
            .collect();
        guard.history.clear();
        files
    };
    for file in audio_files {
        runtime.delete_recording_file(&file);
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
pub async fn test_local_llm(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    base_url: String,
) -> Result<Vec<String>, String> {
    let res = runtime
        .ai
        .list_local_llm_models(&base_url)
        .await
        .map_err(|e| e.to_string());
    match &res {
        Ok(models) => emit_log(
            &app,
            &runtime,
            format!("Connected to Local LLM ({} models found)", models.len()),
        ),
        Err(err) => emit_log(&app, &runtime, format!("Local LLM check failed: {err}")),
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
    #[cfg(windows)]
    for k in &keys {
        if voice_flow_platform::key_code_to_vk(k).is_none() {
            return Err(format!("Unsupported key: {k}"));
        }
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
    #[cfg(windows)]
    for k in &keys {
        if voice_flow_platform::key_code_to_vk(k).is_none() {
            return Err(format!("Unsupported key: {k}"));
        }
    }
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if !keys.is_empty() && (keys == guard.config.hold_keys || keys == guard.config.undo_paste_keys) {
            return Err("Quick-Style shortcut cannot collide with another shortcut".to_string());
        }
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
pub fn set_undo_paste_keys(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    keys: Vec<String>,
) -> Result<BootstrapState, String> {
    #[cfg(windows)]
    for k in &keys {
        if voice_flow_platform::key_code_to_vk(k).is_none() {
            return Err(format!("Unsupported key: {k}"));
        }
    }
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if !keys.is_empty() && (keys == guard.config.hold_keys || keys == guard.config.style_cycle_keys) {
            return Err("Undo Paste shortcut cannot collide with another shortcut".to_string());
        }
        guard.config.undo_paste_keys = keys.clone();
    }
    runtime.save_persisted()?;
    restart_hotkey_listener(&app, &runtime);
    emit_log(
        &app,
        &runtime,
        if keys.is_empty() {
            "Undo last paste shortcut disabled".to_string()
        } else {
            format!("Undo last paste shortcut updated to {}", keys.join(" + "))
        },
    );
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub fn trigger_undo_paste(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    delay_ms: Option<u64>,
) -> Result<(), String> {
    let wait = delay_ms.unwrap_or(3000).min(10000);
    let app_handle = app.clone();
    let _ = &runtime;
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(wait));
        let rt: State<'_, AppRuntime> = app_handle.state();
        match send_undo() {
            Ok(()) => {
                emit_log(&app_handle, &rt, "Undid last paste (Ctrl+Z)");
                flash_pill_toast(&app_handle, "Undid last paste");
            }
            Err(e) => emit_log(&app_handle, &rt, format!("Undo failed: {e}")),
        }
    });
    Ok(())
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
pub fn start_meeting_recording(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<(), String> {
    start_meeting_recording_flow(&app, &runtime);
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
    repaste_text(app, runtime, "Hello from Oto!".to_string(), Some(3000))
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
    custom_style_id: Option<String>,
    repaste_delay_ms: Option<u64>,
) -> Result<BootstrapState, String> {
    let (raw, config, dict, snippets, custom_styles) = {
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
            guard.custom_styles.clone(),
        )
    };

    let (polished, _) = polish_raw_text(
        &app,
        &runtime,
        &config,
        &dict,
        &snippets,
        &custom_styles,
        &raw,
        mode,
        custom_style_id.as_deref(),
        false,
        None,
        None,
        None,
    )
    .await;

    let style_label = resolve_style_label(mode, custom_style_id.as_deref(), &custom_styles);
    let custom_name = if mode == StyleMode::Custom {
        custom_style_id.as_deref().and_then(|cid| {
            custom_styles
                .iter()
                .find(|c| c.id == cid)
                .map(|c| c.name.clone())
        })
    } else {
        None
    };

    let out_words = polished.split_whitespace().count();
    let restore_clip = config.restore_clipboard;
    let paste_copy = polished.clone();
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(entry) = guard.history.iter_mut().find(|h| h.id == id) {
            entry.output = polished;
            entry.mode = mode;
            entry.custom_style_name = custom_name;
            entry.words = out_words;
        }
    }
    runtime.save_persisted()?;
    emit_log(
        &app,
        &runtime,
        format!("Re-polished entry into {style_label} style"),
    );

    if let Some(delay) = repaste_delay_ms {
        let wait = delay.min(10000);
        let app_handle = app.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(wait));
            let rt: State<'_, AppRuntime> = app_handle.state();
            match paste_text_preserving_clipboard(&paste_copy, restore_clip, false) {
                Ok(()) => emit_log(&app_handle, &rt, "Re-polished and pasted at cursor"),
                Err(e) => emit_log(&app_handle, &rt, format!("Re-polish paste failed: {e}")),
            }
        });
    }

    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub async fn resummarize_meeting_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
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

    if config.llm_provider == voice_flow_core::config::LlmProviderKind::None {
        return Err("Enable an AI Cleanup / LLM provider in Settings to summarize meetings.".to_string());
    }

    let expanded = voice_flow_core::pipeline::apply_snippets(
        &voice_flow_core::pipeline::apply_dictionary(&raw, &dict),
        &snippets,
    );
    let notes = crate::summarize_meeting_transcript(
        &runtime.ai,
        &config,
        &runtime.secrets,
        &expanded,
        &dict,
    )
    .await?;
    let final_notes = voice_flow_core::pipeline::apply_dictionary(&notes, &dict);
    let out_words = final_notes.split_whitespace().count();

    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(entry) = guard.history.iter_mut().find(|h| h.id == id) {
            entry.output = final_notes;
            entry.mode = StyleMode::Notes;
            if entry.custom_style_name.is_none()
                && entry.app_name.as_deref() == Some("Meeting Recording")
            {
                entry.custom_style_name = Some("Meeting Notes".to_string());
            }
            entry.words = out_words;
        }
    }
    runtime.save_persisted()?;
    emit_log(&app, &runtime, "Re-summarized meeting notes");
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[tauri::command]
pub async fn retranscribe_meeting_item(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<BootstrapState, String> {
    let (filename, config, dict, snippets) = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        let entry = guard
            .history
            .iter()
            .find(|h| h.id == id)
            .ok_or_else(|| "History entry not found".to_string())?;
        let file = entry
            .audio_file
            .clone()
            .ok_or_else(|| "No saved audio file is available for this meeting.".to_string())?;
        (
            file,
            guard.config.clone(),
            guard.dictionary.clone(),
            guard.snippets.clone(),
        )
    };

    let audio_path = runtime
        .recording_path(&filename)
        .ok_or_else(|| "Invalid saved audio filename.".to_string())?;
    let wav_bytes = fs::read(&audio_path)
        .map_err(|e| format!("Could not read saved meeting audio: {e}"))?;

    emit_log(&app, &runtime, "Re-transcribing saved meeting audio…");
    let raw = crate::transcribe_wav_chunks_with_retry(
        &runtime.ai,
        &config,
        &runtime.secrets,
        &wav_bytes,
        "",
        Some(&runtime.models_dir),
        |idx, total| {
            if total > 1 {
                emit_log(
                    &app,
                    &runtime,
                    format!("Re-transcribing chunk {idx}/{total}…"),
                );
            }
        },
    )
    .await
    .map_err(|e| format!("Meeting re-transcription failed: {e}"))?;

    if raw.trim().is_empty() {
        return Err("No speech was detected in the saved meeting audio.".to_string());
    }

    let expanded = voice_flow_core::pipeline::apply_snippets(
        &voice_flow_core::pipeline::apply_dictionary(&raw, &dict),
        &snippets,
    );
    let final_notes = if config.llm_provider != voice_flow_core::config::LlmProviderKind::None {
        match crate::summarize_meeting_transcript(
            &runtime.ai,
            &config,
            &runtime.secrets,
            &expanded,
            &dict,
        )
        .await
        {
            Ok(notes) => voice_flow_core::pipeline::apply_dictionary(&notes, &dict),
            Err(e) => {
                emit_log(&app, &runtime, format!("Meeting notes fallback: {e}"));
                voice_flow_core::pipeline::basic_cleanup(&expanded)
            }
        }
    } else {
        voice_flow_core::pipeline::basic_cleanup(&expanded)
    };

    let out_words = final_notes.split_whitespace().count();
    let raw_words = raw.split_whitespace().count();
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(entry) = guard.history.iter_mut().find(|h| h.id == id) {
            entry.raw = raw;
            entry.output = final_notes;
            entry.words = out_words;
            entry.raw_words = raw_words;
            entry.stt_provider = config.stt_provider;
        }
    }
    runtime.save_persisted()?;
    emit_log(&app, &runtime, "Re-transcribed and updated meeting notes");
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioImportProgressPayload {
    pub index: usize,
    pub total: usize,
    pub file_name: String,
    pub status: String,
}

async fn transcribe_single_audio_path(
    app: &AppHandle,
    runtime: &AppRuntime,
    path: &str,
    mode: Option<StyleMode>,
    custom_style_id: Option<&str>,
) -> Result<HistoryEntry, String> {
    let file_path = PathBuf::from(path);
    if !file_path.exists() {
        return Err("Selected audio file does not exist".to_string());
    }
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio")
        .to_string();

    let (config, dict, snippets, custom_styles) = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        (
            guard.config.clone(),
            guard.dictionary.clone(),
            guard.snippets.clone(),
            guard.custom_styles.clone(),
        )
    };
    let effective_mode = mode.unwrap_or(StyleMode::Notes);
    let trim_silence = config.trim_silence;

    emit_log(app, runtime, format!("Importing audio file '{file_name}'…"));

    let path_clone = file_path.clone();
    let (wav_bytes, duration_secs) = tokio::task::spawn_blocking(move || {
        decode_audio_file_to_wav_16k(&path_clone, trim_silence)
    })
    .await
    .map_err(|e| format!("Audio decode task failed: {e}"))?
    .map_err(|e| e.to_string())?;

    let hint = build_whisper_hint(&dict, None);
    let raw = crate::transcribe_wav_chunks_with_retry(
        &runtime.ai,
        &config,
        &runtime.secrets,
        &wav_bytes,
        &hint,
        Some(&runtime.models_dir),
        |_, _| {},
    )
    .await
    .map_err(|e| format!("Audio transcription failed: {e}"))?;
    if raw.trim().is_empty() {
        return Err("No speech was detected in that audio file.".to_string());
    }
    let raw_words = raw.split_whitespace().count();

    let (final_text, _) = polish_raw_text(
        app,
        runtime,
        &config,
        &dict,
        &snippets,
        &custom_styles,
        &raw,
        effective_mode,
        custom_style_id,
        false,
        None,
        None,
        None,
    )
    .await;

    let style_label = resolve_style_label(effective_mode, custom_style_id, &custom_styles);
    let custom_name = if effective_mode == StyleMode::Custom {
        custom_style_id.and_then(|cid| {
            custom_styles
                .iter()
                .find(|c| c.id == cid)
                .map(|c| c.name.clone())
        })
    } else {
        None
    };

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
        custom_style_name: custom_name,
        app_name: Some(file_name.clone()),
        stt_provider: config.stt_provider,
        pinned: false,
        audio_file: None,
        archived: false,
    };

    let mut removed_files = Vec::new();
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.history.insert(0, entry.clone());
        if guard.history.len() > 500 {
            for old in guard.history.drain(500..) {
                if let Some(f) = old.audio_file {
                    removed_files.push(f);
                }
            }
        }
        guard.usage.push(UsageRecord {
            timestamp_ms: now_ms,
            duration_secs,
            provider: config.stt_provider,
        });
        let cutoff = now_ms - 86_400_000;
        guard.usage.retain(|u| u.timestamp_ms >= cutoff);
    }
    for file in removed_files {
        runtime.delete_recording_file(&file);
    }
    runtime.save_persisted()?;
    emit_log(
        app,
        runtime,
        format!(
            "Imported '{}' ({:.1}s, {} words, {})",
            file_name, duration_secs, entry.words, style_label
        ),
    );
    emit_bootstrap(app, runtime);
    Ok(entry)
}

#[tauri::command]
pub async fn transcribe_audio_file(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    path: String,
    mode: Option<StyleMode>,
    custom_style_id: Option<String>,
) -> Result<HistoryEntry, String> {
    transcribe_single_audio_path(&app, &runtime, &path, mode, custom_style_id.as_deref()).await
}

#[tauri::command]
pub async fn transcribe_audio_files(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    paths: Vec<String>,
    mode: Option<StyleMode>,
    custom_style_id: Option<String>,
) -> Result<Vec<HistoryEntry>, String> {
    if paths.is_empty() {
        return Err("No audio files selected".to_string());
    }
    let total = paths.len();
    let mut entries = Vec::with_capacity(total);
    for (idx, p) in paths.into_iter().enumerate() {
        let file_name = Path::new(&p)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio")
            .to_string();
        let _ = app.emit(
            "audio-import-progress",
            AudioImportProgressPayload {
                index: idx + 1,
                total,
                file_name: file_name.clone(),
                status: format!("Processing {}/{total}: {file_name}", idx + 1),
            },
        );
        let entry = transcribe_single_audio_path(
            &app,
            &runtime,
            &p,
            mode,
            custom_style_id.as_deref(),
        )
        .await?;
        entries.push(entry);
    }
    Ok(entries)
}

#[tauri::command]
pub fn export_history_file(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    path: String,
    format: String,
    entry_id: Option<String>,
) -> Result<usize, String> {
    let entries: Vec<HistoryEntry> = {
        let guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        if let Some(id) = entry_id {
            guard
                .history
                .iter()
                .filter(|h| h.id == id)
                .cloned()
                .collect()
        } else {
            guard.history.clone()
        }
    };

    if entries.is_empty() {
        return Err("No matching history entries to export".to_string());
    }

    let content = match format.trim().to_ascii_lowercase().as_str() {
        "txt" => format_entries_txt(&entries),
        "md" | "markdown" => format_entries_markdown(&entries),
        "srt" => format_entry_srt(&entries[0]),
        "vtt" => format_entry_vtt(&entries[0]),
        other => return Err(format!("Unsupported export format: {other}")),
    };

    fs::write(&path, content).map_err(|e| format!("Failed to write export: {e}"))?;
    emit_log(
        &app,
        &runtime,
        format!("Exported {} entry(ies) to {}", entries.len(), path),
    );
    Ok(entries.len())
}

#[tauri::command]
pub fn set_pill_drag_mode(app: AppHandle, runtime: State<'_, AppRuntime>, enabled: bool) -> Result<(), String> {
    if let Ok(mut guard) = runtime.pill_drag_mode.lock() {
        *guard = enabled;
    }
    let _ = app.emit("pill-drag-mode", enabled);
    if enabled {
        set_pill_visible(&app, true, true);
    } else {
        let is_idle = runtime
            .phase
            .lock()
            .map(|p| matches!(*p, crate::state::DictationPhase::Idle))
            .unwrap_or(true);
        if is_idle {
            set_pill_visible(&app, false, false);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn reset_pill_position(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<BootstrapState, String> {
    {
        let mut guard = runtime
            .persisted
            .lock()
            .map_err(|_| "state lock poisoned".to_string())?;
        guard.config.pill_position = None;
    }
    runtime.save_persisted()?;
    let dragging = runtime.pill_drag_mode.lock().map(|g| *g).unwrap_or(false);
    if dragging {
        set_pill_visible(&app, true, true);
    }
    emit_bootstrap(&app, &runtime);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    runtime.bootstrap(autostart)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub configured: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub installer_url: Option<String>,
    pub installer_name: Option<String>,
    pub checksums_url: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressPayload {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub stage: String,
}

fn validate_github_download_url(raw: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(raw.trim()).map_err(|e| format!("Invalid update URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Update downloads require HTTPS".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let allowed = host == "github.com"
        || host == "objects.githubusercontent.com"
        || host == "release-assets.githubusercontent.com"
        || host.ends_with(".githubusercontent.com");
    if !allowed {
        return Err("Update download host is not an official GitHub Releases domain".to_string());
    }
    Ok(())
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
            installer_url: None,
            installer_name: None,
            checksums_url: None,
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

    let mut installer_url: Option<String> = None;
    let mut installer_name: Option<String> = None;
    let mut checksums_url: Option<String> = None;
    if let Some(assets) = json["assets"].as_array() {
        for asset in assets {
            let name = asset["name"].as_str().unwrap_or("");
            let dl = asset["browser_download_url"].as_str().unwrap_or("");
            if dl.is_empty() {
                continue;
            }
            if name.eq_ignore_ascii_case("SHA256SUMS.txt") {
                checksums_url = Some(dl.to_string());
            } else if name.to_ascii_lowercase().ends_with("-setup.exe")
                || (installer_url.is_none() && name.to_ascii_lowercase().ends_with(".exe"))
            {
                installer_url = Some(dl.to_string());
                installer_name = Some(name.to_string());
            }
        }
    }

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
        installer_url,
        installer_name,
        checksums_url,
        notes,
    })
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    installer_url: String,
    installer_name: String,
    checksums_url: Option<String>,
) -> Result<String, String> {
    validate_github_download_url(&installer_url)?;
    if let Some(ref c_url) = checksums_url {
        validate_github_download_url(c_url)?;
    }

    let safe_name = Path::new(&installer_name)
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.to_ascii_lowercase().ends_with(".exe"))
        .ok_or_else(|| "Invalid installer filename".to_string())?
        .to_string();

    let update_dir = std::env::temp_dir().join("oto-update");
    fs::create_dir_all(&update_dir).map_err(|e| format!("Failed to prepare update folder: {e}"))?;
    let target_path = update_dir.join(&safe_name);

    emit_log(&app, &runtime, format!("Downloading update {safe_name}…"));
    let resp = runtime
        .ai
        .http()
        .get(&installer_url)
        .header("User-Agent", format!("Oto/{}", env!("CARGO_PKG_VERSION")))
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Installer download returned HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut file = fs::File::create(&target_path)
        .map_err(|e| format!("Cannot create installer file: {e}"))?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut hasher = Sha256::new();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Download stream error: {e}"))?;
        file.write_all(&chunk)
            .map_err(|e| format!("Failed writing installer: {e}"))?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        let percent = if total_bytes > 0 {
            ((downloaded as f64 / total_bytes as f64) * 100.0).min(100.0) as u8
        } else {
            0
        };
        let _ = app.emit(
            "update-download-progress",
            UpdateProgressPayload {
                downloaded_bytes: downloaded,
                total_bytes,
                percent,
                stage: "Downloading installer…".to_string(),
            },
        );
    }
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    drop(file);

    if let Some(c_url) = checksums_url {
        let _ = app.emit(
            "update-download-progress",
            UpdateProgressPayload {
                downloaded_bytes: downloaded,
                total_bytes,
                percent: 100,
                stage: "Verifying SHA-256 checksum…".to_string(),
            },
        );
        let sums_resp = runtime
            .ai
            .http()
            .get(&c_url)
            .header("User-Agent", format!("Oto/{}", env!("CARGO_PKG_VERSION")))
            .send()
            .await
            .map_err(|e| format!("Checksum fetch failed: {e}"))?;
        if !sums_resp.status().is_success() {
            let _ = fs::remove_file(&target_path);
            return Err(format!("SHA256SUMS.txt returned HTTP {}", sums_resp.status()));
        }
        let sums_text = sums_resp
            .text()
            .await
            .map_err(|e| format!("Invalid SHA256SUMS.txt: {e}"))?;
        let expected_hash = sums_text
            .lines()
            .find_map(|line| {
                let mut parts = line.split_whitespace();
                let hash = parts.next()?;
                let name = parts.next()?.trim_start_matches('*');
                let base = Path::new(name).file_name()?.to_str()?;
                if base.eq_ignore_ascii_case(&safe_name) {
                    Some(hash.to_ascii_lowercase())
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                let _ = fs::remove_file(&target_path);
                format!("No SHA-256 entry found for {safe_name} in SHA256SUMS.txt")
            })?;

        let digest = hasher.finalize();
        let actual_hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        if actual_hash != expected_hash {
            let _ = fs::remove_file(&target_path);
            return Err("SHA-256 verification failed — installer deleted.".to_string());
        }
        emit_log(&app, &runtime, "SHA-256 checksum verified.");
    }

    let _ = app.emit(
        "update-download-progress",
        UpdateProgressPayload {
            downloaded_bytes: downloaded,
            total_bytes,
            percent: 100,
            stage: "Launching installer…".to_string(),
        },
    );

    std::process::Command::new(&target_path)
        .spawn()
        .map_err(|e| format!("Failed to launch installer: {e}"))?;

    let app_for_exit = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(350));
        app_for_exit.exit(0);
    });

    Ok(format!("Launched {safe_name}"))
}
