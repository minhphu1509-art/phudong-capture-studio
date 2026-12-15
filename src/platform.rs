#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    Region,
    FullScreen,
    Window,
    Scroll,
    RecordFull,
    RecordRegion,
    RecordToggle,
    PauseToggle,
    CompactBar,
    Show,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBindings {
    pub region: String,
    pub full: String,
    pub window: String,
    pub record: String,
    pub pause: String,
}

impl Default for HotkeyBindings {
    fn default() -> Self {
        Self {
            region: "PrintScreen".into(),
            full: "Ctrl+PrintScreen".into(),
            window: "Alt+PrintScreen".into(),
            record: "Shift+PrintScreen".into(),
            pause: "Ctrl+Shift+P".into(),
        }
    }
}

pub fn set_autostart(enabled: bool) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let auto = auto_launch::AutoLaunchBuilder::new()
        .set_app_name("PhuDong Capture Studio")
        .set_app_path(&exe.to_string_lossy())
        .build()?;
    if enabled {
        auto.enable()?;
    } else {
        auto.disable()?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    use windows::core::w;

    unsafe {
        match CreateMutexW(None, false, w!("Local\\PhuDongCaptureStudio_SingleInstance")) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    if let Ok(hwnd) = FindWindowW(None, w!("PhuDong Capture Studio")) {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                    return None;
                }
                Some(SingleInstanceGuard(handle))
            }
            Err(_) => Some(SingleInstanceGuard(HANDLE::default())),
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub struct SingleInstanceGuard;

#[cfg(not(target_os = "windows"))]
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

/// Decodes incoming Win32 UTF-16 (`WM_CHAR` / `WM_IME_CHAR`) and UTF-32 (`WM_UNICHAR`)
/// code units into printable Unicode characters, handling surrogate pairs and filtering
/// control / private-use characters.
#[derive(Default)]
struct UnicodeInputBuffer {
    pending_high_surrogate: Option<u16>,
    text: String,
}

impl UnicodeInputBuffer {
    fn is_printable(ch: char) -> bool {
        let in_pua = ('\u{e000}'..='\u{f8ff}').contains(&ch)
            || ('\u{f0000}'..='\u{ffffd}').contains(&ch)
            || ('\u{100000}'..='\u{10fffd}').contains(&ch);
        !in_pua && !ch.is_control()
    }

    fn push_utf16(&mut self, unit: u16) -> bool {
        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_high_surrogate = Some(unit);
            return false;
        }
        if (0xDC00..=0xDFFF).contains(&unit) {
            if let Some(high) = self.pending_high_surrogate.take() {
                let cp = 0x10000 + (((high as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
                if let Some(ch) = char::from_u32(cp)
                    && Self::is_printable(ch)
                {
                    self.text.push(ch);
                    return true;
                }
            }
            return false;
        }
        self.pending_high_surrogate = None;
        if let Some(ch) = char::from_u32(unit as u32)
            && Self::is_printable(ch)
        {
            self.text.push(ch);
            return true;
        }
        false
    }

    fn push_utf32(&mut self, codepoint: u32) -> bool {
        self.pending_high_surrogate = None;
        if let Some(ch) = char::from_u32(codepoint)
            && Self::is_printable(ch)
        {
            self.text.push(ch);
            return true;
        }
        false
    }

    fn take(&mut self) -> Option<String> {
        if self.text.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.text))
        }
    }
}

/// Mirrors winit 0.30's `WM_KEYDOWN` / `WM_CHAR` pairing state so we can detect when
/// `winit` + `egui-winit` will drop Vietnamese characters (e.g. UniKey/EVKey sending
/// `WM_KEYDOWN(VK_BACK)` + `WM_CHAR(0x08)` immediately followed by `WM_CHAR('á')`,
/// which winit coalesces into `"\x08á"` and egui-winit discards as non-printable).
#[derive(Default)]
struct KeyCharPairing {
    winit_expecting_char: bool,
    paired_with_process_key: bool,
    paired_with_control_key: bool,
    coalesced_control_char: bool,
}

impl KeyCharPairing {
    fn on_keydown(&mut self, next_belongs: bool, is_process_key: bool, is_control_key: bool) {
        self.coalesced_control_char = false;
        if next_belongs {
            if is_process_key {
                // winit attaches WM_CHAR to NamedKey::Process, which egui-winit drops.
                self.winit_expecting_char = false;
                self.paired_with_process_key = true;
                self.paired_with_control_key = false;
            } else {
                self.winit_expecting_char = true;
                self.paired_with_process_key = false;
                self.paired_with_control_key = is_control_key;
            }
        } else {
            self.winit_expecting_char = false;
            self.paired_with_process_key = false;
            self.paired_with_control_key = false;
        }
    }

    fn on_deadchar(&mut self) {
        self.winit_expecting_char = false;
        self.paired_with_process_key = false;
        self.paired_with_control_key = false;
        self.coalesced_control_char = false;
    }

    /// Returns `(buffer_unit, forward_to_winit)`.
    fn on_char(&mut self, unit: u16, more_char_coming: bool) -> (bool, bool) {
        let is_ctrl_unit = unit < 0x20 || unit == 0x7F;
        let expecting = self.winit_expecting_char;
        let process_paired = self.paired_with_process_key;
        let control_paired = self.paired_with_control_key;
        let mut coalesced_ctrl = self.coalesced_control_char;

        let (buffer_unit, forward_to_winit) = if expecting {
            if is_ctrl_unit && more_char_coming {
                coalesced_ctrl = true;
                (false, true)
            } else if coalesced_ctrl || (control_paired && !is_ctrl_unit) {
                (!is_ctrl_unit, true)
            } else {
                (false, true)
            }
        } else {
            (!is_ctrl_unit, process_paired)
        };

        if !more_char_coming {
            self.winit_expecting_char = false;
            self.paired_with_process_key = false;
            self.paired_with_control_key = false;
            self.coalesced_control_char = false;
        } else {
            self.coalesced_control_char = coalesced_ctrl;
        }

        (buffer_unit, forward_to_winit)
    }
}

#[cfg(target_os = "windows")]
mod unicode_hook {
    use super::{KeyCharPairing, UnicodeInputBuffer};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::Ime::{
        GCS_RESULTSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_BACK, VK_ESCAPE, VK_F4, VK_PROCESSKEY, VK_RETURN, VK_TAB,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, MSG, PM_NOREMOVE, PeekMessageW,
        SetWindowLongPtrW, UNICODE_NOCHAR, WM_CHAR, WM_DEADCHAR, WM_IME_CHAR, WM_IME_COMPOSITION,
        WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYFIRST, WM_KEYLAST,
        WM_KEYUP, WM_NCDESTROY, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
        WM_UNICHAR, WNDPROC,
    };

    struct SubclassEntry {
        prev_proc: isize,
        pairing: KeyCharPairing,
        ime_composing: bool,
        on_text: Arc<dyn Fn() + Send + Sync>,
    }

    struct HookState {
        windows: HashMap<isize, SubclassEntry>,
        buffer: UnicodeInputBuffer,
    }

    static HOOK_STATE: OnceLock<Mutex<HookState>> = OnceLock::new();

    fn state() -> &'static Mutex<HookState> {
        HOOK_STATE.get_or_init(|| {
            Mutex::new(HookState {
                windows: HashMap::new(),
                buffer: UnicodeInputBuffer::default(),
            })
        })
    }

    unsafe fn peek_next_kbd_msg(hwnd: HWND) -> Option<MSG> {
        let mut msg = MSG::default();
        let has = unsafe { PeekMessageW(&mut msg, Some(hwnd), WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE) };
        has.as_bool().then_some(msg)
    }

    unsafe fn read_ime_result_utf16(hwnd: HWND) -> Vec<u16> {
        let himc = unsafe { ImmGetContext(hwnd) };
        if himc.is_invalid() {
            return Vec::new();
        }
        let byte_len = unsafe { ImmGetCompositionStringW(himc, GCS_RESULTSTR, None, 0) };
        let mut units = Vec::new();
        if byte_len > 0 {
            let count = (byte_len as usize) / 2;
            units.resize(count, 0u16);
            let copied = unsafe {
                ImmGetCompositionStringW(
                    himc,
                    GCS_RESULTSTR,
                    Some(units.as_mut_ptr() as *mut _),
                    (count * 2) as u32,
                )
            };
            if copied > 0 {
                units.truncate((copied as usize) / 2);
            } else {
                units.clear();
            }
        }
        let _ = unsafe { ImmReleaseContext(hwnd, himc) };
        units
    }

    unsafe fn call_prev(prev_proc: isize, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if prev_proc != 0 {
            let proc: WNDPROC = unsafe { std::mem::transmute(prev_proc) };
            unsafe { CallWindowProcW(proc, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }

    unsafe extern "system" fn unicode_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let key = hwnd.0 as isize;
        let prev_proc = {
            let guard = state().lock().unwrap();
            guard.windows.get(&key).map(|e| e.prev_proc).unwrap_or(0)
        };

        match msg {
            WM_NCDESTROY => {
                if let Ok(mut guard) = state().lock() {
                    guard.windows.remove(&key);
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wparam.0 as u16;
                let is_sys_f4 = msg == WM_SYSKEYDOWN && vk == VK_F4.0;
                let next_belongs = if is_sys_f4 {
                    false
                } else {
                    unsafe { peek_next_kbd_msg(hwnd) }
                        .map(|m| {
                            !matches!(
                                m.message,
                                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
                            )
                        })
                        .unwrap_or(false)
                };
                let is_process_key = vk == VK_PROCESSKEY.0;
                let is_control_key =
                    vk == VK_BACK.0 || vk == VK_RETURN.0 || vk == VK_TAB.0 || vk == VK_ESCAPE.0;
                if let Ok(mut guard) = state().lock()
                    && let Some(entry) = guard.windows.get_mut(&key)
                {
                    entry
                        .pairing
                        .on_keydown(next_belongs, is_process_key, is_control_key);
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_DEADCHAR | WM_SYSDEADCHAR => {
                if let Ok(mut guard) = state().lock()
                    && let Some(entry) = guard.windows.get_mut(&key)
                {
                    entry.pairing.on_deadchar();
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_CHAR | WM_SYSCHAR => {
                let unit = wparam.0 as u16;
                let more_char_coming = unsafe { peek_next_kbd_msg(hwnd) }
                    .map(|m| matches!(m.message, WM_CHAR | WM_SYSCHAR))
                    .unwrap_or(false);
                let (forward_to_winit, repaint_cb) = {
                    let mut guard = state().lock().unwrap();
                    let (buffer_unit, forward, cb) = match guard.windows.get_mut(&key) {
                        Some(entry) => {
                            let (buf, fwd) = entry.pairing.on_char(unit, more_char_coming);
                            (buf, fwd, Some(entry.on_text.clone()))
                        }
                        None => (false, true, None),
                    };
                    if buffer_unit {
                        let pushed = guard.buffer.push_utf16(unit);
                        (forward, pushed.then_some(cb).flatten())
                    } else {
                        (forward, None)
                    }
                };
                if let Some(cb) = repaint_cb {
                    cb();
                }
                if forward_to_winit {
                    return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
                }
                return LRESULT(0);
            }
            WM_IME_STARTCOMPOSITION => {
                if let Ok(mut guard) = state().lock()
                    && let Some(entry) = guard.windows.get_mut(&key)
                {
                    entry.ime_composing = true;
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_IME_ENDCOMPOSITION => {
                if let Ok(mut guard) = state().lock()
                    && let Some(entry) = guard.windows.get_mut(&key)
                {
                    entry.ime_composing = false;
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_IME_COMPOSITION => {
                let has_result = (lparam.0 as u32 & GCS_RESULTSTR.0) != 0;
                let is_composing = state()
                    .lock()
                    .ok()
                    .and_then(|g| g.windows.get(&key).map(|e| e.ime_composing))
                    .unwrap_or(true);
                if has_result && !is_composing {
                    let units = unsafe { read_ime_result_utf16(hwnd) };
                    if !units.is_empty() {
                        let repaint_cb = {
                            let mut guard = state().lock().unwrap();
                            let mut pushed_any = false;
                            for unit in units {
                                if guard.buffer.push_utf16(unit) {
                                    pushed_any = true;
                                }
                            }
                            if pushed_any {
                                guard.windows.get(&key).map(|e| e.on_text.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(cb) = repaint_cb {
                            cb();
                        }
                    }
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_IME_CHAR => {
                let repaint_cb = {
                    let mut guard = state().lock().unwrap();
                    let pushed = guard.buffer.push_utf16(wparam.0 as u16);
                    if pushed {
                        guard.windows.get(&key).map(|e| e.on_text.clone())
                    } else {
                        None
                    }
                };
                if let Some(cb) = repaint_cb {
                    cb();
                }
                return LRESULT(0);
            }
            WM_UNICHAR => {
                if wparam.0 as u32 == UNICODE_NOCHAR {
                    return LRESULT(1);
                }
                let repaint_cb = {
                    let mut guard = state().lock().unwrap();
                    let pushed = guard.buffer.push_utf32(wparam.0 as u32);
                    if pushed {
                        guard.windows.get(&key).map(|e| e.on_text.clone())
                    } else {
                        None
                    }
                };
                if let Some(cb) = repaint_cb {
                    cb();
                }
                return LRESULT(0);
            }
            _ => {}
        }

        unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) }
    }

    pub fn install(hwnd: isize, on_text: impl Fn() + Send + Sync + 'static) {
        if hwnd == 0 {
            return;
        }
        let mut guard = state().lock().unwrap();
        if guard.windows.contains_key(&hwnd) {
            return;
        }
        let prev = unsafe {
            SetWindowLongPtrW(
                HWND(hwnd as *mut _),
                GWLP_WNDPROC,
                unicode_wndproc as *const () as usize as isize,
            )
        };
        if prev != 0 {
            guard.windows.insert(
                hwnd,
                SubclassEntry {
                    prev_proc: prev,
                    pairing: KeyCharPairing::default(),
                    ime_composing: false,
                    on_text: Arc::new(on_text),
                },
            );
        }
    }

    pub fn take_pending_text() -> Option<String> {
        state().lock().ok()?.buffer.take()
    }
}

/// Subclasses the Win32 window so orphaned `WM_CHAR`, `WM_UNICHAR`, `WM_IME_CHAR`,
/// and `VK_PROCESSKEY`-paired `WM_CHAR` messages sent by Vietnamese input methods
/// (UniKey, EVKey, OpenKey, GoTiengViet, Windows Telex/VNI) are not dropped by winit.
#[cfg(target_os = "windows")]
pub fn install_unicode_input_hook(hwnd: isize, on_text: impl Fn() + Send + Sync + 'static) {
    unicode_hook::install(hwnd, on_text);
}

#[cfg(not(target_os = "windows"))]
pub fn install_unicode_input_hook(_hwnd: isize, _on_text: impl Fn() + Send + Sync + 'static) {}

/// Drains any Vietnamese/Unicode characters captured by the Win32 subclass hook.
#[cfg(target_os = "windows")]
pub fn take_pending_unicode_text() -> Option<String> {
    unicode_hook::take_pending_text()
}

#[cfg(not(target_os = "windows"))]
pub fn take_pending_unicode_text() -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
mod inner {
    use super::{AppCommand, HotkeyBindings};
    use global_hotkey::{
        GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
        hotkey::{Code, HotKey, Modifiers},
    };
    use tray_icon::{
        TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    pub fn parse_hotkey(spec: &str) -> Option<HotKey> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut mods = Modifiers::empty();
        let mut key: Option<Code> = None;

        for raw in trimmed.split('+') {
            let token = raw.trim();
            if token.is_empty() {
                return None;
            }
            match token.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods |= Modifiers::CONTROL,
                "alt" => mods |= Modifiers::ALT,
                "shift" => mods |= Modifiers::SHIFT,
                "win" | "super" | "meta" => mods |= Modifiers::META,
                other => {
                    if key.is_some() {
                        return None;
                    }
                    let code = match other {
                        "printscreen" | "prtsc" => Code::PrintScreen,
                        "f1" => Code::F1,
                        "f2" => Code::F2,
                        "f3" => Code::F3,
                        "f4" => Code::F4,
                        "f5" => Code::F5,
                        "f6" => Code::F6,
                        "f7" => Code::F7,
                        "f8" => Code::F8,
                        "f9" => Code::F9,
                        "f10" => Code::F10,
                        "f11" => Code::F11,
                        "f12" => Code::F12,
                        "a" => Code::KeyA,
                        "b" => Code::KeyB,
                        "c" => Code::KeyC,
                        "d" => Code::KeyD,
                        "e" => Code::KeyE,
                        "f" => Code::KeyF,
                        "g" => Code::KeyG,
                        "h" => Code::KeyH,
                        "i" => Code::KeyI,
                        "j" => Code::KeyJ,
                        "k" => Code::KeyK,
                        "l" => Code::KeyL,
                        "m" => Code::KeyM,
                        "n" => Code::KeyN,
                        "o" => Code::KeyO,
                        "p" => Code::KeyP,
                        "q" => Code::KeyQ,
                        "r" => Code::KeyR,
                        "s" => Code::KeyS,
                        "t" => Code::KeyT,
                        "u" => Code::KeyU,
                        "v" => Code::KeyV,
                        "w" => Code::KeyW,
                        "x" => Code::KeyX,
                        "y" => Code::KeyY,
                        "z" => Code::KeyZ,
                        "0" => Code::Digit0,
                        "1" => Code::Digit1,
                        "2" => Code::Digit2,
                        "3" => Code::Digit3,
                        "4" => Code::Digit4,
                        "5" => Code::Digit5,
                        "6" => Code::Digit6,
                        "7" => Code::Digit7,
                        "8" => Code::Digit8,
                        "9" => Code::Digit9,
                        "space" => Code::Space,
                        "insert" => Code::Insert,
                        "delete" => Code::Delete,
                        "home" => Code::Home,
                        "end" => Code::End,
                        "pause" => Code::Pause,
                        _ => return None,
                    };
                    key = Some(code);
                }
            }
        }

        let code = key?;
        let modifiers = if mods.is_empty() { None } else { Some(mods) };
        Some(HotKey::new(modifiers, code))
    }

    pub struct Platform {
        hotkeys: Option<GlobalHotKeyManager>,
        tray: Option<TrayIcon>,
        registered: Vec<(HotKey, AppCommand)>,
        manager_error: Option<String>,
        tray_error: Option<String>,
        pub status: String,
    }

    impl Platform {
        pub fn new() -> Self {
            Self::new_with_hotkeys(&HotkeyBindings::default())
        }

        pub fn new_with_hotkeys(bindings: &HotkeyBindings) -> Self {
            let mut manager_error = None;
            let manager = match GlobalHotKeyManager::new() {
                Ok(manager) => Some(manager),
                Err(e) => {
                    manager_error = Some(format!("Không đăng ký được phím tắt toàn cục: {e}"));
                    None
                }
            };
            let mut tray_error = None;
            let tray = match build_tray() {
                Ok(t) => Some(t),
                Err(e) => {
                    tray_error = Some(e);
                    None
                }
            };
            let mut platform = Self {
                hotkeys: manager,
                tray,
                registered: Vec::new(),
                manager_error,
                tray_error,
                status: String::new(),
            };
            platform.rebind(bindings);
            platform
        }

        pub fn rebind(&mut self, bindings: &HotkeyBindings) {
            let mut status = Vec::new();
            if let Some(ref manager) = self.hotkeys {
                for (hk, _) in self.registered.drain(..) {
                    let _ = manager.unregister(hk);
                }
                let specs = [
                    (&bindings.region, AppCommand::Region),
                    (&bindings.full, AppCommand::FullScreen),
                    (&bindings.window, AppCommand::Window),
                    (&bindings.record, AppCommand::RecordToggle),
                    (&bindings.pause, AppCommand::PauseToggle),
                ];
                for (spec, command) in specs {
                    let trimmed = spec.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    match parse_hotkey(trimmed) {
                        Some(hotkey) => match manager.register(hotkey) {
                            Ok(()) => self.registered.push((hotkey, command)),
                            Err(e) => status.push(format!(
                                "Phím tắt {trimmed} đang bị ứng dụng khác dùng ({e})"
                            )),
                        },
                        None => status.push(format!("Phím tắt không hợp lệ: {trimmed}")),
                    }
                }
            } else if let Some(ref err) = self.manager_error {
                status.push(err.clone());
            }
            if let Some(ref err) = self.tray_error {
                status.push(err.clone());
            }
            self.status = status.join(" · ");
        }

        pub fn set_recording_state(&self, recording: bool, paused: bool) {
            if let Some(ref tray) = self.tray {
                let tooltip = if recording && paused {
                    "PhuDong Capture Studio — TẠM DỪNG"
                } else if recording {
                    "PhuDong Capture Studio — ĐANG QUAY"
                } else {
                    "PhuDong Capture Studio"
                };
                let _ = tray.set_tooltip(Some(tooltip));
            }
        }

        pub fn poll(&self) -> Vec<AppCommand> {
            let mut out = Vec::new();
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.state == HotKeyState::Pressed
                    && let Some((_, cmd)) =
                        self.registered.iter().find(|(hk, _)| hk.id() == event.id)
                {
                    out.push(*cmd);
                }
            }
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                out.push(match event.id.as_ref() {
                    "region" => AppCommand::Region,
                    "full" => AppCommand::FullScreen,
                    "window" => AppCommand::Window,
                    "scroll" => AppCommand::Scroll,
                    "record_full" => AppCommand::RecordFull,
                    "record_region" => AppCommand::RecordRegion,
                    "record" => AppCommand::RecordToggle,
                    "compact" => AppCommand::CompactBar,
                    "quit" => AppCommand::Quit,
                    _ => AppCommand::Show,
                });
            }
            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                    out.push(AppCommand::Show);
                }
            }
            out
        }
    }

    impl Default for Platform {
        fn default() -> Self {
            Self::new()
        }
    }

    fn build_tray() -> Result<TrayIcon, String> {
        let menu = Menu::new();
        for (id, label) in [
            ("show", "Mở PhuDong Capture Studio"),
            ("compact", "Thanh công cụ nổi phía trên"),
        ] {
            menu.append(&MenuItem::with_id(id, label, true, None))
                .map_err(|e| e.to_string())?;
        }
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|e| e.to_string())?;
        for (id, label) in [
            ("region", "Chụp vùng  (PrintScreen)"),
            ("full", "Chụp toàn màn hình  (Ctrl+PrintScreen)"),
            ("window", "Chụp cửa sổ  (Alt+PrintScreen)"),
            ("scroll", "Chụp cuộn trang  (Beta)"),
        ] {
            menu.append(&MenuItem::with_id(id, label, true, None))
                .map_err(|e| e.to_string())?;
        }
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|e| e.to_string())?;
        for (id, label) in [
            ("record_full", "Quay video toàn màn hình"),
            ("record_region", "Quay video vùng chọn"),
            ("record", "Quay / dừng quay  (Shift+PrintScreen)"),
        ] {
            menu.append(&MenuItem::with_id(id, label, true, None))
                .map_err(|e| e.to_string())?;
        }
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|e| e.to_string())?;
        menu.append(&MenuItem::with_id("quit", "Thoát", true, None))
            .map_err(|e| e.to_string())?;
        let icon_img = image::load_from_memory(include_bytes!("../assets/icon.png"))
            .map_err(|e| e.to_string())?
            .resize(32, 32, image::imageops::FilterType::Triangle)
            .to_rgba8();
        let (w, h) = (icon_img.width(), icon_img.height());
        let icon =
            tray_icon::Icon::from_rgba(icon_img.into_raw(), w, h).map_err(|e| e.to_string())?;
        TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("PhuDong Capture Studio")
            .with_icon(icon)
            .build()
            .map_err(|e| format!("Không tạo được biểu tượng khay hệ thống: {e}"))
    }
}

#[cfg(not(target_os = "windows"))]
mod inner {
    use super::{AppCommand, HotkeyBindings};
    pub struct Platform {
        pub status: String,
    }
    impl Platform {
        pub fn new() -> Self {
            Self::new_with_hotkeys(&HotkeyBindings::default())
        }
        pub fn new_with_hotkeys(_bindings: &HotkeyBindings) -> Self {
            Self {
                status: "Phím tắt toàn cục và khay hệ thống được bật trên Windows.".into(),
            }
        }
        pub fn rebind(&mut self, _bindings: &HotkeyBindings) {}
        pub fn set_recording_state(&self, _recording: bool, _paused: bool) {}
        pub fn poll(&self) -> Vec<AppCommand> {
            Vec::new()
        }
    }

    impl Default for Platform {
        fn default() -> Self {
            Self::new()
        }
    }
}

pub use inner::Platform;
#[cfg(target_os = "windows")]
pub use inner::parse_hotkey;

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::parse_hotkey;
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};

    #[test]
    fn parses_modifiers_and_keys() {
        assert_eq!(
            parse_hotkey("PrintScreen"),
            Some(HotKey::new(None, Code::PrintScreen))
        );
        assert_eq!(
            parse_hotkey("PrtSc"),
            Some(HotKey::new(None, Code::PrintScreen))
        );
        assert_eq!(
            parse_hotkey("Ctrl+PrintScreen"),
            Some(HotKey::new(Some(Modifiers::CONTROL), Code::PrintScreen))
        );
        assert_eq!(
            parse_hotkey("Control+Shift+P"),
            Some(HotKey::new(
                Some(Modifiers::CONTROL | Modifiers::SHIFT),
                Code::KeyP
            ))
        );
        assert_eq!(
            parse_hotkey("Alt + F9"),
            Some(HotKey::new(Some(Modifiers::ALT), Code::F9))
        );
        assert_eq!(
            parse_hotkey("Win+Super+0"),
            Some(HotKey::new(Some(Modifiers::META), Code::Digit0))
        );
        assert_eq!(
            parse_hotkey("Shift+Space"),
            Some(HotKey::new(Some(Modifiers::SHIFT), Code::Space))
        );
        assert_eq!(
            parse_hotkey("Insert"),
            Some(HotKey::new(None, Code::Insert))
        );
        assert_eq!(
            parse_hotkey("Delete"),
            Some(HotKey::new(None, Code::Delete))
        );
        assert_eq!(parse_hotkey("Home"), Some(HotKey::new(None, Code::Home)));
        assert_eq!(parse_hotkey("End"), Some(HotKey::new(None, Code::End)));
        assert_eq!(parse_hotkey("Pause"), Some(HotKey::new(None, Code::Pause)));
    }

    #[test]
    fn rejects_invalid_hotkeys() {
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("   "), None);
        assert_eq!(parse_hotkey("Ctrl+Shift"), None);
        assert_eq!(parse_hotkey("Ctrl+A+B"), None);
        assert_eq!(parse_hotkey("Ctrl+"), None);
        assert_eq!(parse_hotkey("Ctrl+UnknownKey"), None);
    }

    #[test]
    fn unicode_buffer_decodes_vietnamese_and_surrogates() {
        let mut buf = super::UnicodeInputBuffer::default();
        for unit in "Tiếng Việt — Chú thích đĐ ưƯ ơƠ".encode_utf16() {
            assert!(buf.push_utf16(unit));
        }
        // Control chars (Backspace, CR, LF, ESC) must be ignored
        assert!(!buf.push_utf16(0x0008));
        assert!(!buf.push_utf16(0x000D));
        assert!(!buf.push_utf16(0x000A));
        assert!(!buf.push_utf16(0x001B));
        // Surrogate pair (😀 U+1F600 = 0xD83D 0xDE00)
        assert!(!buf.push_utf16(0xD83D));
        assert!(buf.push_utf16(0xDE00));
        // Direct UTF-32 (WM_UNICHAR) for 'ệ' (U+1EC7)
        assert!(buf.push_utf32('ệ' as u32));

        assert_eq!(
            buf.take().as_deref(),
            Some("Tiếng Việt — Chú thích đĐ ưƯ ơƠ😀ệ")
        );
        assert_eq!(buf.take(), None);
    }

    #[test]
    fn key_char_pairing_captures_coalesced_vietnamese_after_backspace() {
        let mut pairing = super::KeyCharPairing::default();
        let mut buf = super::UnicodeInputBuffer::default();

        // Normal ASCII 'a' -> handled by winit, not buffered
        pairing.on_keydown(true, false, false);
        assert_eq!(pairing.on_char('a' as u16, false), (false, true));

        // Standalone Backspace -> handled by winit, not buffered
        pairing.on_keydown(true, false, true);
        assert_eq!(pairing.on_char(0x0008, false), (false, true));

        // UniKey/EVKey: WM_KEYDOWN(VK_BACK) -> WM_CHAR(0x08) -> WM_CHAR('á')
        pairing.on_keydown(true, false, true);
        let (buf_bs, fwd_bs) = pairing.on_char(0x0008, true);
        assert!(!buf_bs && fwd_bs);
        let (buf_a, fwd_a) = pairing.on_char('á' as u16, false);
        assert!(buf_a && fwd_a);
        assert!(buf.push_utf16('á' as u16));

        // Multi-char replacement: WM_KEYDOWN(VK_BACK) -> WM_CHAR(0x08) -> 'ế', 'n', 'g'
        pairing.on_keydown(true, false, true);
        assert_eq!(pairing.on_char(0x0008, true), (false, true));
        for (idx, ch) in ['ế', 'n', 'g'].into_iter().enumerate() {
            let more = idx < 2;
            let (should_buf, should_fwd) = pairing.on_char(ch as u16, more);
            assert!(should_buf && should_fwd);
            assert!(buf.push_utf16(ch as u16));
        }

        // Next normal ASCII key after coalesced sequence must NOT be buffered
        pairing.on_keydown(true, false, false);
        assert_eq!(pairing.on_char('x' as u16, false), (false, true));

        assert_eq!(buf.take().as_deref(), Some("áếng"));
    }
}
