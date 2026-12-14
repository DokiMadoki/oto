use crate::clipboard;
use crate::{ActiveAppInfo, HotkeyEvent, PlatformError};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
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

struct HookRuntime {
    keys: Vec<u32>,
    cycle_keys: Vec<u32>,
    watched_keys: HashSet<u32>,
    down: HashSet<u32>,
    swallowed: HashSet<u32>,
    hands_free: bool,
    paused: AtomicBool,
    combo_active: bool,
    cycle_active: bool,
    recording: bool,
    locked: bool,
    stop_on_release: bool,
    press_started_at: Option<Instant>,
    last_short_tap_at: Option<Instant>,
    callback: Arc<dyn Fn(HotkeyEvent) + Send + Sync>,
}

static ACTIVE_HOOK: OnceLock<Mutex<Option<Arc<Mutex<HookRuntime>>>>> = OnceLock::new();

fn hook_slot() -> &'static Mutex<Option<Arc<Mutex<HookRuntime>>>> {
    ACTIVE_HOOK.get_or_init(|| Mutex::new(None))
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut swallow = false;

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
                        if !rt.paused.load(Ordering::Relaxed) && rt.watched_keys.contains(&vk) {
                            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

                            if is_down {
                                rt.down.insert(vk);
                                if !is_modifier_vk(vk) {
                                    let hold_ready = rt.keys.contains(&vk)
                                        && rt
                                            .keys
                                            .iter()
                                            .all(|&k| k == vk || rt.down.contains(&k));
                                    let cycle_ready = !rt.recording
                                        && rt.cycle_keys.contains(&vk)
                                        && rt
                                            .cycle_keys
                                            .iter()
                                            .all(|&k| k == vk || rt.down.contains(&k));
                                    if hold_ready || cycle_ready {
                                        rt.swallowed.insert(vk);
                                        swallow = true;
                                    }
                                }
                            } else if is_up {
                                rt.down.remove(&vk);
                                if rt.swallowed.remove(&vk) {
                                    swallow = true;
                                }
                            }

                            let all_down = !rt.keys.is_empty()
                                && rt.keys.iter().all(|k| rt.down.contains(k));
                            process_combo_transition(&mut rt, all_down);

                            let cycle_down = !rt.cycle_keys.is_empty()
                                && rt.cycle_keys.iter().all(|k| rt.down.contains(k));
                            if cycle_down && !rt.cycle_active {
                                rt.cycle_active = true;
                                if !rt.recording {
                                    let cb = Arc::clone(&rt.callback);
                                    cb(HotkeyEvent::CycleStyle);
                                }
                            } else if !cycle_down {
                                rt.cycle_active = false;
                            }
                        }
                    }
                }
            }
        }
    }

    if swallow {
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
            let cb = Arc::clone(&rt.callback);
            cb(HotkeyEvent::RecordingStart { locked: false });
        }
    } else if !all_down && rt.combo_active {
        rt.combo_active = false;
        if rt.locked {
            if rt.stop_on_release {
                rt.recording = false;
                rt.locked = false;
                rt.stop_on_release = false;
                rt.press_started_at = None;
                let cb = Arc::clone(&rt.callback);
                cb(HotkeyEvent::RecordingStop);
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
                let cb = Arc::clone(&rt.callback);
                cb(HotkeyEvent::RecordingStop);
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
        let mut watched_keys: HashSet<u32> = keys.iter().copied().collect();
        watched_keys.extend(cycle_vks.iter().copied());

        let runtime = Arc::new(Mutex::new(HookRuntime {
            keys,
            cycle_keys: cycle_vks,
            watched_keys,
            down: HashSet::new(),
            swallowed: HashSet::new(),
            hands_free,
            paused: AtomicBool::new(false),
            combo_active: false,
            cycle_active: false,
            recording: false,
            locked: false,
            stop_on_release: false,
            press_started_at: None,
            last_short_tap_at: None,
            callback: Arc::clone(&callback),
        }));

        if let Ok(mut slot) = hook_slot().lock() {
            *slot = Some(Arc::clone(&runtime));
        }

        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_clone = Arc::clone(&thread_id);
        let rt_clone = Arc::clone(&runtime);
        let cb_clone = Arc::clone(&callback);

        let join = thread::Builder::new()
            .name("voiceflow-hotkey".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                tid_clone.store(tid, Ordering::SeqCst);

                let hmod = GetModuleHandleW(None).unwrap_or_default();
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hmod, 0);

                match hook {
                    Ok(hhook) => {
                        cb_clone(HotkeyEvent::HookStatus {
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
                                    if rt.locked {
                                        if let Some(started) = rt.press_started_at {
                                            if started.elapsed() > MAX_LOCKED_RECORDING {
                                                rt.recording = false;
                                                rt.locked = false;
                                                rt.stop_on_release = false;
                                                rt.press_started_at = None;
                                                let cb = Arc::clone(&rt.callback);
                                                cb(HotkeyEvent::RecordingStop);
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
                        cb_clone(HotkeyEvent::HookStatus {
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
