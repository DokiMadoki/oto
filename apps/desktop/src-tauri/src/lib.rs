mod commands;
mod keyring_store;
mod state;

use chrono::Utc;
use state::{AppRuntime, DictationPhase, DictationStatusPayload, HookStatusDto};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use uuid::Uuid;
use voice_flow_core::audio::AudioProcessingOptions;
use voice_flow_core::config::{
    AppConfig, AppStyleRule, CustomStylePreset, DictEntry, HistoryEntry, LlmProviderKind, Snippet,
    SttProviderKind, StyleMode, UsageRecord, AUDIO_RETENTION_DAYS,
};
use voice_flow_core::error::CoreError;
use voice_flow_core::pipeline::{
    apply_dictionary, apply_snippets, basic_cleanup, build_cleanup_prompt_with_context,
    build_command_prompt, build_meeting_chunk_prompt, build_meeting_notes_prompt,
    build_whisper_hint, detect_command_mode, extract_voice_commands, is_undo_voice_command,
    needs_ai_cleanup_with_translate, resolve_effective_mode_full, restore_newline_tokens,
    sanitize_clipboard_context, split_trailing_newline_tokens, split_transcript_chunks,
    ActiveAppContext, CleanupContext,
};
use voice_flow_core::providers::AiClient;
use voice_flow_core::secrets::SecretStore;
use voice_flow_platform::{
    get_active_app, get_active_monitor_work_area, grab_selection_preserving_clipboard,
    is_system_audio_playing, paste_text_preserving_clipboard, send_media_play_pause, send_undo,
    ActiveAppInfo, HotkeyEvent, HotkeyListener,
};

const TRAY_ID: &str = "voiceflow-tray";
static STYLE_TOAST_GEN: AtomicU64 = AtomicU64::new(0);

pub fn emit_log(app: &AppHandle, runtime: &AppRuntime, msg: impl AsRef<str>) {
    let line = runtime.push_log(msg);
    let _ = app.emit("log-entry", line);
}

pub fn emit_bootstrap(app: &AppHandle, runtime: &AppRuntime) {
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    if let Ok(bs) = runtime.bootstrap(autostart) {
        let _ = app.emit("state-updated", bs);
    }
}

fn emit_status(app: &AppHandle, payload: DictationStatusPayload) {
    let _ = app.emit("dictation-state", payload);
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

pub fn apply_main_window_theme(app: &AppHandle, raw_theme: &str) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let (is_dark, border_rgb) = match raw_theme {
        "august-sky" => (false, (0xbd, 0xd7, 0xed)),
        "classroom-dusk" | "sumi-washi" => (true, (0x45, 0x31, 0x28)),
        _ => (true, (0x36, 0x34, 0x2e)),
    };
    let _ = win.set_theme(Some(if is_dark {
        tauri::Theme::Dark
    } else {
        tauri::Theme::Light
    }));
    #[cfg(windows)]
    if let Ok(hwnd) = win.hwnd() {
        voice_flow_platform::apply_window_chrome_theme(hwnd.0 as isize, is_dark, border_rgb);
    }
}

pub fn set_pill_visible(app: &AppHandle, visible: bool, interactive: bool) {
    let Some(pill) = app.get_webview_window("pill") else {
        return;
    };
    if visible {
        let rt: State<'_, AppRuntime> = app.state();
        let saved_pos = rt
            .persisted
            .lock()
            .ok()
            .and_then(|g| g.config.pill_position);
        let pill_size = pill.outer_size().unwrap_or(tauri::PhysicalSize {
            width: 224,
            height: 46,
        });

        if let Some((px, py)) = saved_pos {
            let _ = pill.set_position(PhysicalPosition::new(px, py));
        } else if let Some(wa) = get_active_monitor_work_area() {
            let x = wa.x + ((wa.width - pill_size.width as i32) / 2);
            let y = wa.y + wa.height - pill_size.height as i32 - 28;
            let _ = pill.set_position(PhysicalPosition::new(x, y));
        } else if let Ok(Some(monitor)) = app.primary_monitor() {
            let m_pos = monitor.position();
            let m_size = monitor.size();
            let x = m_pos.x + ((m_size.width as i32 - pill_size.width as i32) / 2);
            let y = m_pos.y + m_size.height as i32 - pill_size.height as i32 - 74;
            let _ = pill.set_position(PhysicalPosition::new(x, y));
        }
        let _ = pill.set_ignore_cursor_events(!interactive);
        let _ = pill.show();
    } else {
        let _ = pill.set_ignore_cursor_events(true);
        let _ = pill.hide();
    }
}

pub fn refresh_tray_menu(app: &AppHandle, runtime: &AppRuntime) {
    let (current_mode, active_custom_id, custom_styles) = runtime
        .persisted
        .lock()
        .map(|g| {
            (
                g.config.mode,
                g.config.active_custom_style_id.clone(),
                g.custom_styles.clone(),
            )
        })
        .unwrap_or_else(|_| (StyleMode::Clean, None, Vec::new()));

    let Ok(menu) = build_tray_menu(
        app,
        current_mode,
        active_custom_id.as_deref(),
        &custom_styles,
    ) else {
        return;
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn build_tray_menu(
    app: &AppHandle,
    current_mode: StyleMode,
    active_custom_id: Option<&str>,
    custom_styles: &[CustomStylePreset],
) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for mode in StyleMode::all() {
        let id = format!("mode:{}", mode.id());
        let checked = mode == current_mode
            && !(mode == StyleMode::Custom && active_custom_id.is_some());
        let item = CheckMenuItem::with_id(app, id, mode.label(), true, checked, None::<&str>)?;
        menu.append(&item)?;
    }
    if !custom_styles.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for cs in custom_styles {
            let id = format!("custom_mode:{}", cs.id);
            let checked =
                current_mode == StyleMode::Custom && active_custom_id == Some(cs.id.as_str());
            let item = CheckMenuItem::with_id(app, id, &cs.name, true, checked, None::<&str>)?;
            menu.append(&item)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "copy_last", "Copy Last Dictation", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "open", "Open Oto", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

pub fn restart_hotkey_listener(app: &AppHandle, runtime: &AppRuntime) {
    let (keys, cycle_keys, undo_keys, hands_free) = {
        let guard = runtime.persisted.lock().ok();
        match guard {
            Some(g) => (
                g.config.hold_keys.clone(),
                g.config.style_cycle_keys.clone(),
                g.config.undo_paste_keys.clone(),
                g.config.hands_free,
            ),
            None => (
                vec!["ControlLeft".to_string(), "AltLeft".to_string()],
                vec![
                    "AltLeft".to_string(),
                    "ShiftLeft".to_string(),
                    "KeyO".to_string(),
                ],
                vec![
                    "AltLeft".to_string(),
                    "ShiftLeft".to_string(),
                    "KeyZ".to_string(),
                ],
                true,
            ),
        }
    };

    let old_listener = runtime.hotkey.lock().ok().and_then(|mut slot| slot.take());
    drop(old_listener);

    let app_handle = app.clone();
    let callback = Arc::new(move |ev: HotkeyEvent| match ev {
        HotkeyEvent::RecordingStart { locked } => {
            let rt: State<'_, AppRuntime> = app_handle.state();
            start_recording_flow(&app_handle, &rt, locked);
        }
        HotkeyEvent::RecordingStop => {
            let rt: State<'_, AppRuntime> = app_handle.state();
            stop_and_process_flow(&app_handle, &rt);
        }
        HotkeyEvent::CycleStyle => {
            let rt: State<'_, AppRuntime> = app_handle.state();
            cycle_style_mode(&app_handle, &rt);
        }
        HotkeyEvent::UndoLastPaste => {
            let rt: State<'_, AppRuntime> = app_handle.state();
            undo_last_paste_flow(&app_handle, &rt);
        }
        HotkeyEvent::HookStatus { ok, message } => {
            let rt: State<'_, AppRuntime> = app_handle.state();
            if let Ok(mut hs) = rt.hook_status.lock() {
                *hs = HookStatusDto {
                    ok,
                    message: message.clone(),
                };
            }
            emit_log(&app_handle, &rt, message);
            emit_bootstrap(&app_handle, &rt);
        }
    });

    match HotkeyListener::start(&keys, &cycle_keys, &undo_keys, hands_free, callback) {
        Ok(listener) => {
            if let Ok(mut slot) = runtime.hotkey.lock() {
                *slot = Some(listener);
            }
        }
        Err(e) => {
            if let Ok(mut hs) = runtime.hook_status.lock() {
                *hs = HookStatusDto {
                    ok: false,
                    message: e.to_string(),
                };
            }
            emit_log(app, runtime, format!("Hotkey listener error: {e}"));
        }
    }
}

pub fn flash_pill_toast(app: &AppHandle, label: &str) {
    set_pill_visible(app, true, false);
    let _ = app.emit("pill-toast", serde_json::json!({ "label": label }));

    let gen_id = STYLE_TOAST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app_for_hide = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1400));
        if STYLE_TOAST_GEN.load(Ordering::SeqCst) != gen_id {
            return;
        }
        let rt: State<'_, AppRuntime> = app_for_hide.state();
        let dragging = rt.pill_drag_mode.lock().map(|g| *g).unwrap_or(false);
        if !dragging && matches!(*rt.phase.lock().unwrap(), DictationPhase::Idle) {
            set_pill_visible(&app_for_hide, false, false);
        }
    });
}

pub fn undo_last_paste_flow(app: &AppHandle, runtime: &AppRuntime) {
    match send_undo() {
        Ok(()) => {
            emit_log(app, runtime, "Undid last paste (Ctrl+Z)");
            flash_pill_toast(app, "Undid last paste");
        }
        Err(e) => {
            emit_log(app, runtime, format!("Undo last paste failed: {e}"));
        }
    }
}

fn app_override_key(
    active_app: Option<&ActiveAppInfo>,
    matched_rule_name: Option<&str>,
) -> Option<String> {
    let app = active_app?;
    let rule = matched_rule_name?;
    Some(format!("{}::{}", app.process_name.to_lowercase(), rule))
}

pub fn resolve_style_label(
    mode: StyleMode,
    custom_style_id: Option<&str>,
    custom_styles: &[CustomStylePreset],
) -> String {
    if mode == StyleMode::Custom {
        if let Some(id) = custom_style_id {
            if let Some(cs) = custom_styles.iter().find(|c| c.id == id) {
                return cs.name.clone();
            }
        }
    }
    mode.label().to_string()
}

fn resolve_mode_with_override(
    runtime: &AppRuntime,
    config: &AppConfig,
    rules: &[AppStyleRule],
    active_app: Option<&ActiveAppInfo>,
    clear_on_mismatch: bool,
) -> (StyleMode, Option<String>, Option<String>) {
    let ctx = active_app.cloned().map(ActiveAppContext::from);
    let (mode, rule_name, custom_id) = resolve_effective_mode_full(config, rules, ctx.as_ref());
    let key = app_override_key(active_app, rule_name.as_deref());

    if let Ok(mut guard) = runtime.style_override.lock() {
        if let (Some(k), Some((saved_key, saved_mode, saved_custom))) = (&key, guard.as_ref()) {
            if k == saved_key {
                let label = rule_name.map(|r| format!("{r} (manual)"));
                return (*saved_mode, label, saved_custom.clone());
            }
        }
        if clear_on_mismatch {
            *guard = None;
        }
    }

    (mode, rule_name, custom_id)
}

#[derive(Clone, PartialEq, Eq)]
struct CycleChoice {
    mode: StyleMode,
    custom_id: Option<String>,
    label: String,
}

pub fn cycle_style_mode(app: &AppHandle, runtime: &AppRuntime) {
    let active_app = get_active_app();
    let next_choice = {
        let Ok(mut guard) = runtime.persisted.lock() else {
            return;
        };
        let (current_mode, rule_name, current_custom_id) = resolve_mode_with_override(
            runtime,
            &guard.config,
            &guard.app_rules,
            active_app.as_ref(),
            false,
        );

        let mut choices: Vec<CycleChoice> = StyleMode::all()
            .into_iter()
            .filter(|m| {
                !guard
                    .config
                    .excluded_cycle_styles
                    .iter()
                    .any(|ex| ex == m.id())
            })
            .map(|m| CycleChoice {
                mode: m,
                custom_id: None,
                label: m.label().to_string(),
            })
            .collect();

        for cs in &guard.custom_styles {
            if cs.in_cycle {
                choices.push(CycleChoice {
                    mode: StyleMode::Custom,
                    custom_id: Some(cs.id.clone()),
                    label: cs.name.clone(),
                });
            }
        }

        if choices.is_empty() {
            choices.push(CycleChoice {
                mode: StyleMode::Clean,
                custom_id: None,
                label: StyleMode::Clean.label().to_string(),
            });
        }

        let idx = choices
            .iter()
            .position(|c| c.mode == current_mode && c.custom_id == current_custom_id)
            .or_else(|| choices.iter().position(|c| c.mode == current_mode))
            .unwrap_or(0);
        let next = choices[(idx + 1) % choices.len()].clone();

        guard.config.mode = next.mode;
        guard.config.active_custom_style_id = next.custom_id.clone();
        if let Ok(mut ov) = runtime.style_override.lock() {
            *ov = app_override_key(active_app.as_ref(), rule_name.as_deref())
                .map(|k| (k, next.mode, next.custom_id.clone()));
        }
        next
    };

    flash_pill_toast(app, &next_choice.label);
    let _ = runtime.save_persisted();
    refresh_tray_menu(app, runtime);
    emit_log(app, runtime, format!("Switched style to {}", next_choice.label));
    emit_bootstrap(app, runtime);
}

#[allow(clippy::too_many_arguments)]
pub async fn polish_raw_text(
    app: &AppHandle,
    runtime: &AppRuntime,
    config: &AppConfig,
    dict: &[DictEntry],
    snippets: &[Snippet],
    custom_styles: &[CustomStylePreset],
    raw: &str,
    mode: StyleMode,
    custom_style_id: Option<&str>,
    emit_progress: bool,
    active_app: Option<ActiveAppInfo>,
    rule_name: Option<String>,
    clipboard_snippet: Option<String>,
) -> (String, bool) {
    let (cmd_body, enter) = extract_voice_commands(raw);
    let expanded = apply_snippets(&apply_dictionary(&cmd_body, dict), snippets);
    let (body, trail) = split_trailing_newline_tokens(&expanded);
    let style_label = resolve_style_label(mode, custom_style_id, custom_styles);
    let custom_instr_override = custom_style_id.and_then(|cid| {
        custom_styles
            .iter()
            .find(|c| c.id == cid)
            .map(|c| c.instructions.as_str())
    });

    let polished = if mode == StyleMode::Raw {
        body
    } else if needs_ai_cleanup_with_translate(
        &body,
        mode,
        config.llm_provider,
        &config.translate_to,
    ) {
        if emit_progress {
            emit_status(
                app,
                DictationStatusPayload {
                    phase: DictationPhase::Processing,
                    message: format!("Polishing ({style_label})…"),
                    active_app: active_app.clone(),
                    effective_mode: Some(mode),
                    active_style_label: Some(style_label.clone()),
                    rule_name,
                    locked: false,
                    is_meeting: false,
                    started_at_ms: None,
                    last_output: None,
                },
            );
        }
        let app_ctx = if config.context_aware_cleanup {
            active_app.clone().map(ActiveAppContext::from)
        } else {
            None
        };
        let prompt = build_cleanup_prompt_with_context(
            &body,
            mode,
            &config.custom_instructions,
            dict,
            &CleanupContext {
                custom_instructions_override: custom_instr_override,
                translate_to: Some(config.translate_to.as_str()),
                active_app: app_ctx.as_ref(),
                clipboard_snippet: clipboard_snippet.as_deref(),
            },
        );
        let prefer_smart = mode == StyleMode::Email || mode == StyleMode::Custom;
        match runtime
            .ai
            .complete(config, &runtime.secrets, &prompt, prefer_smart)
            .await
        {
            Ok(ai_out) => apply_dictionary(&ai_out, dict),
            Err(e) => {
                emit_log(app, runtime, format!("AI cleanup fallback to rule-based: {e}"));
                basic_cleanup(&body)
            }
        }
    } else {
        basic_cleanup(&body)
    };

    let mut final_text = format!("{}{trail}", restore_newline_tokens(&polished));
    if final_text.trim().is_empty() {
        final_text = raw.to_string();
    }
    (final_text, enter)
}

async fn complete_with_fallback(
    ai: &AiClient,
    config: &AppConfig,
    secrets: &dyn SecretStore,
    prompt: &str,
) -> Result<String, String> {
    match ai.complete(config, secrets, prompt, true).await {
        Ok(out) => Ok(out),
        Err(_) => ai
            .complete(config, secrets, prompt, false)
            .await
            .map_err(|e| e.to_string()),
    }
}

pub(crate) fn chunk_secs_for_provider(provider: SttProviderKind) -> usize {
    match provider {
        // Base64-in-JSON providers hit payload/latency limits faster than multipart uploads.
        SttProviderKind::Gemini | SttProviderKind::OpenRouter => 180,
        _ => 300,
    }
}

fn is_retryable_stt_error(err: &CoreError) -> bool {
    match err {
        CoreError::Network(_) => true,
        CoreError::Provider { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

pub(crate) async fn transcribe_wav_chunks_with_retry<F>(
    ai: &AiClient,
    config: &AppConfig,
    secrets: &dyn SecretStore,
    wav_bytes: &[u8],
    prompt_hint: &str,
    models_dir: Option<&std::path::Path>,
    mut on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(usize, usize),
{
    let chunk_secs = chunk_secs_for_provider(config.stt_provider);
    let chunks = voice_flow_core::audio::split_wav_16k_chunks(wav_bytes, chunk_secs)
        .map_err(|e| format!("Audio split failed: {e}"))?;
    let total = chunks.len();
    let effective_hint = if total > 1 { "" } else { prompt_hint };
    let mut parts = Vec::with_capacity(total);

    for (i, chunk) in chunks.into_iter().enumerate() {
        on_chunk(i + 1, total);
        let mut last_err = None;
        let mut text_opt = None;
        for attempt in 0..2 {
            match ai
                .transcribe(config, secrets, &chunk, effective_hint, models_dir)
                .await
            {
                Ok(t) => {
                    text_opt = Some(t);
                    break;
                }
                Err(e) => {
                    let retry = attempt == 0 && is_retryable_stt_error(&e);
                    last_err = Some(e);
                    if retry {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        continue;
                    }
                    break;
                }
            }
        }
        match text_opt {
            Some(t) if !t.trim().is_empty() => parts.push(t.trim().to_string()),
            Some(_) => {}
            None => {
                let err = last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "Unknown transcription error".to_string());
                return Err(format!("chunk {}/{total}: {err}", i + 1));
            }
        }
    }
    Ok(parts.join(" "))
}

pub(crate) async fn summarize_meeting_transcript(
    ai: &AiClient,
    config: &AppConfig,
    secrets: &dyn SecretStore,
    transcript: &str,
    dict: &[DictEntry],
) -> Result<String, String> {
    let translate = Some(config.translate_to.as_str());
    if transcript.chars().count() <= 6_500 {
        let prompt = build_meeting_notes_prompt(transcript, dict, translate);
        return complete_with_fallback(ai, config, secrets, &prompt).await;
    }

    let chunks = split_transcript_chunks(transcript, 5_500);
    if chunks.len() <= 1 {
        let prompt = build_meeting_notes_prompt(transcript, dict, translate);
        return complete_with_fallback(ai, config, secrets, &prompt).await;
    }

    let total = chunks.len();
    let mut chunk_notes = Vec::with_capacity(total);
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let part_prompt = build_meeting_chunk_prompt(&chunk, idx + 1, total, dict);
        let bullet_summary = complete_with_fallback(ai, config, secrets, &part_prompt).await?;
        chunk_notes.push(format!("### Segment {}\n{}", idx + 1, bullet_summary.trim()));
    }

    let combined = chunk_notes.join("\n\n");
    let final_prompt = build_meeting_notes_prompt(&combined, dict, translate);
    complete_with_fallback(ai, config, secrets, &final_prompt).await
}

fn audio_opts_from_config(config: &AppConfig) -> AudioProcessingOptions {
    AudioProcessingOptions {
        trim_silence: config.trim_silence,
        vad_threshold: config.vad_threshold,
        noise_gate: config.noise_gate,
        auto_gain: config.auto_gain,
    }
}

fn resume_media_if_paused(runtime: &AppRuntime) {
    let should_resume = runtime
        .media_paused_by_oto
        .lock()
        .map(|mut g| {
            let was = *g;
            *g = false;
            was
        })
        .unwrap_or(false);
    if should_resume {
        let _ = send_media_play_pause();
    }
}

pub fn start_meeting_recording_flow(app: &AppHandle, runtime: &AppRuntime) {
    start_recording_internal(app, runtime, true, true);
}

pub fn start_recording_flow(app: &AppHandle, runtime: &AppRuntime, locked: bool) {
    start_recording_internal(app, runtime, locked, false);
}

fn start_recording_internal(
    app: &AppHandle,
    runtime: &AppRuntime,
    locked: bool,
    is_meeting: bool,
) {
    {
        let Ok(mut phase) = runtime.phase.lock() else {
            return;
        };
        if *phase != DictationPhase::Idle {
            return;
        }
        *phase = DictationPhase::Recording;
    }

    if let Ok(mut mtg) = runtime.recording_meeting.lock() {
        *mtg = is_meeting;
    }

    let active_app = if is_meeting { None } else { get_active_app() };
    if let Ok(mut aa) = runtime.active_app_at_start.lock() {
        *aa = active_app.clone();
    }

    let (mic_name, effective_mode, rule_name, style_label, auto_pause_media) = {
        let guard = runtime.persisted.lock().unwrap();
        let (mode, rule, custom_id) = resolve_mode_with_override(
            runtime,
            &guard.config,
            &guard.app_rules,
            active_app.as_ref(),
            !is_meeting,
        );
        let label = if is_meeting {
            "Meeting Notes".to_string()
        } else {
            resolve_style_label(mode, custom_id.as_deref(), &guard.custom_styles)
        };
        (
            guard.config.mic_name.clone(),
            mode,
            rule,
            label,
            guard.config.auto_pause_media,
        )
    };

    if !is_meeting && auto_pause_media && is_system_audio_playing() {
        if send_media_play_pause().is_ok() {
            if let Ok(mut paused) = runtime.media_paused_by_oto.lock() {
                *paused = true;
            }
        }
    }

    let app_for_lvl = app.clone();
    let level_cb = Arc::new(move |lvl: f32| {
        let _ = app_for_lvl.emit("audio-level", lvl);
    });
    let app_for_err = app.clone();
    let err_cb = Arc::new(move |msg: String| {
        let rt: State<'_, AppRuntime> = app_for_err.state();
        emit_log(&app_for_err, &rt, format!("Audio stream warning: {msg}"));
    });

    if let Err(e) = runtime.recorder.start(mic_name, is_meeting, level_cb, Some(err_cb)) {
        resume_media_if_paused(runtime);
        if let Ok(mut mtg) = runtime.recording_meeting.lock() {
            *mtg = false;
        }
        if let Ok(mut phase) = runtime.phase.lock() {
            *phase = DictationPhase::Idle;
        }
        if let Ok(hk) = runtime.hotkey.lock() {
            if let Some(l) = hk.as_ref() {
                l.reset_recording_state();
            }
        }
        emit_log(app, runtime, format!("Audio capture error: {e}"));
        emit_status(
            app,
            DictationStatusPayload {
                phase: DictationPhase::Idle,
                message: format!("Audio capture error: {e}"),
                active_app,
                effective_mode: Some(effective_mode),
                active_style_label: Some(style_label),
                rule_name,
                locked: false,
                is_meeting: false,
                started_at_ms: None,
                last_output: None,
            },
        );
        return;
    }

    let started_at_ms = Utc::now().timestamp_millis();
    set_pill_visible(app, true, true);
    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Recording,
            message: if is_meeting {
                "Recording meeting (mic + system audio)… click Stop when finished".to_string()
            } else if locked {
                "Listening (hands-free)… tap talk key to finish".to_string()
            } else {
                "Listening… release talk key to transcribe".to_string()
            },
            active_app,
            effective_mode: Some(effective_mode),
            active_style_label: Some(style_label),
            rule_name,
            locked,
            is_meeting,
            started_at_ms: Some(started_at_ms),
            last_output: None,
        },
    );
}

pub fn cancel_recording_flow(app: &AppHandle, runtime: &AppRuntime) {
    runtime.recorder.cancel();
    resume_media_if_paused(runtime);
    if let Ok(mut mtg) = runtime.recording_meeting.lock() {
        *mtg = false;
    }
    if let Ok(mut phase) = runtime.phase.lock() {
        *phase = DictationPhase::Idle;
    }
    if let Ok(hk) = runtime.hotkey.lock() {
        if let Some(l) = hk.as_ref() {
            l.reset_recording_state();
        }
    }
    set_pill_visible(app, false, false);
    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Idle,
            message: "Recording cancelled.".to_string(),
            active_app: None,
            effective_mode: None,
            active_style_label: None,
            rule_name: None,
            locked: false,
            is_meeting: false,
            started_at_ms: None,
            last_output: None,
        },
    );
}

pub fn stop_and_process_flow(app: &AppHandle, runtime: &AppRuntime) {
    {
        let Ok(mut phase) = runtime.phase.lock() else {
            return;
        };
        if *phase != DictationPhase::Recording {
            return;
        }
        *phase = DictationPhase::Processing;
    }

    let is_meeting = runtime
        .recording_meeting
        .lock()
        .map(|mut g| {
            let v = *g;
            *g = false;
            v
        })
        .unwrap_or(false);

    let (config, dict, snippets, custom_styles) = {
        let guard = runtime.persisted.lock().unwrap();
        (
            guard.config.clone(),
            guard.dictionary.clone(),
            guard.snippets.clone(),
            guard.custom_styles.clone(),
        )
    };

    let audio_opts = if is_meeting {
        AudioProcessingOptions {
            trim_silence: false,
            vad_threshold: config.vad_threshold,
            noise_gate: config.noise_gate,
            auto_gain: config.auto_gain,
        }
    } else {
        audio_opts_from_config(&config)
    };

    let recorded = match runtime.recorder.stop(audio_opts) {
        Ok(r) => {
            resume_media_if_paused(runtime);
            r
        }
        Err(e) => {
            resume_media_if_paused(runtime);
            finish_with_error(app, runtime, format!("Audio stop error: {e}"));
            return;
        }
    };

    if recorded.wav_bytes.len() <= 44 {
        let msg = if is_meeting {
            "Meeting heard silence — check your microphone and output device.".to_string()
        } else {
            "Heard silence — skipped upload.".to_string()
        };
        finish_with_error(app, runtime, msg);
        return;
    }

    if recorded.duration_secs < 0.35 {
        let msg = if is_meeting {
            "Meeting recording was too short (under 0.35s).".to_string()
        } else {
            "Too short — hold the talk key a moment longer.".to_string()
        };
        finish_with_error(app, runtime, msg);
        return;
    }

    let active_app = if is_meeting {
        None
    } else {
        runtime
            .active_app_at_start
            .lock()
            .ok()
            .and_then(|g| g.clone())
    };

    let (effective_mode, rule_name, custom_style_id) = if is_meeting {
        (StyleMode::Notes, None, None)
    } else {
        let guard = runtime.persisted.lock().unwrap();
        resolve_mode_with_override(
            runtime,
            &guard.config,
            &guard.app_rules,
            active_app.as_ref(),
            false,
        )
    };
    let style_label = if is_meeting {
        "Meeting Notes".to_string()
    } else {
        resolve_style_label(effective_mode, custom_style_id.as_deref(), &custom_styles)
    };

    let clipboard_snippet = if !is_meeting && config.context_aware_cleanup && config.include_clipboard_context {
        voice_flow_platform::clipboard::snapshot_text()
            .text
            .and_then(|t| sanitize_clipboard_context(&t))
    } else {
        None
    };

    set_pill_visible(app, true, false);
    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Processing,
            message: if is_meeting {
                "Transcribing meeting audio…".to_string()
            } else {
                "Transcribing…".to_string()
            },
            active_app: active_app.clone(),
            effective_mode: Some(effective_mode),
            active_style_label: Some(style_label.clone()),
            rule_name: rule_name.clone(),
            locked: false,
            is_meeting,
            started_at_ms: None,
            last_output: None,
        },
    );

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let rt: State<'_, AppRuntime> = app_handle.state();
        let entry_id = Uuid::new_v4().to_string();
        let saved_audio_file = if is_meeting {
            match rt.save_recording_audio(&entry_id, &recorded.wav_bytes) {
                Ok(filename) => {
                    emit_log(
                        &app_handle,
                        &rt,
                        format!(
                            "Saved meeting audio ({:.1}s, auto-deletes in {AUDIO_RETENTION_DAYS} days unless archived)",
                            recorded.duration_secs
                        ),
                    );
                    Some(filename)
                }
                Err(e) => {
                    emit_log(&app_handle, &rt, format!("Warning: could not save meeting audio: {e}"));
                    None
                }
            }
        } else {
            None
        };

        let ctx = active_app.clone().map(ActiveAppContext::from);
        let hint = if is_meeting {
            String::new()
        } else {
            build_whisper_hint(&dict, ctx.as_ref())
        };

        let raw = if is_meeting {
            let app_for_prog = app_handle.clone();
            match transcribe_wav_chunks_with_retry(
                &rt.ai,
                &config,
                &rt.secrets,
                &recorded.wav_bytes,
                &hint,
                Some(&rt.models_dir),
                |idx, total| {
                    if total > 1 {
                        emit_status(
                            &app_for_prog,
                            DictationStatusPayload {
                                phase: DictationPhase::Processing,
                                message: format!("Transcribing meeting chunk {idx}/{total}…"),
                                active_app: None,
                                effective_mode: Some(StyleMode::Notes),
                                active_style_label: Some("Meeting Notes".to_string()),
                                rule_name: None,
                                locked: false,
                                is_meeting: true,
                                started_at_ms: None,
                                last_output: None,
                            },
                        );
                    }
                },
            )
            .await
            {
                Ok(t) => t,
                Err(e) => {
                    let now_ms = Utc::now().timestamp_millis();
                    let err_msg = format!("Meeting transcription failed ({e})");
                    if let Some(audio_file) = saved_audio_file {
                        let fallback_out = format!(
                            "## Transcription Pending\n\nTranscription failed, but your audio recording was saved locally (auto-deletes in {AUDIO_RETENTION_DAYS} days unless archived). Click **Re-transcribe** to try again.\n\n- Error: `{e}`"
                        );
                        let words = fallback_out.split_whitespace().count();
                        let mut removed_files = Vec::new();
                        {
                            let mut guard = rt.persisted.lock().unwrap();
                            guard.history.insert(
                                0,
                                HistoryEntry {
                                    id: entry_id,
                                    timestamp_ms: now_ms,
                                    raw: String::new(),
                                    output: fallback_out,
                                    words,
                                    raw_words: 0,
                                    duration_secs: recorded.duration_secs,
                                    mode: StyleMode::Notes,
                                    custom_style_name: Some("Meeting Notes".to_string()),
                                    app_name: Some("Meeting Recording".to_string()),
                                    stt_provider: config.stt_provider,
                                    pinned: false,
                                    audio_file: Some(audio_file),
                                    archived: false,
                                },
                            );
                            if guard.history.len() > 500 {
                                for old in guard.history.drain(500..) {
                                    if let Some(f) = old.audio_file {
                                        removed_files.push(f);
                                    }
                                }
                            }
                        }
                        for f in removed_files {
                            rt.delete_recording_file(&f);
                        }
                        let _ = rt.save_persisted();
                        emit_bootstrap(&app_handle, &rt);
                    }
                    finish_with_error(&app_handle, &rt, err_msg);
                    return;
                }
            }
        } else {
            match rt
                .ai
                .transcribe(
                    &config,
                    &rt.secrets,
                    &recorded.wav_bytes,
                    &hint,
                    Some(&rt.models_dir),
                )
                .await
            {
                Ok(t) => t,
                Err(e) => {
                    finish_with_error(&app_handle, &rt, format!("Transcription failed: {e}"));
                    return;
                }
            }
        };

        if raw.trim().is_empty() {
            if is_meeting {
                if let Some(audio_file) = saved_audio_file {
                    let now_ms = Utc::now().timestamp_millis();
                    let fallback_out = format!(
                        "## No Speech Detected\n\nNo spoken words were detected during transcription, but your audio recording was saved locally (auto-deletes in {AUDIO_RETENTION_DAYS} days unless archived). You can **Save Audio** to listen back or **Re-transcribe** with another engine."
                    );
                    let words = fallback_out.split_whitespace().count();
                    {
                        let mut guard = rt.persisted.lock().unwrap();
                        guard.history.insert(
                            0,
                            HistoryEntry {
                                id: entry_id,
                                timestamp_ms: now_ms,
                                raw: String::new(),
                                output: fallback_out,
                                words,
                                raw_words: 0,
                                duration_secs: recorded.duration_secs,
                                mode: StyleMode::Notes,
                                custom_style_name: Some("Meeting Notes".to_string()),
                                app_name: Some("Meeting Recording".to_string()),
                                stt_provider: config.stt_provider,
                                pinned: false,
                                audio_file: Some(audio_file),
                                archived: false,
                            },
                        );
                    }
                    let _ = rt.save_persisted();
                    emit_bootstrap(&app_handle, &rt);
                }
            }
            finish_with_error(
                &app_handle,
                &rt,
                if is_meeting {
                    "No speech detected in meeting — audio saved locally.".to_string()
                } else {
                    "Heard nothing. Check your microphone or speak clearly.".to_string()
                },
            );
            return;
        }

        if !is_meeting && is_undo_voice_command(&raw) {
            if let Ok(mut phase) = rt.phase.lock() {
                *phase = DictationPhase::Idle;
            }
            undo_last_paste_flow(&app_handle, &rt);
            emit_status(
                &app_handle,
                DictationStatusPayload {
                    phase: DictationPhase::Idle,
                    message: "Undid last paste.".to_string(),
                    active_app,
                    effective_mode: Some(effective_mode),
                    active_style_label: Some(style_label),
                    rule_name,
                    locked: false,
                    is_meeting: false,
                    started_at_ms: None,
                    last_output: None,
                },
            );
            return;
        }

        let mut press_enter = false;
        let mut final_text;

        if is_meeting {
            let expanded = apply_snippets(&apply_dictionary(&raw, &dict), &snippets);
            if config.llm_provider != LlmProviderKind::None {
                emit_status(
                    &app_handle,
                    DictationStatusPayload {
                        phase: DictationPhase::Processing,
                        message: "Summarizing meeting notes…".to_string(),
                        active_app: None,
                        effective_mode: Some(StyleMode::Notes),
                        active_style_label: Some("Meeting Notes".to_string()),
                        rule_name: None,
                        locked: false,
                        is_meeting: true,
                        started_at_ms: None,
                        last_output: None,
                    },
                );
                final_text = match summarize_meeting_transcript(
                    &rt.ai,
                    &config,
                    &rt.secrets,
                    &expanded,
                    &dict,
                )
                .await
                {
                    Ok(notes) => apply_dictionary(&notes, &dict),
                    Err(e) => {
                        emit_log(&app_handle, &rt, format!("Meeting notes fallback: {e}"));
                        basic_cleanup(&expanded)
                    }
                };
            } else {
                final_text = basic_cleanup(&expanded);
            }
        } else if let Some(instruction) = detect_command_mode(&raw, &config.wake_name) {
            emit_status(
                &app_handle,
                DictationStatusPayload {
                    phase: DictationPhase::Processing,
                    message: "Running Command Mode…".to_string(),
                    active_app: active_app.clone(),
                    effective_mode: Some(effective_mode),
                    active_style_label: Some(style_label.clone()),
                    rule_name: rule_name.clone(),
                    locked: false,
                    is_meeting: false,
                    started_at_ms: None,
                    last_output: None,
                },
            );
            let selection = grab_selection_preserving_clipboard().ok();
            let prompt = build_command_prompt(&instruction, selection.as_deref());
            match rt.ai.complete(&config, &rt.secrets, &prompt, true).await {
                Ok(ans) => final_text = ans,
                Err(e) => {
                    finish_with_error(&app_handle, &rt, format!("Command Mode failed: {e}"));
                    return;
                }
            }
        } else {
            let (polished, enter) = polish_raw_text(
                &app_handle,
                &rt,
                &config,
                &dict,
                &snippets,
                &custom_styles,
                &raw,
                effective_mode,
                custom_style_id.as_deref(),
                true,
                active_app.clone(),
                rule_name.clone(),
                clipboard_snippet,
            )
            .await;
            press_enter = enter;
            final_text = polished;
        }

        if final_text.trim().is_empty() {
            final_text = raw.clone();
        }

        let now_ms = Utc::now().timestamp_millis();
        let out_words = final_text.split_whitespace().count();
        let raw_words = raw.split_whitespace().count();
        let app_label = if is_meeting {
            Some("Meeting Recording".to_string())
        } else {
            active_app
                .as_ref()
                .map(|a| a.process_name.clone())
                .filter(|s| !s.is_empty())
        };
        let custom_style_name = if is_meeting {
            Some("Meeting Notes".to_string())
        } else if effective_mode == StyleMode::Custom {
            custom_style_id.as_deref().and_then(|cid| {
                custom_styles
                    .iter()
                    .find(|c| c.id == cid)
                    .map(|c| c.name.clone())
            })
        } else {
            None
        };

        let mut removed_files = Vec::new();
        {
            let mut guard = rt.persisted.lock().unwrap();
            guard.history.insert(
                0,
                HistoryEntry {
                    id: entry_id,
                    timestamp_ms: now_ms,
                    raw,
                    output: final_text.clone(),
                    words: out_words,
                    raw_words,
                    duration_secs: recorded.duration_secs,
                    mode: effective_mode,
                    custom_style_name,
                    app_name: app_label,
                    stt_provider: config.stt_provider,
                    pinned: false,
                    audio_file: saved_audio_file,
                    archived: false,
                },
            );
            if guard.history.len() > 500 {
                for old in guard.history.drain(500..) {
                    if let Some(f) = old.audio_file {
                        removed_files.push(f);
                    }
                }
            }
            guard.usage.push(UsageRecord {
                timestamp_ms: now_ms,
                duration_secs: recorded.duration_secs,
                provider: config.stt_provider,
            });
            let cutoff = now_ms - 86_400_000;
            guard.usage.retain(|u| u.timestamp_ms >= cutoff);
        }
        for f in removed_files {
            rt.delete_recording_file(&f);
        }
        let _ = rt.save_persisted();
        let _ = rt.cleanup_expired_audio(now_ms);

        if !is_meeting && config.auto_paste {
            if let Err(e) = paste_text_preserving_clipboard(
                &final_text,
                config.restore_clipboard,
                press_enter,
            ) {
                emit_log(&app_handle, &rt, format!("Paste warning: {e}"));
            }
        }

        set_pill_visible(&app_handle, false, false);
        if let Ok(mut phase) = rt.phase.lock() {
            *phase = DictationPhase::Idle;
        }
        emit_log(
            &app_handle,
            &rt,
            format!(
                "{} {} words ({:.1}s, {})",
                if is_meeting { "Meeting notes:" } else { "Dictated" },
                out_words,
                recorded.duration_secs,
                style_label
            ),
        );
        emit_bootstrap(&app_handle, &rt);
        emit_status(
            &app_handle,
            DictationStatusPayload {
                phase: DictationPhase::Idle,
                message: "Ready to listen".to_string(),
                active_app,
                effective_mode: Some(effective_mode),
                active_style_label: Some(style_label),
                rule_name,
                locked: false,
                is_meeting: false,
                started_at_ms: None,
                last_output: Some(final_text),
            },
        );
    });
}

fn finish_with_error(app: &AppHandle, runtime: &AppRuntime, msg: String) {
    set_pill_visible(app, false, false);
    if let Ok(mut phase) = runtime.phase.lock() {
        *phase = DictationPhase::Idle;
    }
    emit_log(app, runtime, &msg);
    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Idle,
            message: msg,
            active_app: None,
            effective_mode: None,
            active_style_label: None,
            rule_name: None,
            locked: false,
            is_meeting: false,
            started_at_ms: None,
            last_output: None,
        },
    );
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let runtime = AppRuntime::load();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .manage(runtime)
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap_state,
            commands::update_config,
            commands::save_dictionary,
            commands::save_snippets,
            commands::save_app_rules,
            commands::save_custom_styles,
            commands::delete_history_item,
            commands::toggle_pin_history_item,
            commands::toggle_archive_history_item,
            commands::save_meeting_audio,
            commands::retranscribe_meeting_item,
            commands::clear_history,
            commands::add_dictionary_entry,
            commands::set_api_key,
            commands::clear_api_key,
            commands::test_api_key,
            commands::test_local_llm,
            commands::list_microphones,
            commands::set_talk_keys,
            commands::set_style_cycle_keys,
            commands::set_undo_paste_keys,
            commands::trigger_undo_paste,
            commands::pause_hotkey_listener,
            commands::start_manual_recording,
            commands::start_meeting_recording,
            commands::stop_manual_recording,
            commands::cancel_recording,
            commands::test_paste,
            commands::repaste_text,
            commands::repolish_history_item,
            commands::resummarize_meeting_item,
            commands::transcribe_audio_file,
            commands::transcribe_audio_files,
            commands::export_history_file,
            commands::set_pill_drag_mode,
            commands::reset_pill_position,
            commands::list_offline_models,
            commands::download_offline_model,
            commands::delete_offline_model,
            commands::export_backup,
            commands::import_backup,
            commands::set_autostart,
            commands::check_for_updates,
            commands::download_and_install_update,
        ])
        .setup(|app| {
            let handle = app.handle();
            let rt: State<'_, AppRuntime> = handle.state();

            if std::env::args().any(|a| a == "--minimized") {
                if let Some(win) = handle.get_webview_window("main") {
                    let _ = win.hide();
                }
            }

            // Build system tray icon + menu.
            let (initial_mode, initial_custom_id, initial_custom_styles, initial_theme) = rt
                .persisted
                .lock()
                .map(|g| {
                    (
                        g.config.mode,
                        g.config.active_custom_style_id.clone(),
                        g.custom_styles.clone(),
                        g.config.theme.clone(),
                    )
                })
                .unwrap_or_else(|_| {
                    (
                        StyleMode::Clean,
                        None,
                        Vec::new(),
                        "moonlit-engawa".to_string(),
                    )
                });
            apply_main_window_theme(handle, &initial_theme);
            let menu = build_tray_menu(
                handle,
                initial_mode,
                initial_custom_id.as_deref(),
                &initial_custom_styles,
            )?;
            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))
                .or_else(|_| {
                    handle
                        .default_window_icon()
                        .cloned()
                        .ok_or_else(|| tauri::Error::AssetNotFound("tray icon".into()))
                })?;

            TrayIconBuilder::with_id(TRAY_ID)
                .icon(tray_icon)
                .menu(&menu)
                .tooltip("Oto — hold your talk key to dictate")
                .on_menu_event(|app, event| {
                    let id = event.id().as_ref();
                    if id == "open" {
                        show_main_window(app);
                    } else if id == "copy_last" {
                        let rt: State<'_, AppRuntime> = app.state();
                        let last = rt
                            .persisted
                            .lock()
                            .ok()
                            .and_then(|g| g.history.first().map(|h| h.output.clone()));
                        if let Some(txt) = last {
                            let _ = voice_flow_platform::clipboard::set_text(&txt);
                            emit_log(app, &rt, "Copied latest dictation from tray");
                        }
                    } else if id == "quit" {
                        app.exit(0);
                    } else if let Some(mode_id) = id.strip_prefix("mode:") {
                        if let Some(mode) = StyleMode::all().into_iter().find(|m| m.id() == mode_id) {
                            let rt: State<'_, AppRuntime> = app.state();
                            {
                                let mut guard = rt.persisted.lock().unwrap();
                                guard.config.mode = mode;
                                guard.config.active_custom_style_id = None;
                            }
                            if let Ok(mut ov) = rt.style_override.lock() {
                                *ov = None;
                            }
                            let _ = rt.save_persisted();
                            refresh_tray_menu(app, &rt);
                            emit_bootstrap(app, &rt);
                        }
                    } else if let Some(custom_id) = id.strip_prefix("custom_mode:") {
                        let rt: State<'_, AppRuntime> = app.state();
                        {
                            let mut guard = rt.persisted.lock().unwrap();
                            if guard.custom_styles.iter().any(|c| c.id == custom_id) {
                                guard.config.mode = StyleMode::Custom;
                                guard.config.active_custom_style_id = Some(custom_id.to_string());
                            }
                        }
                        if let Ok(mut ov) = rt.style_override.lock() {
                            *ov = None;
                        }
                        let _ = rt.save_persisted();
                        refresh_tray_menu(app, &rt);
                        emit_bootstrap(app, &rt);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(handle)?;

            let purged = rt.cleanup_expired_audio(Utc::now().timestamp_millis());
            if purged > 0 {
                emit_log(
                    handle,
                    &rt,
                    format!("Auto-deleted {purged} unarchived meeting audio file(s) older than {AUDIO_RETENTION_DAYS} days"),
                );
            }
            restart_hotkey_listener(handle, &rt);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            } else if window.label() == "pill" {
                if let WindowEvent::Moved(pos) = event {
                    let rt: State<'_, AppRuntime> = window.state();
                    let dragging = rt.pill_drag_mode.lock().map(|g| *g).unwrap_or(false);
                    if dragging {
                        if let Ok(mut guard) = rt.persisted.lock() {
                            guard.config.pill_position = Some((pos.x, pos.y));
                        }
                        let _ = rt.save_persisted();
                    }
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error running VoiceFlow desktop application");
}
