use crate::clipboard;
use crate::{ActiveAppInfo, HotkeyEvent, MonitorWorkArea, PlatformError};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RPC_E_CHANGED_MODE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowTextW,
    GetWindowThreadProcessId, KillTimer, PostThreadMessageW, SetTimer, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};

const SYNTHETIC_TAG: usize = 0x5646_4C57; // "VFLW"
const VK_MENU_MASK: u16 = 0xE8; // Unassigned Win32 VK used to cancel Alt/Win menu activation
const DOUBLE_TAP_MAX_HOLD: Duration = Duration::from_millis(300);
const DOUBLE_TAP_GAP: Duration = Duration::from_millis(550);
const MAX_LOCKED_RECORDING: Duration = Duration::from_secs(600);

/// Map a browser `KeyboardEvent.code` string to a Windows Virtual-Key code.
pub fn key_code_to_vk(code: &str) -> Option<u32> {
    let vk = match code {
        "ControlLeft" => 0xA2,
        "ControlRight" => 0xA3,
        "AltLeft" => 0xA4,
        "AltRight" => 0xA5,
        "ShiftLeft" => 0xA0,
        "ShiftRight" => 0xA1,
        "MetaLeft" => 0x5B,
        "MetaRight" => 0x5C,
        "Space" => 0x20,
        "CapsLock" => 0x14,
        "Tab" => 0x09,
        "Enter" | "NumpadEnter" => 0x0D,
        "Backspace" => 0x08,
        "Delete" => 0x2E,
        "Insert" => 0x2D,
        "Home" => 0x24,
        "End" => 0x23,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "ScrollLock" => 0x91,
        "Pause" => 0x13,
        "NumLock" => 0x90,
        "ContextMenu" => 0x5D,
        "Semicolon" => 0xBA,
        "Equal" => 0xBB,
        "Comma" => 0xBC,
        "Minus" => 0xBD,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "Backquote" => 0xC0,
        "BracketLeft" => 0xDB,
        "Backslash" => 0xDC,
        "IntlBackslash" => 0xE2,
        "BracketRight" => 0xDD,
        "Quote" => 0xDE,
        "NumpadMultiply" => 0x6A,
        "NumpadAdd" => 0x6B,
        "NumpadSubtract" => 0x6D,
        "NumpadDecimal" => 0x6E,
        "NumpadDivide" => 0x6F,
        _ => {
            if let Some(rest) = code.strip_prefix('F') {
                let n: u32 = rest.parse().ok()?;
                if (1..=24).contains(&n) {
                    return Some(0x6F + n);
                }
                return None;
            }
            if let Some(rest) = code.strip_prefix("Key") {
                let ch = rest.bytes().next()?;
                if rest.len() == 1 && ch.is_ascii_uppercase() {
                    return Some(ch as u32);
                }
                return None;
            }
            if let Some(rest) = code.strip_prefix("Digit") {
                let ch = rest.bytes().next()?;
                if rest.len() == 1 && ch.is_ascii_digit() {
                    return Some(ch as u32);
                }
                return None;
            }
            if let Some(rest) = code.strip_prefix("Numpad") {
                let ch = rest.bytes().next()?;
                if rest.len() == 1 && ch.is_ascii_digit() {
                    return Some(0x60 + (ch - b'0') as u32);
                }
                return None;
            }
            return None;
        }
    };
    Some(vk)
}

#[inline]
fn is_modifier_vk(vk: u32) -> bool {
    (0xA0..=0xA5).contains(&vk) || vk == 0x5B || vk == 0x5C || (0x10..=0x12).contains(&vk)
}

#[inline]
fn is_menu_or_win_vk(vk: u32) -> bool {
    matches!(vk, 0x12 | 0xA4 | 0xA5 | 0x5B | 0x5C)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct KeyAction {
    swallow: bool,
    send_menu_mask: bool,
}

fn send_menu_mask_key() {
    let inputs = [
        kb_input(VK_MENU_MASK, false),
        kb_input(VK_MENU_MASK, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

struct HookRuntime {
    keys: Vec<u32>,
    cycle_keys: Vec<u32>,
    undo_keys: Vec<u32>,
    watched_keys: HashSet<u32>,
    down: HashSet<u32>,
    swallowed: HashSet<u32>,
    hands_free: bool,
    paused: AtomicBool,
    combo_active: bool,
    cycle_active: bool,
    undo_active: bool,
    recording: bool,
    locked: bool,
    stop_on_release: bool,
    press_started_at: Option<Instant>,
    last_short_tap_at: Option<Instant>,
    tx: Sender<HotkeyEvent>,
}

static ACTIVE_HOOK: OnceLock<Mutex<Option<Arc<Mutex<HookRuntime>>>>> = OnceLock::new();

fn hook_slot() -> &'static Mutex<Option<Arc<Mutex<HookRuntime>>>> {
    ACTIVE_HOOK.get_or_init(|| Mutex::new(None))
}

fn process_key_event(rt: &mut HookRuntime, vk: u32, is_down: bool, is_up: bool) -> KeyAction {
    let mut action = KeyAction::default();
    if rt.paused.load(Ordering::Relaxed) || !rt.watched_keys.contains(&vk) {
        return action;
    }

    if is_down {
        rt.down.insert(vk);
        let standalone_hold = rt.keys.len() == 1 && rt.keys[0] == vk;
        let standalone_cycle =
            !rt.recording && rt.cycle_keys.len() == 1 && rt.cycle_keys[0] == vk;
        let standalone_undo =
            !rt.recording && rt.undo_keys.len() == 1 && rt.undo_keys[0] == vk;

        let combo_non_mod = if !is_modifier_vk(vk) {
            let hold_ready = rt.keys.contains(&vk)
                && rt.keys.iter().all(|&k| k == vk || rt.down.contains(&k));
            let cycle_ready = !rt.recording
                && rt.cycle_keys.contains(&vk)
                && rt
                    .cycle_keys
                    .iter()
                    .all(|&k| k == vk || rt.down.contains(&k));
            let undo_ready = !rt.recording
                && rt.undo_keys.contains(&vk)
                && rt
                    .undo_keys
                    .iter()
                    .all(|&k| k == vk || rt.down.contains(&k));
            hold_ready || cycle_ready || undo_ready
        } else {
            false
        };

        if standalone_hold || standalone_cycle || standalone_undo || combo_non_mod {
            rt.swallowed.insert(vk);
            action.swallow = true;
        }
    } else if is_up {
        rt.down.remove(&vk);
        if rt.swallowed.remove(&vk) {
            action.swallow = true;
        }
    }

    let was_combo_active = rt.combo_active;
    let all_down = !rt.keys.is_empty() && rt.keys.iter().all(|k| rt.down.contains(k));
    process_combo_transition(rt, all_down);
    let combo_triggered = !was_combo_active && rt.combo_active;

    let mut cycle_triggered = false;
    let cycle_down = !rt.cycle_keys.is_empty()
        && rt.cycle_keys.iter().all(|k| rt.down.contains(k));
    if cycle_down && !rt.cycle_active {
        rt.cycle_active = true;
        if !rt.recording {
            cycle_triggered = true;
            let _ = rt.tx.send(HotkeyEvent::CycleStyle);
        }
    } else if !cycle_down {
        rt.cycle_active = false;
    }

    let mut undo_triggered = false;
    let undo_down = !rt.undo_keys.is_empty()
        && rt.undo_keys.iter().all(|k| rt.down.contains(k));
    if undo_down && !rt.undo_active {
        rt.undo_active = true;
        if !rt.recording {
            undo_triggered = true;
            let _ = rt.tx.send(HotkeyEvent::UndoLastPaste);
        }
    } else if !undo_down {
        rt.undo_active = false;
    }

    if (combo_triggered || cycle_triggered || undo_triggered)
        && rt
            .down
            .iter()
            .any(|&k| is_menu_or_win_vk(k) && !rt.swallowed.contains(&k))
    {
        action.send_menu_mask = true;
    }

    action
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut action = KeyAction::default();

    if code >= 0 {
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0 as u32;
        let vk = info.vkCode;
        // Ignore our own synthetic SendInput events.
        let is_synthetic = (info.flags.0 & 0x10) != 0 && info.dwExtraInfo == SYNTHETIC_TAG;

        if !is_synthetic {
            if let Ok(slot) = hook_slot().lock() {
                if let Some(rt_arc) = slot.as_ref() {
                    if let Ok(mut rt) = rt_arc.lock() {
                        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                        action = process_key_event(&mut rt, vk, is_down, is_up);
                    }
                }
            }
        }
    }

    if action.send_menu_mask {
        send_menu_mask_key();
    }
    if action.swallow {
        return LRESULT(1);
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

fn process_combo_transition(rt: &mut HookRuntime, all_down: bool) {
    let now = Instant::now();
    if all_down && !rt.combo_active {
        rt.combo_active = true;
        if rt.locked {
            rt.stop_on_release = true;
        } else if !rt.recording {
            rt.recording = true;
            rt.press_started_at = Some(now);
            let _ = rt.tx.send(HotkeyEvent::RecordingStart { locked: false });
        }
    } else if !all_down && rt.combo_active {
        rt.combo_active = false;
        if rt.locked {
            if rt.stop_on_release {
                rt.recording = false;
                rt.locked = false;
                rt.stop_on_release = false;
                rt.press_started_at = None;
                let _ = rt.tx.send(HotkeyEvent::RecordingStop);
            }
        } else if rt.recording {
            let held = rt
                .press_started_at
                .map(|t| now.duration_since(t))
                .unwrap_or_default();
            let is_double_tap = rt.hands_free
                && held < DOUBLE_TAP_MAX_HOLD
                && rt
                    .last_short_tap_at
                    .map(|prev| now.duration_since(prev) < DOUBLE_TAP_GAP)
                    .unwrap_or(false);

            if is_double_tap {
                rt.locked = true;
                rt.last_short_tap_at = None;
            } else {
                if held < DOUBLE_TAP_MAX_HOLD {
                    rt.last_short_tap_at = Some(now);
                } else {
                    rt.last_short_tap_at = None;
                }
                rt.recording = false;
                rt.press_started_at = None;
                let _ = rt.tx.send(HotkeyEvent::RecordingStop);
            }
        }
    }
}

/// Native low-level Windows global hotkey listener with zero polling overhead.
pub struct HotkeyListener {
    thread_id: Arc<AtomicU32>,
    runtime: Arc<Mutex<HookRuntime>>,
    join: Option<JoinHandle<()>>,
}

impl HotkeyListener {
    pub fn start(
        hold_keys: &[String],
        cycle_keys: &[String],
        undo_keys: &[String],
        hands_free: bool,
        callback: Arc<dyn Fn(HotkeyEvent) + Send + Sync>,
    ) -> Result<Self, PlatformError> {
        let keys: Vec<u32> = hold_keys
            .iter()
            .filter_map(|c| key_code_to_vk(c))
            .collect();
        if keys.is_empty() {
            return Err(PlatformError::Hotkey(
                "no valid virtual keys configured for talk shortcut".to_string(),
            ));
        }

        let cycle_vks: Vec<u32> = cycle_keys
            .iter()
            .filter_map(|c| key_code_to_vk(c))
            .collect();
        let undo_vks: Vec<u32> = undo_keys
            .iter()
            .filter_map(|c| key_code_to_vk(c))
            .collect();
        let mut watched_keys: HashSet<u32> = keys.iter().copied().collect();
        watched_keys.extend(cycle_vks.iter().copied());
        watched_keys.extend(undo_vks.iter().copied());

        let (tx, rx) = mpsc::channel::<HotkeyEvent>();
        let dispatch_cb = Arc::clone(&callback);
        thread::Builder::new()
            .name("voiceflow-hotkey-dispatch".to_string())
            .spawn(move || {
                while let Ok(ev) = rx.recv() {
                    dispatch_cb(ev);
                }
            })
            .map_err(|e| PlatformError::Hotkey(format!("failed to spawn dispatch thread: {e}")))?;

        let runtime = Arc::new(Mutex::new(HookRuntime {
            keys,
            cycle_keys: cycle_vks,
            undo_keys: undo_vks,
            watched_keys,
            down: HashSet::new(),
            swallowed: HashSet::new(),
            hands_free,
            paused: AtomicBool::new(false),
            combo_active: false,
            cycle_active: false,
            undo_active: false,
            recording: false,
            locked: false,
            stop_on_release: false,
            press_started_at: None,
            last_short_tap_at: None,
            tx: tx.clone(),
        }));

        if let Ok(mut slot) = hook_slot().lock() {
            *slot = Some(Arc::clone(&runtime));
        }

        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_clone = Arc::clone(&thread_id);
        let rt_clone = Arc::clone(&runtime);
        let status_tx = tx;

        let join = thread::Builder::new()
            .name("voiceflow-hotkey".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                tid_clone.store(tid, Ordering::SeqCst);

                let hmod = GetModuleHandleW(None).unwrap_or_default();
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hmod, 0);

                match hook {
                    Ok(hhook) => {
                        let _ = status_tx.send(HotkeyEvent::HookStatus {
                            ok: true,
                            message: "Native keyboard hook active".to_string(),
                        });
                        // Periodic 500ms timer solely to guard against missed key-up (e.g. UAC/Lock screen)
                        // and enforce the 10-minute locked recording safety limit.
                        let timer_id = SetTimer(HWND::default(), 1, 500, None);
                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                            if msg.message == WM_TIMER {
                                if let Ok(mut rt) = rt_clone.lock() {
                                    // Clear any keys no longer physically pressed.
                                    let released: Vec<u32> = rt
                                        .down
                                        .iter()
                                        .copied()
                                        .filter(|&vk| (GetAsyncKeyState(vk as i32) & (0x8000u16 as i16)) == 0)
                                        .collect();
                                    for vk in released {
                                        rt.down.remove(&vk);
                                        rt.swallowed.remove(&vk);
                                    }
                                    let all_down = !rt.keys.is_empty()
                                        && rt.keys.iter().all(|k| rt.down.contains(k));
                                    if !all_down && rt.combo_active {
                                        process_combo_transition(&mut rt, false);
                                    }
                                    let cycle_down = !rt.cycle_keys.is_empty()
                                        && rt.cycle_keys.iter().all(|k| rt.down.contains(k));
                                    if !cycle_down && rt.cycle_active {
                                        rt.cycle_active = false;
                                    }
                                    let undo_down = !rt.undo_keys.is_empty()
                                        && rt.undo_keys.iter().all(|k| rt.down.contains(k));
                                    if !undo_down && rt.undo_active {
                                        rt.undo_active = false;
                                    }
                                    if rt.locked {
                                        if let Some(started) = rt.press_started_at {
                                            if started.elapsed() > MAX_LOCKED_RECORDING {
                                                rt.recording = false;
                                                rt.locked = false;
                                                rt.stop_on_release = false;
                                                rt.press_started_at = None;
                                                let _ = rt.tx.send(HotkeyEvent::RecordingStop);
                                            }
                                        }
                                    }
                                }
                            } else {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                        if timer_id != 0 {
                            let _ = KillTimer(HWND::default(), timer_id);
                        }
                        let _ = UnhookWindowsHookEx(hhook);
                    }
                    Err(e) => {
                        let _ = status_tx.send(HotkeyEvent::HookStatus {
                            ok: false,
                            message: format!("Keyboard hook failed: {e}"),
                        });
                    }
                }
            })
            .map_err(|e| PlatformError::Hotkey(format!("failed to spawn hook thread: {e}")))?;

        Ok(Self {
            thread_id,
            runtime,
            join: Some(join),
        })
    }

    pub fn set_paused(&self, paused: bool) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.paused.store(paused, Ordering::Relaxed);
            if paused {
                rt.down.clear();
                rt.swallowed.clear();
                rt.combo_active = false;
                rt.cycle_active = false;
                rt.undo_active = false;
            }
        }
    }

    pub fn reset_recording_state(&self) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.recording = false;
            rt.locked = false;
            rt.stop_on_release = false;
            rt.press_started_at = None;
        }
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        if let Ok(mut slot) = hook_slot().lock() {
            *slot = None;
        }
        let tid = self.thread_id.load(Ordering::SeqCst);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Inspect the foreground window process name and title for per-app auto-styles.
pub fn get_active_app() -> Option<ActiveAppInfo> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }

        let mut title_buf = [0u16; 512];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let window_title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        let mut process_name = String::new();
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut path_buf = [0u16; 1024];
            let mut size = path_buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(path_buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok()
            {
                let full = String::from_utf16_lossy(&path_buf[..size as usize]);
                if let Some(name) = std::path::Path::new(&full)
                    .file_name()
                    .and_then(|s| s.to_str())
                {
                    process_name = name.to_lowercase();
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }

        if process_name.is_empty() && window_title.is_empty() {
            None
        } else {
            Some(ActiveAppInfo {
                process_name,
                window_title,
            })
        }
    }
}

fn kb_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: SYNTHETIC_TAG,
            },
        },
    }
}

fn release_held_modifiers() {
    const MODS: [u16; 9] = [
        0xA0, // LSHIFT
        0xA1, // RSHIFT
        0xA2, // LCONTROL
        0xA3, // RCONTROL
        0xA4, // LMENU
        0xA5, // RMENU
        0x5B, // LWIN
        0x5C, // RWIN
        0x12, // MENU
    ];
    let mut ups = Vec::new();
    unsafe {
        for &vk in &MODS {
            if (GetAsyncKeyState(vk as i32) & (0x8000u16 as i16)) != 0 {
                ups.push(kb_input(vk, true));
            }
        }
        if !ups.is_empty() {
            SendInput(&ups, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

fn send_chord(vk_mod: u16, vk_key: u16) -> Result<(), PlatformError> {
    release_held_modifiers();
    let inputs = [
        kb_input(vk_mod, false),
        kb_input(vk_key, false),
        kb_input(vk_key, true),
        kb_input(vk_mod, true),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err(PlatformError::Input(
            "SendInput failed to inject keystrokes".to_string(),
        ));
    }
    Ok(())
}

/// Simulate Ctrl+V using native Win32 `SendInput`.
pub fn send_paste() -> Result<(), PlatformError> {
    send_chord(0x11, 0x56)
}

/// Simulate Ctrl+C using native Win32 `SendInput`.
pub fn send_copy() -> Result<(), PlatformError> {
    send_chord(0x11, 0x43)
}

/// Simulate Ctrl+Z using native Win32 `SendInput`.
pub fn send_undo() -> Result<(), PlatformError> {
    send_chord(0x11, 0x5A)
}

/// Toggle system media playback via `VK_MEDIA_PLAY_PAUSE`.
pub fn send_media_play_pause() -> Result<(), PlatformError> {
    const VK_MEDIA_PLAY_PAUSE: u16 = 0xB3;
    let inputs = [
        kb_input(VK_MEDIA_PLAY_PAUSE, false),
        kb_input(VK_MEDIA_PLAY_PAUSE, true),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err(PlatformError::Input(
            "SendInput media play/pause failed".to_string(),
        ));
    }
    Ok(())
}

/// Return true if the default Windows render endpoint currently has active audio output.
pub fn is_system_audio_playing() -> bool {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return false;
        }

        let playing = (|| -> windows::core::Result<bool> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None)?;
            let peak = meter.GetPeakValue()?;
            Ok(peak > 0.002)
        })()
        .unwrap_or(false);

        if should_uninit {
            CoUninitialize();
        }
        playing
    }
}

/// Return the work area (excluding taskbar) of the monitor containing the foreground window.
pub fn get_active_monitor_work_area() -> Option<MonitorWorkArea> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return None;
        }
        let r = info.rcWork;
        Some(MonitorWorkArea {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        })
    }
}

/// Simulate Enter using native Win32 `SendInput`.
pub fn send_enter() -> Result<(), PlatformError> {
    let inputs = [kb_input(0x0D, false), kb_input(0x0D, true)];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err(PlatformError::Input("SendInput Enter failed".to_string()));
    }
    Ok(())
}

/// Paste text into the active app, optionally restoring the user's prior clipboard afterward.
pub fn paste_text_preserving_clipboard(
    text: &str,
    restore_clipboard: bool,
    press_enter: bool,
) -> Result<(), PlatformError> {
    let snapshot = if restore_clipboard {
        Some(clipboard::snapshot_text())
    } else {
        None
    };

    clipboard::set_text(text)?;
    thread::sleep(Duration::from_millis(35));
    send_paste()?;

    if press_enter {
        thread::sleep(Duration::from_millis(45));
        let _ = send_enter();
    }

    if let Some(snap) = snapshot {
        let expected = text.to_string();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(260));
            clipboard::restore_if_unchanged(snap, &expected);
        });
    }

    Ok(())
}

/// Copy any currently selected text in the active app while preserving the clipboard.
pub fn grab_selection_preserving_clipboard() -> Result<String, PlatformError> {
    let snapshot = clipboard::snapshot_text();
    let sentinel = "__voiceflow_empty_sel__";
    let _ = clipboard::set_text(sentinel);
    thread::sleep(Duration::from_millis(20));

    send_copy()?;
    thread::sleep(Duration::from_millis(160));

    let copied = clipboard::get_text()?.unwrap_or_default();
    if let Some(prev) = snapshot.text {
        let _ = clipboard::set_text(&prev);
    } else {
        let _ = clipboard::set_text("");
    }

    if copied == sentinel {
        Ok(String::new())
    } else {
        Ok(copied)
    }
}

/// Apply Windows 11 DWM rounded corners, light/dark preference, and a theme-matched 1px outer border.
pub fn apply_window_chrome_theme(hwnd_isize: isize, dark: bool, border_rgb: (u8, u8, u8)) {
    if hwnd_isize == 0 {
        return;
    }
    let hwnd = HWND(hwnd_isize as *mut c_void);
    let dark_val: u32 = if dark { 1 } else { 0 };
    let corner_val: u32 = DWMWCP_ROUND.0 as u32;
    let colorref: u32 =
        ((border_rgb.2 as u32) << 16) | ((border_rgb.1 as u32) << 8) | (border_rgb.0 as u32);

    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_val as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &colorref as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_runtime(
        hold_keys: Vec<u32>,
        cycle_keys: Vec<u32>,
    ) -> (HookRuntime, mpsc::Receiver<HotkeyEvent>) {
        let (tx, rx) = mpsc::channel();
        let mut watched_keys: HashSet<u32> = hold_keys.iter().copied().collect();
        watched_keys.extend(cycle_keys.iter().copied());
        let rt = HookRuntime {
            keys: hold_keys,
            cycle_keys,
            undo_keys: Vec::new(),
            watched_keys,
            down: HashSet::new(),
            swallowed: HashSet::new(),
            hands_free: true,
            paused: AtomicBool::new(false),
            combo_active: false,
            cycle_active: false,
            undo_active: false,
            recording: false,
            locked: false,
            stop_on_release: false,
            press_started_at: None,
            last_short_tap_at: None,
            tx,
        };
        (rt, rx)
    }

    #[test]
    fn key_code_to_vk_maps_expected_codes() {
        assert_eq!(key_code_to_vk("AltRight"), Some(0xA5));
        assert_eq!(key_code_to_vk("KeyO"), Some(0x4F));
        assert_eq!(key_code_to_vk("AltLeft"), Some(0xA4));
        assert_eq!(key_code_to_vk("ShiftLeft"), Some(0xA0));
        assert_eq!(key_code_to_vk("IntlBackslash"), Some(0xE2));
    }

    #[test]
    fn process_key_event_cycles_style_once_and_swallows_non_modifier() {
        let hold = vec![key_code_to_vk("ControlLeft").unwrap(), key_code_to_vk("AltLeft").unwrap()];
        let cycle = vec![key_code_to_vk("AltRight").unwrap(), key_code_to_vk("KeyO").unwrap()];
        let (mut rt, rx) = test_runtime(hold, cycle);

        // Press Right Alt (modifier -> not swallowed)
        assert_eq!(
            process_key_event(&mut rt, 0xA5, true, false),
            KeyAction { swallow: false, send_menu_mask: false }
        );
        assert!(rx.try_recv().is_err());

        // Press O -> swallowed, emits CycleStyle once, and masks Alt menu bar
        assert_eq!(
            process_key_event(&mut rt, 0x4F, true, false),
            KeyAction { swallow: true, send_menu_mask: true }
        );
        assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::CycleStyle)));

        // Auto-repeat O -> swallowed, does not emit again or re-mask
        assert_eq!(
            process_key_event(&mut rt, 0x4F, true, false),
            KeyAction { swallow: true, send_menu_mask: false }
        );
        assert!(rx.try_recv().is_err());

        // Release O -> swallowed, resets cycle_active
        assert_eq!(
            process_key_event(&mut rt, 0x4F, false, true),
            KeyAction { swallow: true, send_menu_mask: false }
        );
        assert!(!rt.cycle_active);

        // Press O again while Right Alt still held -> emits CycleStyle & masks again
        assert_eq!(
            process_key_event(&mut rt, 0x4F, true, false),
            KeyAction { swallow: true, send_menu_mask: true }
        );
        assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::CycleStyle)));

        // Release O and Right Alt
        assert_eq!(
            process_key_event(&mut rt, 0x4F, false, true),
            KeyAction { swallow: true, send_menu_mask: false }
        );
        assert_eq!(
            process_key_event(&mut rt, 0xA5, false, true),
            KeyAction { swallow: false, send_menu_mask: false }
        );

        // While recording, cycle combo is ignored and not swallowed
        rt.recording = true;
        assert_eq!(
            process_key_event(&mut rt, 0xA5, true, false),
            KeyAction { swallow: false, send_menu_mask: false }
        );
        assert_eq!(
            process_key_event(&mut rt, 0x4F, true, false),
            KeyAction { swallow: false, send_menu_mask: false }
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn process_key_event_emits_undo_last_paste_once_and_swallows() {
        let hold = vec![key_code_to_vk("ControlLeft").unwrap(), key_code_to_vk("AltLeft").unwrap()];
        let (mut rt, rx) = test_runtime(hold, Vec::new());
        let undo = vec![
            key_code_to_vk("AltLeft").unwrap(),
            key_code_to_vk("ShiftLeft").unwrap(),
            key_code_to_vk("KeyZ").unwrap(),
        ];
        rt.watched_keys.extend(undo.iter().copied());
        rt.undo_keys = undo;

        assert!(!process_key_event(&mut rt, 0xA4, true, false).swallow);
        assert!(!process_key_event(&mut rt, 0xA0, true, false).swallow);
        assert_eq!(
            process_key_event(&mut rt, 0x5A, true, false),
            KeyAction { swallow: true, send_menu_mask: true }
        );
        assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::UndoLastPaste)));
        assert_eq!(
            process_key_event(&mut rt, 0x5A, true, false),
            KeyAction { swallow: true, send_menu_mask: false }
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(
            process_key_event(&mut rt, 0x5A, false, true),
            KeyAction { swallow: true, send_menu_mask: false }
        );
        assert!(!rt.undo_active);
    }

    #[test]
    fn standalone_modifier_hotkey_is_fully_swallowed_without_menu_mask() {
        for vk in [key_code_to_vk("AltRight").unwrap(), key_code_to_vk("MetaRight").unwrap()] {
            let (mut rt, rx) = test_runtime(vec![vk], Vec::new());

            assert_eq!(
                process_key_event(&mut rt, vk, true, false),
                KeyAction { swallow: true, send_menu_mask: false }
            );
            assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::RecordingStart { locked: false })));

            assert_eq!(
                process_key_event(&mut rt, vk, false, true),
                KeyAction { swallow: true, send_menu_mask: false }
            );
            assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::RecordingStop)));
        }
    }

    #[test]
    fn menu_mask_applies_only_to_unswallowed_alt_or_win_combos() {
        // Ctrl + Alt talk combo (includes locked stop tap) masks Alt menu
        let hold = vec![key_code_to_vk("ControlLeft").unwrap(), key_code_to_vk("AltLeft").unwrap()];
        let (mut rt, rx) = test_runtime(hold, Vec::new());
        assert_eq!(
            process_key_event(&mut rt, 0xA2, true, false),
            KeyAction { swallow: false, send_menu_mask: false }
        );
        assert_eq!(
            process_key_event(&mut rt, 0xA4, true, false),
            KeyAction { swallow: false, send_menu_mask: true }
        );
        assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::RecordingStart { locked: false })));
        assert!(!process_key_event(&mut rt, 0xA4, false, true).swallow);
        assert!(!process_key_event(&mut rt, 0xA2, false, true).swallow);
        assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::RecordingStop)));

        // Non-Alt/Win combo (Ctrl + Shift + O) never injects menu mask
        let hold2 = vec![key_code_to_vk("F9").unwrap()];
        let cycle2 = vec![
            key_code_to_vk("ControlLeft").unwrap(),
            key_code_to_vk("ShiftLeft").unwrap(),
            key_code_to_vk("KeyO").unwrap(),
        ];
        let (mut rt2, rx2) = test_runtime(hold2, cycle2);
        assert!(!process_key_event(&mut rt2, 0xA2, true, false).swallow);
        assert!(!process_key_event(&mut rt2, 0xA0, true, false).swallow);
        assert_eq!(
            process_key_event(&mut rt2, 0x4F, true, false),
            KeyAction { swallow: true, send_menu_mask: false }
        );
        assert!(matches!(rx2.try_recv(), Ok(HotkeyEvent::CycleStyle)));
    }
}
