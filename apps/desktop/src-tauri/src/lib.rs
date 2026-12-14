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
use voice_flow_core::config::{
    AppConfig, DictEntry, HistoryEntry, Snippet, StyleMode, UsageRecord,
};
use voice_flow_core::pipeline::{
    apply_dictionary, apply_snippets, basic_cleanup, build_cleanup_prompt, build_command_prompt,
    build_whisper_hint, detect_command_mode, extract_voice_commands, needs_ai_cleanup,
    resolve_effective_mode, restore_newline_tokens, split_trailing_newline_tokens,
    ActiveAppContext,
};
use voice_flow_platform::{
    get_active_app, grab_selection_preserving_clipboard, paste_text_preserving_clipboard,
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

fn set_pill_visible(app: &AppHandle, visible: bool) {
    let Some(pill) = app.get_webview_window("pill") else {
        return;
    };
    if visible {
        if let Ok(Some(monitor)) = app.primary_monitor() {
            let m_pos = monitor.position();
            let m_size = monitor.size();
            let pill_size = pill.outer_size().unwrap_or(tauri::PhysicalSize {
                width: 176,
                height: 48,
            });
            let x = m_pos.x + ((m_size.width as i32 - pill_size.width as i32) / 2);
            let y = m_pos.y + m_size.height as i32 - pill_size.height as i32 - 74;
            let _ = pill.set_position(PhysicalPosition::new(x, y));
        }
        let _ = pill.set_ignore_cursor_events(true);
        let _ = pill.show();
    } else {
        let _ = pill.hide();
    }
}

pub fn refresh_tray_menu(app: &AppHandle, runtime: &AppRuntime) {
    let current_mode = runtime
        .persisted
        .lock()
        .map(|g| g.config.mode)
        .unwrap_or(StyleMode::Clean);

    let Ok(menu) = build_tray_menu(app, current_mode) else {
        return;
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn build_tray_menu(app: &AppHandle, current_mode: StyleMode) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for mode in StyleMode::all() {
        let id = format!("mode:{}", mode.id());
        let item = CheckMenuItem::with_id(
            app,
            id,
            mode.label(),
            true,
            mode == current_mode,
            None::<&str>,
        )?;
        menu.append(&item)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "copy_last", "Copy Last Dictation", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "open", "Open Oto", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

pub fn restart_hotkey_listener(app: &AppHandle, runtime: &AppRuntime) {
    let (keys, cycle_keys, hands_free) = {
        let guard = runtime.persisted.lock().ok();
        match guard {
            Some(g) => (
                g.config.hold_keys.clone(),
                g.config.style_cycle_keys.clone(),
                g.config.hands_free,
            ),
            None => (
                vec!["ControlLeft".to_string(), "AltLeft".to_string()],
                vec![
                    "AltLeft".to_string(),
                    "ShiftLeft".to_string(),
                    "KeyO".to_string(),
                ],
                true,
            ),
        }
    };

    if let Ok(mut slot) = runtime.hotkey.lock() {
        slot.take();
    }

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

    match HotkeyListener::start(&keys, &cycle_keys, hands_free, callback) {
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

pub fn cycle_style_mode(app: &AppHandle, runtime: &AppRuntime) {
    let modes = StyleMode::all();
    let next_mode = {
        let Ok(mut guard) = runtime.persisted.lock() else {
            return;
        };
        let idx = modes
            .iter()
            .position(|&m| m == guard.config.mode)
            .unwrap_or(0);
        let next = modes[(idx + 1) % modes.len()];
        guard.config.mode = next;
        next
    };

    let _ = runtime.save_persisted();
    refresh_tray_menu(app, runtime);
    emit_bootstrap(app, runtime);
    emit_log(app, runtime, format!("Switched style to {}", next_mode.label()));

    let _ = app.emit(
        "pill-toast",
        serde_json::json!({ "label": next_mode.label() }),
    );
    set_pill_visible(app, true);

    let gen_id = STYLE_TOAST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app_for_hide = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1350));
        if STYLE_TOAST_GEN.load(Ordering::SeqCst) != gen_id {
            return;
        }
        let rt: State<'_, AppRuntime> = app_for_hide.state();
        if matches!(*rt.phase.lock().unwrap(), DictationPhase::Idle) {
            set_pill_visible(&app_for_hide, false);
        }
    });
}

pub async fn polish_raw_text(
    app: &AppHandle,
    runtime: &AppRuntime,
    config: &AppConfig,
    dict: &[DictEntry],
    snippets: &[Snippet],
    raw: &str,
    mode: StyleMode,
    emit_progress: bool,
    active_app: Option<ActiveAppInfo>,
    rule_name: Option<String>,
) -> (String, bool) {
    let (cmd_body, enter) = extract_voice_commands(raw);
    let expanded = apply_snippets(&apply_dictionary(&cmd_body, dict), snippets);
    let (body, trail) = split_trailing_newline_tokens(&expanded);

    let polished = if mode == StyleMode::Raw {
        body
    } else if needs_ai_cleanup(&body, mode, config.llm_provider) {
        if emit_progress {
            emit_status(
                app,
                DictationStatusPayload {
                    phase: DictationPhase::Processing,
                    message: format!("Polishing ({})…", mode.label()),
                    active_app,
                    effective_mode: Some(mode),
                    rule_name,
                    locked: false,
                    last_output: None,
                },
            );
        }
        let prompt = build_cleanup_prompt(&body, mode, &config.custom_instructions, dict);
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

pub fn start_recording_flow(app: &AppHandle, runtime: &AppRuntime, locked: bool) {
    {
        let Ok(mut phase) = runtime.phase.lock() else {
            return;
        };
        if *phase != DictationPhase::Idle {
            return;
        }
        *phase = DictationPhase::Recording;
    }

    let active_app = get_active_app();
    if let Ok(mut aa) = runtime.active_app_at_start.lock() {
        *aa = active_app.clone();
    }

    let (mic_name, effective_mode, rule_name) = {
        let guard = runtime.persisted.lock().unwrap();
        let ctx = active_app.clone().map(ActiveAppContext::from);
        let (mode, rule) =
            resolve_effective_mode(&guard.config, &guard.app_rules, ctx.as_ref());
        (guard.config.mic_name.clone(), mode, rule)
    };

    let app_for_lvl = app.clone();
    let level_cb = Arc::new(move |lvl: f32| {
        let _ = app_for_lvl.emit("audio-level", lvl);
    });

    if let Err(e) = runtime.recorder.start(mic_name, level_cb) {
        if let Ok(mut phase) = runtime.phase.lock() {
            *phase = DictationPhase::Idle;
        }
        if let Ok(hk) = runtime.hotkey.lock() {
            if let Some(l) = hk.as_ref() {
                l.reset_recording_state();
            }
        }
        emit_log(app, runtime, format!("Microphone error: {e}"));
        emit_status(
            app,
            DictationStatusPayload {
                phase: DictationPhase::Idle,
                message: format!("Microphone error: {e}"),
                active_app,
                effective_mode: Some(effective_mode),
                rule_name,
                locked: false,
                last_output: None,
            },
        );
        return;
    }

    set_pill_visible(app, true);
    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Recording,
            message: if locked {
                "Listening (hands-free)… tap talk key to finish".to_string()
            } else {
                "Listening… release talk key to transcribe".to_string()
            },
            active_app,
            effective_mode: Some(effective_mode),
            rule_name,
            locked,
            last_output: None,
        },
    );
}

pub fn cancel_recording_flow(app: &AppHandle, runtime: &AppRuntime) {
    runtime.recorder.cancel();
    if let Ok(mut phase) = runtime.phase.lock() {
        *phase = DictationPhase::Idle;
    }
    if let Ok(hk) = runtime.hotkey.lock() {
        if let Some(l) = hk.as_ref() {
            l.reset_recording_state();
        }
    }
    set_pill_visible(app, false);
    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Idle,
            message: "Recording cancelled.".to_string(),
            active_app: None,
            effective_mode: None,
            rule_name: None,
            locked: false,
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

    let trim_silence = runtime
        .persisted
        .lock()
        .map(|g| g.config.trim_silence)
        .unwrap_or(true);

    let recorded = match runtime.recorder.stop(trim_silence) {
        Ok(r) => r,
        Err(e) => {
            if let Ok(mut phase) = runtime.phase.lock() {
                *phase = DictationPhase::Idle;
            }
            set_pill_visible(app, false);
            emit_log(app, runtime, format!("Audio stop error: {e}"));
            return;
        }
    };

    if recorded.wav_bytes.len() <= 44 {
        if let Ok(mut phase) = runtime.phase.lock() {
            *phase = DictationPhase::Idle;
        }
        set_pill_visible(app, false);
        emit_status(
            app,
            DictationStatusPayload {
                phase: DictationPhase::Idle,
                message: "Heard silence — skipped upload.".to_string(),
                active_app: None,
                effective_mode: None,
                rule_name: None,
                locked: false,
                last_output: None,
            },
        );
        return;
    }

    if recorded.duration_secs < 0.35 {
        if let Ok(mut phase) = runtime.phase.lock() {
            *phase = DictationPhase::Idle;
        }
        set_pill_visible(app, false);
        emit_status(
            app,
            DictationStatusPayload {
                phase: DictationPhase::Idle,
                message: "Too short — hold the talk key a moment longer.".to_string(),
                active_app: None,
                effective_mode: None,
                rule_name: None,
                locked: false,
                last_output: None,
            },
        );
        return;
    }

    let active_app = runtime
        .active_app_at_start
        .lock()
        .ok()
        .and_then(|g| g.clone());

    let (config, dict, snippets, effective_mode, rule_name) = {
        let guard = runtime.persisted.lock().unwrap();
        let ctx = active_app.clone().map(ActiveAppContext::from);
        let (mode, rule) =
            resolve_effective_mode(&guard.config, &guard.app_rules, ctx.as_ref());
        (
            guard.config.clone(),
            guard.dictionary.clone(),
            guard.snippets.clone(),
            mode,
            rule,
        )
    };

    emit_status(
        app,
        DictationStatusPayload {
            phase: DictationPhase::Processing,
            message: "Transcribing…".to_string(),
            active_app: active_app.clone(),
            effective_mode: Some(effective_mode),
            rule_name: rule_name.clone(),
            locked: false,
            last_output: None,
        },
    );

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let rt: State<'_, AppRuntime> = app_handle.state();
        let ctx = active_app.clone().map(ActiveAppContext::from);
        let hint = build_whisper_hint(&dict, ctx.as_ref());

        let raw = match rt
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
        };

        if raw.trim().is_empty() {
            finish_with_error(
                &app_handle,
                &rt,
                "Heard nothing. Check your microphone or speak clearly.".to_string(),
            );
            return;
        }

        let mut press_enter = false;
        let mut final_text;

        if let Some(instruction) = detect_command_mode(&raw, &config.wake_name) {
            emit_status(
                &app_handle,
                DictationStatusPayload {
                    phase: DictationPhase::Processing,
                    message: "Running Command Mode…".to_string(),
                    active_app: active_app.clone(),
                    effective_mode: Some(effective_mode),
                    rule_name: rule_name.clone(),
                    locked: false,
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
                &raw,
                effective_mode,
                true,
                active_app.clone(),
                rule_name.clone(),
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
        let app_label = active_app
            .as_ref()
            .map(|a| a.process_name.clone())
            .filter(|s| !s.is_empty());

        {
            let mut guard = rt.persisted.lock().unwrap();
            guard.history.insert(
                0,
                HistoryEntry {
                    id: Uuid::new_v4().to_string(),
                    timestamp_ms: now_ms,
                    raw,
                    output: final_text.clone(),
                    words: out_words,
                    raw_words,
                    duration_secs: recorded.duration_secs,
                    mode: effective_mode,
                    app_name: app_label,
                    stt_provider: config.stt_provider,
                },
            );
            guard.history.truncate(500);
            guard.usage.push(UsageRecord {
                timestamp_ms: now_ms,
                duration_secs: recorded.duration_secs,
                provider: config.stt_provider,
            });
            let cutoff = now_ms - 86_400_000;
            guard.usage.retain(|u| u.timestamp_ms >= cutoff);
        }
        let _ = rt.save_persisted();

        if config.auto_paste {
            if let Err(e) = paste_text_preserving_clipboard(
                &final_text,
                config.restore_clipboard,
                press_enter,
            ) {
                emit_log(&app_handle, &rt, format!("Paste warning: {e}"));
            }
        }

        set_pill_visible(&app_handle, false);
        if let Ok(mut phase) = rt.phase.lock() {
            *phase = DictationPhase::Idle;
        }
        emit_log(
            &app_handle,
            &rt,
            format!(
                "Dictated {} words ({:.1}s, {})",
                out_words,
                recorded.duration_secs,
                effective_mode.label()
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
                rule_name,
                locked: false,
                last_output: Some(final_text),
            },
        );
    });
}

fn finish_with_error(app: &AppHandle, runtime: &AppRuntime, msg: String) {
    set_pill_visible(app, false);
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
            rule_name: None,
            locked: false,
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
            commands::delete_history_item,
            commands::clear_history,
            commands::set_api_key,
            commands::clear_api_key,
            commands::test_api_key,
            commands::list_microphones,
            commands::set_talk_keys,
            commands::set_style_cycle_keys,
            commands::pause_hotkey_listener,
            commands::start_manual_recording,
            commands::stop_manual_recording,
            commands::cancel_recording,
            commands::test_paste,
            commands::repaste_text,
            commands::repolish_history_item,
            commands::transcribe_audio_file,
            commands::list_offline_models,
            commands::download_offline_model,
            commands::delete_offline_model,
            commands::export_backup,
            commands::import_backup,
            commands::set_autostart,
            commands::check_for_updates,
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
            let (initial_mode, initial_theme) = rt
                .persisted
                .lock()
                .map(|g| (g.config.mode, g.config.theme.clone()))
                .unwrap_or_else(|_| (StyleMode::Clean, "moonlit-engawa".to_string()));
            apply_main_window_theme(handle, &initial_theme);
            let menu = build_tray_menu(handle, initial_mode)?;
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
                            }
                            let _ = rt.save_persisted();
                            refresh_tray_menu(app, &rt);
                            emit_bootstrap(app, &rt);
                        }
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

            restart_hotkey_listener(handle, &rt);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error running VoiceFlow desktop application");
}
