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
const WM_APP_SHOW_MAIN: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 42;

#[cfg(target_os = "windows")]
static SHOW_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM,
    };
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    use windows::core::w;

    unsafe {
        match CreateMutexW(None, false, w!("Local\\PhuDongCaptureStudio_SingleInstance")) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    if let Ok(hwnd) = FindWindowW(None, w!("PhuDong Capture Studio")) {
                        // Post a custom message handled by our WndProc so the running instance
                        // restores through AppCommand::Show without desyncing winit's VISIBLE flag.
                        let _ = PostMessageW(Some(hwnd), WM_APP_SHOW_MAIN, WPARAM(0), LPARAM(0));
                    }
                    return None;
                }
                Some(SingleInstanceGuard(handle))
            }
            Err(_) => Some(SingleInstanceGuard(HANDLE::default())),
        }
    }
}

#[cfg(target_os = "windows")]
pub fn take_show_request() -> bool {
    SHOW_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel)
}

#[cfg(not(target_os = "windows"))]
pub fn take_show_request() -> bool {
    false
}

/// Synchronously hides the given top-level Win32 window for clean screen capture,
/// disabling DWM fade-out transitions and flushing the DWM compositor.
#[cfg(target_os = "windows")]
pub fn hide_window_for_capture(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush, DwmSetWindowAttribute,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_HIDE, SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
    };

    if hwnd == 0 {
        return;
    }
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        let disable_transitions: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disable_transitions as *const _ as *const _,
            std::mem::size_of_val(&disable_transitions) as u32,
        );
        if floating_bar_win::is_supported() {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = DwmFlush();
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_window_for_capture(_hwnd: isize) {}

/// Synchronously restores a window hidden by `hide_window_for_capture`.
/// Calling Win32 `ShowWindow(SW_SHOW)` directly ensures the window is never left
/// stuck hidden even if winit's cached `WindowFlags::VISIBLE` was out of sync.
#[cfg(target_os = "windows")]
pub fn show_window_after_capture(hwnd: isize, focus: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_SHOW, SetForegroundWindow, SetWindowDisplayAffinity, ShowWindow, WDA_NONE,
    };

    if hwnd == 0 {
        return;
    }
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        if floating_bar_win::is_supported() {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        if focus {
            let _ = SetForegroundWindow(hwnd);
        }
        let enable_transitions: i32 = 0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &enable_transitions as *const _ as *const _,
            std::mem::size_of_val(&enable_transitions) as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn show_window_after_capture(_hwnd: isize, _focus: bool) {}

/// Waits for the Windows Desktop Window Manager to finish composing the next frame.
#[cfg(target_os = "windows")]
pub fn dwm_flush() {
    unsafe {
        let _ = windows::Win32::Graphics::Dwm::DwmFlush();
    }
}

#[cfg(not(target_os = "windows"))]
pub fn dwm_flush() {}

/// Returns true if the Escape key is currently pressed or was pressed since the last call.
#[cfg(target_os = "windows")]
pub fn is_escape_pressed() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    let state = unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 };
    (state & 0x8001) != 0
}

#[cfg(not(target_os = "windows"))]
pub fn is_escape_pressed() -> bool {
    false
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
            let guard = state().lock().unwrap_or_else(|e| e.into_inner());
            guard.windows.get(&key).map(|e| e.prev_proc).unwrap_or(0)
        };

        if msg == super::WM_APP_SHOW_MAIN {
            super::SHOW_REQUESTED.store(true, std::sync::atomic::Ordering::Release);
            let repaint_cb = {
                let guard = state().lock().unwrap_or_else(|e| e.into_inner());
                guard.windows.get(&key).map(|e| e.on_text.clone())
            };
            if let Some(cb) = repaint_cb {
                cb();
            }
            return LRESULT(0);
        }

        match msg {
            WM_NCDESTROY => {
                let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
                guard.windows.remove(&key);
                drop(guard);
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
                {
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = guard.windows.get_mut(&key) {
                        entry
                            .pairing
                            .on_keydown(next_belongs, is_process_key, is_control_key);
                    }
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_DEADCHAR | WM_SYSDEADCHAR => {
                {
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = guard.windows.get_mut(&key) {
                        entry.pairing.on_deadchar();
                    }
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_CHAR | WM_SYSCHAR => {
                let unit = wparam.0 as u16;
                let more_char_coming = unsafe { peek_next_kbd_msg(hwnd) }
                    .map(|m| matches!(m.message, WM_CHAR | WM_SYSCHAR))
                    .unwrap_or(false);
                let (forward_to_winit, repaint_cb) = {
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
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
                {
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = guard.windows.get_mut(&key) {
                        entry.ime_composing = true;
                    }
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_IME_ENDCOMPOSITION => {
                {
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = guard.windows.get_mut(&key) {
                        entry.ime_composing = false;
                    }
                }
                return unsafe { call_prev(prev_proc, hwnd, msg, wparam, lparam) };
            }
            WM_IME_COMPOSITION => {
                let has_result = (lparam.0 as u32 & GCS_RESULTSTR.0) != 0;
                let is_composing = {
                    let guard = state().lock().unwrap_or_else(|e| e.into_inner());
                    guard.windows.get(&key).map(|e| e.ime_composing).unwrap_or(true)
                };
                if has_result && !is_composing {
                    let units = unsafe { read_ime_result_utf16(hwnd) };
                    if !units.is_empty() {
                        let repaint_cb = {
                            let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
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
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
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
                    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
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
        let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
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
            if super::take_show_request() {
                out.push(AppCommand::Show);
            }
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FloatingBarMode {
    Hidden,
    Countdown {
        seconds_left: u64,
    },
    Starting,
    Recording {
        elapsed_secs: u64,
        paused: bool,
        can_pause: bool,
        laser_on: bool,
        has_webcam: bool,
        webcam_float: bool,
    },
    Stopping,
    Saved {
        file_name: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloatingBarState {
    pub mode: FloatingBarMode,
    pub dark_mode: bool,
    pub accent: [u8; 3],
    pub scale: f32,
    /// Monitor bounds in physical pixels `(x, y, width, height)`, used only for initial placement.
    pub monitor_rect: (i32, i32, i32, i32),
}

impl Default for FloatingBarState {
    fn default() -> Self {
        Self {
            mode: FloatingBarMode::Hidden,
            dark_mode: true,
            accent: [22, 119, 255],
            scale: 1.0,
            monitor_rect: (0, 0, 1920, 1080),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatingBarAction {
    Stop,
    TogglePause,
    Snapshot,
    ToggleLaser,
    ToggleWebcam,
    OpenVideo,
    OpenFolder,
    ExpandStudio,
    Dismiss,
    CancelCountdown,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarItemKind {
    Badge {
        dot: Option<[u8; 3]>,
        bg: [u8; 3],
        fg: [u8; 3],
        border: [u8; 3],
    },
    Label {
        fg: [u8; 3],
    },
    Button {
        action: FloatingBarAction,
        enabled: bool,
        style: BarButtonStyle,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarButtonStyle {
    Neutral,
    Active,
    Primary,
    Danger,
    Ghost,
}

#[derive(Debug, Clone)]
struct BarItem {
    rect: [i32; 4], // left, top, right, bottom
    text: String,
    kind: BarItemKind,
}

fn scale_px(logical: f32, scale: f32) -> i32 {
    (logical * scale.clamp(0.75, 3.0)).round() as i32
}

fn truncate_filename(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        return name.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

fn compute_floating_bar_layout(state: &FloatingBarState) -> (i32, i32, Vec<BarItem>) {
    let s = state.scale.clamp(0.75, 3.0);
    let height = scale_px(48.0, s);
    let pad_x = scale_px(12.0, s);
    let grip_w = scale_px(16.0, s);
    let gap = scale_px(6.0, s);
    let item_h = scale_px(30.0, s);
    let top = (height - item_h) / 2;
    let bottom = top + item_h;

    let mut x = pad_x + grip_w + gap;
    let mut items = Vec::with_capacity(8);

    let (err_bg, err_fg, err_bd) = if state.dark_mode {
        ([64, 22, 26], [255, 110, 115], [140, 38, 44])
    } else {
        ([255, 241, 240], [207, 19, 34], [255, 163, 158])
    };
    let (warn_bg, warn_fg, warn_bd) = if state.dark_mode {
        ([64, 46, 16], [250, 195, 70], [145, 102, 24])
    } else {
        ([255, 251, 230], [180, 105, 0], [255, 213, 145])
    };
    let (ok_bg, ok_fg, ok_bd) = if state.dark_mode {
        ([22, 56, 30], [115, 218, 130], [45, 128, 60])
    } else {
        ([246, 255, 237], [35, 120, 4], [183, 235, 143])
    };
    let (info_bg, info_fg, info_bd) = if state.dark_mode {
        ([20, 42, 68], [105, 177, 255], [40, 92, 155])
    } else {
        ([230, 244, 255], [9, 88, 217], [145, 202, 255])
    };
    let muted_fg = if state.dark_mode {
        [185, 192, 202]
    } else {
        [89, 89, 89]
    };

    let mut push_item = |w_logical: f32, text: String, kind: BarItemKind| {
        let w = scale_px(w_logical, s);
        items.push(BarItem {
            rect: [x, top, x + w, bottom],
            text,
            kind,
        });
        x += w + gap;
    };

    match &state.mode {
        FloatingBarMode::Hidden => return (scale_px(320.0, s), height, items),
        FloatingBarMode::Countdown { seconds_left } => {
            push_item(
                138.0,
                format!("Quay sau {}s…", (*seconds_left).max(1)),
                BarItemKind::Badge {
                    dot: Some([250, 173, 20]),
                    bg: warn_bg,
                    fg: warn_fg,
                    border: warn_bd,
                },
            );
            push_item(
                72.0,
                "Hủy".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::CancelCountdown,
                    enabled: true,
                    style: BarButtonStyle::Danger,
                },
            );
        }
        FloatingBarMode::Starting => {
            push_item(
                182.0,
                "Đang khởi động quay…".into(),
                BarItemKind::Badge {
                    dot: Some([250, 173, 20]),
                    bg: warn_bg,
                    fg: warn_fg,
                    border: warn_bd,
                },
            );
        }
        FloatingBarMode::Recording {
            elapsed_secs,
            paused,
            can_pause,
            laser_on,
            has_webcam,
            webcam_float,
        } => {
            let mm = elapsed_secs / 60;
            let ss = elapsed_secs % 60;
            if *paused {
                push_item(
                    138.0,
                    format!("TẠM DỪNG {mm:02}:{ss:02}"),
                    BarItemKind::Badge {
                        dot: Some([250, 173, 20]),
                        bg: warn_bg,
                        fg: warn_fg,
                        border: warn_bd,
                    },
                );
            } else {
                push_item(
                    104.0,
                    format!("REC {mm:02}:{ss:02}"),
                    BarItemKind::Badge {
                        dot: Some([255, 77, 79]),
                        bg: err_bg,
                        fg: err_fg,
                        border: err_bd,
                    },
                );
            }
            push_item(
                84.0,
                if *paused {
                    "Tiếp tục".into()
                } else {
                    "Tạm dừng".into()
                },
                BarItemKind::Button {
                    action: FloatingBarAction::TogglePause,
                    enabled: *can_pause,
                    style: BarButtonStyle::Neutral,
                },
            );
            push_item(
                60.0,
                "Chụp".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::Snapshot,
                    enabled: true,
                    style: BarButtonStyle::Neutral,
                },
            );
            push_item(
                62.0,
                "Laser".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::ToggleLaser,
                    enabled: true,
                    style: if *laser_on {
                        BarButtonStyle::Active
                    } else {
                        BarButtonStyle::Neutral
                    },
                },
            );
            if *has_webcam {
                push_item(
                    54.0,
                    "Cam".into(),
                    BarItemKind::Button {
                        action: FloatingBarAction::ToggleWebcam,
                        enabled: true,
                        style: if *webcam_float {
                            BarButtonStyle::Active
                        } else {
                            BarButtonStyle::Neutral
                        },
                    },
                );
            }
            push_item(
                104.0,
                "■ Dừng & Lưu".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::Stop,
                    enabled: true,
                    style: BarButtonStyle::Danger,
                },
            );
            push_item(
                76.0,
                "Mở rộng".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::ExpandStudio,
                    enabled: true,
                    style: BarButtonStyle::Ghost,
                },
            );
        }
        FloatingBarMode::Stopping => {
            push_item(
                168.0,
                "Đang lưu video…".into(),
                BarItemKind::Badge {
                    dot: Some([22, 119, 255]),
                    bg: info_bg,
                    fg: info_fg,
                    border: info_bd,
                },
            );
        }
        FloatingBarMode::Saved { file_name } => {
            push_item(
                118.0,
                "✓ Đã lưu video".into(),
                BarItemKind::Badge {
                    dot: None,
                    bg: ok_bg,
                    fg: ok_fg,
                    border: ok_bd,
                },
            );
            if !file_name.is_empty() {
                push_item(
                    148.0,
                    truncate_filename(file_name, 22),
                    BarItemKind::Label { fg: muted_fg },
                );
            }
            push_item(
                84.0,
                "Mở video".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::OpenVideo,
                    enabled: true,
                    style: BarButtonStyle::Primary,
                },
            );
            push_item(
                94.0,
                "Mở thư mục".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::OpenFolder,
                    enabled: true,
                    style: BarButtonStyle::Neutral,
                },
            );
            push_item(
                74.0,
                "Mở rộng".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::ExpandStudio,
                    enabled: true,
                    style: BarButtonStyle::Ghost,
                },
            );
            push_item(
                30.0,
                "×".into(),
                BarItemKind::Button {
                    action: FloatingBarAction::Dismiss,
                    enabled: true,
                    style: BarButtonStyle::Ghost,
                },
            );
        }
    }

    let total_w = (x - gap + pad_x).max(scale_px(220.0, s));
    (total_w, height, items)
}

fn hit_test_button(items: &[BarItem], x: i32, y: i32) -> Option<(usize, FloatingBarAction, bool)> {
    for (idx, item) in items.iter().enumerate() {
        if let BarItemKind::Button {
            action, enabled, ..
        } = item.kind
        {
            let [l, t, r, b] = item.rect;
            if x >= l && x < r && y >= t && y < b {
                return Some((idx, action, enabled));
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
mod floating_bar_win {
    use super::{
        BarButtonStyle, BarItem, BarItemKind, FloatingBarAction, FloatingBarMode, FloatingBarState,
        compute_floating_bar_layout, hit_test_button, scale_px,
    };
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GWLP_USERDATA, GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect, HTCAPTION,
        HTCLIENT, HWND_TOPMOST, IDC_HAND, IDC_SIZEALL, LWA_ALPHA, LoadCursorW, MSG, PostMessageW,
        PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_SHOWWINDOW, SetCursor, SetLayeredWindowAttributes,
        SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
        WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_EXITSIZEMOVE,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WM_SETCURSOR,
        WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::w;

    const WM_APP_SYNC: u32 = WM_APP + 17;
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const SRCCOPY: u32 = 0x00CC0020;
    const TRANSPARENT_BK: i32 = 1;
    const PS_SOLID: i32 = 0;
    const CLEARTYPE_QUALITY: u32 = 5;
    const DT_CENTER: u32 = 0x00000001;
    const DT_VCENTER: u32 = 0x00000004;
    const DT_SINGLELINE: u32 = 0x00000020;
    const DT_NOPREFIX: u32 = 0x00000800;

    #[repr(C)]
    struct OsVersionInfoExW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
        w_service_pack_major: u16,
        w_service_pack_minor: u16,
        w_suite_mask: u16,
        w_product_type: u8,
        w_reserved: u8,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: *mut c_void,
        f_erase: i32,
        rc_paint: RECT,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(lp_version_information: *mut OsVersionInfoExW) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn BeginPaint(hwnd: *mut c_void, lp_paint: *mut PaintStruct) -> *mut c_void;
        fn EndPaint(hwnd: *mut c_void, lp_paint: *const PaintStruct) -> i32;
        fn FillRect(hdc: *mut c_void, lprc: *const RECT, hbr: *mut c_void) -> i32;
        fn DrawTextW(
            hdc: *mut c_void,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut RECT,
            format: u32,
        ) -> i32;
        fn InvalidateRect(hwnd: *mut c_void, lp_rect: *const RECT, b_erase: i32) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateCompatibleBitmap(hdc: *mut c_void, cx: i32, cy: i32) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
        fn DeleteObject(ho: *mut c_void) -> i32;
        fn CreateSolidBrush(color: u32) -> *mut c_void;
        fn CreatePen(i_style: i32, c_width: i32, color: u32) -> *mut c_void;
        fn RoundRect(
            hdc: *mut c_void,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            width: i32,
            height: i32,
        ) -> i32;
        fn Ellipse(hdc: *mut c_void, left: i32, top: i32, right: i32, bottom: i32) -> i32;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> *mut c_void;
        fn BitBlt(
            hdc: *mut c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdc_src: *mut c_void,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> i32;
    }

    const fn colorref(c: [u8; 3]) -> u32 {
        (c[0] as u32) | ((c[1] as u32) << 8) | ((c[2] as u32) << 16)
    }

    fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
        [
            (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
            (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
            (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
        ]
    }

    pub fn windows_build_number() -> u32 {
        static BUILD: OnceLock<u32> = OnceLock::new();
        *BUILD.get_or_init(|| {
            let mut info = OsVersionInfoExW {
                dw_os_version_info_size: std::mem::size_of::<OsVersionInfoExW>() as u32,
                dw_major_version: 0,
                dw_minor_version: 0,
                dw_build_number: 0,
                dw_platform_id: 0,
                sz_csd_version: [0; 128],
                w_service_pack_major: 0,
                w_service_pack_minor: 0,
                w_suite_mask: 0,
                w_product_type: 0,
                w_reserved: 0,
            };
            let status = unsafe { RtlGetVersion(&mut info) };
            if status == 0 { info.dw_build_number } else { 0 }
        })
    }

    pub fn is_supported() -> bool {
        // WDA_EXCLUDEFROMCAPTURE (0x11) requires Windows 10 version 2004 (build 19041) or newer.
        windows_build_number() >= 19041
    }

    fn clamp_bar_pos(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        (mx, my, mw, mh): (i32, i32, i32, i32),
    ) -> (i32, i32) {
        let max_x = (mx + mw - w).max(mx);
        let max_y = (my + mh - h).max(my);
        (x.clamp(mx, max_x), y.clamp(my, max_y))
    }

    struct SharedState {
        desired: FloatingBarState,
    }

    struct WndState {
        shared: Arc<Mutex<SharedState>>,
        available: Arc<AtomicBool>,
        action_tx: Sender<FloatingBarAction>,
        on_action: Arc<dyn Fn() + Send + Sync>,
        current: FloatingBarState,
        items: Vec<BarItem>,
        width: i32,
        height: i32,
        visible: bool,
        user_pos: Option<(i32, i32)>,
        hovered: Option<usize>,
        pressed: Option<usize>,
        tracking_mouse: bool,
    }

    impl WndState {
        unsafe fn sync_from_shared(&mut self, hwnd: HWND) {
            let next = match self.shared.lock() {
                Ok(g) => g.desired.clone(),
                Err(_) => return,
            };
            self.current = next;
            if self.current.mode == FloatingBarMode::Hidden {
                self.items.clear();
                self.hovered = None;
                self.pressed = None;
                if self.visible {
                    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                    self.visible = false;
                }
                return;
            }

            let (w, h, items) = compute_floating_bar_layout(&self.current);
            let size_changed = w != self.width || h != self.height;
            self.width = w;
            self.height = h;
            self.items = items;

            if !self.visible {
                let (x, y) = if let Some((ux, uy)) = self.user_pos {
                    clamp_bar_pos(ux, uy, w, h, self.current.monitor_rect)
                } else {
                    let (mx, my, mw, _mh) = self.current.monitor_rect;
                    let cx = mx + ((mw - w) / 2).max(12);
                    let cy = my + scale_px(12.0, self.current.scale);
                    clamp_bar_pos(cx, cy, w, h, self.current.monitor_rect)
                };
                let _ = unsafe {
                    SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        x,
                        y,
                        w,
                        h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    )
                };
                let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                // Apply WDA_EXCLUDEFROMCAPTURE after ShowWindow so DWM + WGC exclude this GDI
                // window completely (100% invisible, never black). If unsupported/failed, hide
                // and notify the app so it can fall back to showing the main window.
                if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_err() {
                    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                    self.visible = false;
                    self.available.store(false, Ordering::Release);
                    let _ = self.action_tx.send(FloatingBarAction::Unavailable);
                    (self.on_action)();
                    return;
                }
                self.visible = true;
            } else if size_changed {
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr) }.is_ok() {
                    let (cx, cy) = clamp_bar_pos(wr.left, wr.top, w, h, self.current.monitor_rect);
                    if cx != wr.left || cy != wr.top {
                        if self.user_pos.is_some() {
                            self.user_pos = Some((cx, cy));
                        }
                        let _ = unsafe {
                            SetWindowPos(
                                hwnd,
                                Some(HWND_TOPMOST),
                                cx,
                                cy,
                                w,
                                h,
                                SWP_NOACTIVATE,
                            )
                        };
                    } else {
                        let _ = unsafe {
                            SetWindowPos(
                                hwnd,
                                Some(HWND_TOPMOST),
                                0,
                                0,
                                w,
                                h,
                                SWP_NOMOVE | SWP_NOACTIVATE,
                            )
                        };
                    }
                } else {
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            0,
                            0,
                            w,
                            h,
                            SWP_NOMOVE | SWP_NOACTIVATE,
                        )
                    };
                }
            }
            unsafe {
                InvalidateRect(hwnd.0, std::ptr::null(), 0);
            }
        }

        unsafe fn paint(&self, hwnd: HWND) {
            let mut ps = PaintStruct {
                hdc: std::ptr::null_mut(),
                f_erase: 0,
                rc_paint: RECT::default(),
                f_restore: 0,
                f_inc_update: 0,
                rgb_reserved: [0; 32],
            };
            let hdc = unsafe { BeginPaint(hwnd.0, &mut ps) };
            if hdc.is_null() {
                return;
            }
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            let cw = (rc.right - rc.left).max(1);
            let ch = (rc.bottom - rc.top).max(1);

            let mem_dc = unsafe { CreateCompatibleDC(hdc) };
            let mem_bmp = unsafe { CreateCompatibleBitmap(hdc, cw, ch) };
            let old_bmp = unsafe { SelectObject(mem_dc, mem_bmp) };

            let s = self.current.scale.clamp(0.75, 3.0);
            let is_recording = matches!(
                self.current.mode,
                FloatingBarMode::Recording { paused: false, .. }
            );
            let bg_col = if self.current.dark_mode {
                [24, 26, 32]
            } else {
                [252, 253, 255]
            };
            let border_col = if is_recording {
                if self.current.dark_mode {
                    [168, 52, 58]
                } else {
                    [235, 90, 95]
                }
            } else if self.current.dark_mode {
                [60, 68, 82]
            } else {
                [210, 216, 226]
            };

            let bg_brush = unsafe { CreateSolidBrush(colorref(bg_col)) };
            unsafe { FillRect(mem_dc, &rc, bg_brush) };

            // Outer border frame
            let border_pen = unsafe { CreatePen(PS_SOLID, 1, colorref(border_col)) };
            let old_pen = unsafe { SelectObject(mem_dc, border_pen) };
            let old_brush = unsafe { SelectObject(mem_dc, bg_brush) };
            let outer_r = scale_px(12.0, s);
            unsafe { RoundRect(mem_dc, 0, 0, cw, ch, outer_r, outer_r) };
            unsafe {
                SelectObject(mem_dc, old_pen);
                SelectObject(mem_dc, old_brush);
                DeleteObject(border_pen);
                DeleteObject(bg_brush);
            }

            // Drag grip dots on the left (2 columns x 3 rows)
            let grip_col = if self.current.dark_mode {
                [120, 128, 142]
            } else {
                [160, 168, 180]
            };
            let grip_brush = unsafe { CreateSolidBrush(colorref(grip_col)) };
            let grip_pen = unsafe { CreatePen(PS_SOLID, 1, colorref(grip_col)) };
            let old_p = unsafe { SelectObject(mem_dc, grip_pen) };
            let old_b = unsafe { SelectObject(mem_dc, grip_brush) };
            let dot_d = scale_px(3.0, s).max(2);
            let gx0 = scale_px(13.0, s);
            let gy0 = (ch - scale_px(14.0, s)) / 2;
            for col in 0..2 {
                for row in 0..3 {
                    let dx = gx0 + col * scale_px(6.0, s);
                    let dy = gy0 + row * scale_px(5.5, s);
                    unsafe { Ellipse(mem_dc, dx, dy, dx + dot_d, dy + dot_d) };
                }
            }
            unsafe {
                SelectObject(mem_dc, old_p);
                SelectObject(mem_dc, old_b);
                DeleteObject(grip_pen);
                DeleteObject(grip_brush);
            }

            // Fonts (Segoe UI regular & semibold)
            let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            let font_h = -scale_px(13.0, s);
            let font_reg = unsafe {
                CreateFontW(
                    font_h,
                    0,
                    0,
                    0,
                    500,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    0,
                    face.as_ptr(),
                )
            };
            let font_bold = unsafe {
                CreateFontW(
                    font_h,
                    0,
                    0,
                    0,
                    700,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    0,
                    face.as_ptr(),
                )
            };
            unsafe { SetBkMode(mem_dc, TRANSPARENT_BK) };
            let old_font = unsafe { SelectObject(mem_dc, font_reg) };

            let btn_r = scale_px(8.0, s);
            for (idx, item) in self.items.iter().enumerate() {
                let [l, t, r, b] = item.rect;
                match item.kind {
                    BarItemKind::Badge {
                        dot,
                        bg,
                        fg,
                        border,
                    } => {
                        let br = unsafe { CreateSolidBrush(colorref(bg)) };
                        let pn = unsafe { CreatePen(PS_SOLID, 1, colorref(border)) };
                        let op = unsafe { SelectObject(mem_dc, pn) };
                        let ob = unsafe { SelectObject(mem_dc, br) };
                        unsafe { RoundRect(mem_dc, l, t, r, b, btn_r, btn_r) };
                        unsafe {
                            SelectObject(mem_dc, op);
                            SelectObject(mem_dc, ob);
                            DeleteObject(pn);
                            DeleteObject(br);
                        }

                        let mut text_rc = RECT {
                            left: l,
                            top: t,
                            right: r,
                            bottom: b,
                        };
                        if let Some(dot_rgb) = dot {
                            let dd = scale_px(7.0, s).max(5);
                            let dl = l + scale_px(8.0, s);
                            let dt = t + ((b - t) - dd) / 2;
                            let dbr = unsafe { CreateSolidBrush(colorref(dot_rgb)) };
                            let dpn = unsafe { CreatePen(PS_SOLID, 1, colorref(dot_rgb)) };
                            let op2 = unsafe { SelectObject(mem_dc, dpn) };
                            let ob2 = unsafe { SelectObject(mem_dc, dbr) };
                            unsafe { Ellipse(mem_dc, dl, dt, dl + dd, dt + dd) };
                            unsafe {
                                SelectObject(mem_dc, op2);
                                SelectObject(mem_dc, ob2);
                                DeleteObject(dpn);
                                DeleteObject(dbr);
                            }
                            text_rc.left = dl + dd + scale_px(4.0, s);
                        }
                        unsafe {
                            SelectObject(mem_dc, font_bold);
                            SetTextColor(mem_dc, colorref(fg));
                        }
                        let wide: Vec<u16> = item.text.encode_utf16().collect();
                        unsafe {
                            DrawTextW(
                                mem_dc,
                                wide.as_ptr(),
                                wide.len() as i32,
                                &mut text_rc,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            );
                        }
                    }
                    BarItemKind::Label { fg } => {
                        let mut text_rc = RECT {
                            left: l,
                            top: t,
                            right: r,
                            bottom: b,
                        };
                        unsafe {
                            SelectObject(mem_dc, font_reg);
                            SetTextColor(mem_dc, colorref(fg));
                        }
                        let wide: Vec<u16> = item.text.encode_utf16().collect();
                        unsafe {
                            DrawTextW(
                                mem_dc,
                                wide.as_ptr(),
                                wide.len() as i32,
                                &mut text_rc,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            );
                        }
                    }
                    BarItemKind::Button { enabled, style, .. } => {
                        let hovered = enabled && self.hovered == Some(idx);
                        let pressed = enabled && self.pressed == Some(idx);
                        let (mut bg, mut fg, mut bd, bold) = match style {
                            BarButtonStyle::Neutral => {
                                if self.current.dark_mode {
                                    ([38, 42, 52], [236, 240, 248], [64, 70, 84], false)
                                } else {
                                    ([245, 247, 250], [38, 38, 38], [217, 217, 217], false)
                                }
                            }
                            BarButtonStyle::Active => {
                                (self.current.accent, [255, 255, 255], self.current.accent, true)
                            }
                            BarButtonStyle::Primary => {
                                (self.current.accent, [255, 255, 255], self.current.accent, true)
                            }
                            BarButtonStyle::Danger => {
                                ([220, 44, 52], [255, 255, 255], [220, 44, 52], true)
                            }
                            BarButtonStyle::Ghost => {
                                if self.current.dark_mode {
                                    (bg_col, [186, 194, 208], [52, 58, 70], false)
                                } else {
                                    (bg_col, [89, 89, 89], [220, 224, 232], false)
                                }
                            }
                        };
                        if !enabled {
                            bg = if self.current.dark_mode {
                                [32, 35, 42]
                            } else {
                                [242, 242, 242]
                            };
                            fg = if self.current.dark_mode {
                                [102, 108, 120]
                            } else {
                                [170, 170, 170]
                            };
                            bd = if self.current.dark_mode {
                                [48, 52, 62]
                            } else {
                                [224, 224, 224]
                            };
                        } else if pressed {
                            bg = mix(bg, [0, 0, 0], 0.18);
                        } else if hovered {
                            bg = if self.current.dark_mode {
                                mix(bg, [255, 255, 255], 0.14)
                            } else {
                                mix(bg, [0, 0, 0], 0.08)
                            };
                        }

                        let br = unsafe { CreateSolidBrush(colorref(bg)) };
                        let pn = unsafe { CreatePen(PS_SOLID, 1, colorref(bd)) };
                        let op = unsafe { SelectObject(mem_dc, pn) };
                        let ob = unsafe { SelectObject(mem_dc, br) };
                        unsafe { RoundRect(mem_dc, l, t, r, b, btn_r, btn_r) };
                        unsafe {
                            SelectObject(mem_dc, op);
                            SelectObject(mem_dc, ob);
                            DeleteObject(pn);
                            DeleteObject(br);
                        }

                        let mut text_rc = RECT {
                            left: l,
                            top: t,
                            right: r,
                            bottom: b,
                        };
                        unsafe {
                            SelectObject(mem_dc, if bold { font_bold } else { font_reg });
                            SetTextColor(mem_dc, colorref(fg));
                        }
                        let wide: Vec<u16> = item.text.encode_utf16().collect();
                        unsafe {
                            DrawTextW(
                                mem_dc,
                                wide.as_ptr(),
                                wide.len() as i32,
                                &mut text_rc,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            );
                        }
                    }
                }
            }

            unsafe {
                SelectObject(mem_dc, old_font);
                DeleteObject(font_reg);
                DeleteObject(font_bold);
                BitBlt(hdc, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bmp);
                DeleteObject(mem_bmp);
                DeleteDC(mem_dc);
                EndPaint(hwnd.0, &ps);
            }
        }
    }

    unsafe fn state_ptr(hwnd: HWND) -> *mut WndState {
        unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WndState }
    }

    unsafe extern "system" fn floating_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = unsafe { state_ptr(hwnd) };
        if ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let state = unsafe { &mut *ptr };

        match msg {
            WM_APP_SYNC => {
                unsafe { state.sync_from_shared(hwnd) };
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                unsafe { state.paint(hwnd) };
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr) }.is_ok() {
                    let cx = sx - wr.left;
                    let cy = sy - wr.top;
                    if hit_test_button(&state.items, cx, cy).is_some() {
                        return LRESULT(HTCLIENT as isize);
                    }
                }
                return LRESULT(HTCAPTION as isize);
            }
            WM_SETCURSOR => {
                let hit = (lparam.0 & 0xFFFF) as u32;
                let cursor_id = if hit == HTCLIENT {
                    IDC_HAND
                } else {
                    IDC_SIZEALL
                };
                if let Ok(cur) = unsafe { LoadCursorW(None, cursor_id) } {
                    unsafe { SetCursor(Some(cur)) };
                    return LRESULT(1);
                }
            }
            WM_MOUSEMOVE => {
                let cx = (lparam.0 & 0xFFFF) as i16 as i32;
                let cy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let next_hover = hit_test_button(&state.items, cx, cy)
                    .and_then(|(idx, _, en)| en.then_some(idx));
                if next_hover != state.hovered {
                    state.hovered = next_hover;
                    unsafe { InvalidateRect(hwnd.0, std::ptr::null(), 0) };
                }
                if !state.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                        state.tracking_mouse = true;
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                state.tracking_mouse = false;
                if state.hovered.is_some() || state.pressed.is_some() {
                    state.hovered = None;
                    state.pressed = None;
                    unsafe { InvalidateRect(hwnd.0, std::ptr::null(), 0) };
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let cx = (lparam.0 & 0xFFFF) as i16 as i32;
                let cy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                state.pressed = hit_test_button(&state.items, cx, cy)
                    .and_then(|(idx, _, en)| en.then_some(idx));
                unsafe { InvalidateRect(hwnd.0, std::ptr::null(), 0) };
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let cx = (lparam.0 & 0xFFFF) as i16 as i32;
                let cy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let was_pressed = state.pressed.take();
                unsafe { InvalidateRect(hwnd.0, std::ptr::null(), 0) };
                if let Some((idx, action, true)) = hit_test_button(&state.items, cx, cy)
                    && was_pressed == Some(idx)
                {
                    let _ = state.action_tx.send(action);
                    (state.on_action)();
                }
                return LRESULT(0);
            }
            WM_EXITSIZEMOVE => {
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr) }.is_ok() {
                    state.user_pos = Some((wr.left, wr.top));
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            }
            WM_DESTROY => {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                    PostQuitMessage(0);
                }
                return LRESULT(0);
            }
            _ => {}
        }

        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub struct FloatingRecordBar {
        shared: Arc<Mutex<SharedState>>,
        hwnd_raw: Arc<AtomicIsize>,
        available: Arc<AtomicBool>,
        action_rx: Receiver<FloatingBarAction>,
        last_sent: Option<FloatingBarState>,
    }

    impl FloatingRecordBar {
        pub fn is_supported() -> bool {
            is_supported()
        }

        pub fn is_available(&self) -> bool {
            self.available.load(Ordering::Acquire)
        }

        pub fn new(on_action: impl Fn() + Send + Sync + 'static) -> Self {
            let shared = Arc::new(Mutex::new(SharedState {
                desired: FloatingBarState::default(),
            }));
            let hwnd_raw = Arc::new(AtomicIsize::new(0));
            let available = Arc::new(AtomicBool::new(is_supported()));
            let (action_tx, action_rx) = channel();

            if is_supported() {
                let shared2 = shared.clone();
                let hwnd_raw2 = hwnd_raw.clone();
                let available2 = available.clone();
                let on_action: Arc<dyn Fn() + Send + Sync> = Arc::new(on_action);
                let action_tx_fail = action_tx.clone();
                let on_action_fail = on_action.clone();
                let spawn_res = std::thread::Builder::new()
                    .name("phudong-floating-bar".into())
                    .spawn(move || unsafe {
                        let class_name = w!("PhuDongFloatingRecordBar");
                        let wc = WNDCLASSEXW {
                            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                            style: CS_HREDRAW | CS_VREDRAW,
                            lpfnWndProc: Some(floating_wndproc),
                            hInstance: HINSTANCE::default(),
                            lpszClassName: class_name,
                            ..Default::default()
                        };
                        let _ = RegisterClassExW(&wc);

                        let Ok(hwnd) = CreateWindowExW(
                            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                            class_name,
                            w!("PhuDong Recording Bar"),
                            WS_POPUP,
                            0,
                            0,
                            360,
                            48,
                            None,
                            None,
                            Some(HINSTANCE::default()),
                            None,
                        ) else {
                            available2.store(false, Ordering::Release);
                            let _ = action_tx.send(FloatingBarAction::Unavailable);
                            (on_action)();
                            return;
                        };

                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 248, LWA_ALPHA);
                        let corner = DWMWCP_ROUND;
                        let _ = DwmSetWindowAttribute(
                            hwnd,
                            DWMWA_WINDOW_CORNER_PREFERENCE,
                            &corner as *const _ as *const _,
                            std::mem::size_of_val(&corner) as u32,
                        );

                        let boxed = Box::new(WndState {
                            shared: shared2,
                            available: available2,
                            action_tx,
                            on_action,
                            current: FloatingBarState::default(),
                            items: Vec::new(),
                            width: 360,
                            height: 48,
                            visible: false,
                            user_pos: None,
                            hovered: None,
                            pressed: None,
                            tracking_mouse: false,
                        });
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(boxed) as isize);
                        hwnd_raw2.store(hwnd.0 as isize, Ordering::Release);

                        // Sync immediately in case an update arrived before window creation finished.
                        let _ = PostMessageW(Some(hwnd), WM_APP_SYNC, WPARAM(0), LPARAM(0));

                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        hwnd_raw2.store(0, Ordering::Release);
                    });
                if spawn_res.is_err() {
                    available.store(false, Ordering::Release);
                    let _ = action_tx_fail.send(FloatingBarAction::Unavailable);
                    (on_action_fail)();
                }
            }

            Self {
                shared,
                hwnd_raw,
                available,
                action_rx,
                last_sent: None,
            }
        }

        pub fn update(&mut self, state: FloatingBarState) {
            if self.last_sent.as_ref() == Some(&state) {
                return;
            }
            self.last_sent = Some(state.clone());
            if let Ok(mut guard) = self.shared.lock() {
                guard.desired = state;
            }
            let raw = self.hwnd_raw.load(Ordering::Acquire);
            if raw != 0 {
                let hwnd = HWND(raw as *mut c_void);
                let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_SYNC, WPARAM(0), LPARAM(0)) };
            }
        }

        pub fn hide(&mut self) {
            let mut next = self.last_sent.clone().unwrap_or_default();
            next.mode = FloatingBarMode::Hidden;
            self.update(next);
        }

        pub fn poll_actions(&self) -> Vec<FloatingBarAction> {
            let mut out = Vec::new();
            while let Ok(act) = self.action_rx.try_recv() {
                out.push(act);
            }
            out
        }
    }

    impl Drop for FloatingRecordBar {
        fn drop(&mut self) {
            let raw = self.hwnd_raw.load(Ordering::Acquire);
            if raw != 0 {
                let hwnd = HWND(raw as *mut c_void);
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod floating_bar_win {
    use super::{FloatingBarAction, FloatingBarState};

    pub struct FloatingRecordBar;

    impl FloatingRecordBar {
        pub fn is_supported() -> bool {
            false
        }
        pub fn is_available(&self) -> bool {
            false
        }
        pub fn new(_on_action: impl Fn() + Send + Sync + 'static) -> Self {
            Self
        }
        pub fn update(&mut self, _state: FloatingBarState) {}
        pub fn hide(&mut self) {}
        pub fn poll_actions(&self) -> Vec<FloatingBarAction> {
            Vec::new()
        }
    }
}

pub use floating_bar_win::FloatingRecordBar;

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

    #[test]
    fn floating_bar_layout_and_hit_testing() {
        let state = super::FloatingBarState {
            mode: super::FloatingBarMode::Recording {
                elapsed_secs: 65,
                paused: false,
                can_pause: true,
                laser_on: true,
                has_webcam: true,
                webcam_float: false,
            },
            dark_mode: true,
            accent: [22, 119, 255],
            scale: 1.0,
            monitor_rect: (0, 0, 1920, 1080),
        };
        let (w, h, items) = super::compute_floating_bar_layout(&state);
        assert!(w > 400 && h == 48);
        // Drag grip area on the far left must NOT hit a button (so WM_NCHITTEST returns HTCAPTION)
        assert_eq!(super::hit_test_button(&items, 12, 24), None);

        // Stop button must exist and be hit-testable at its center
        let stop_item = items
            .iter()
            .find(|it| {
                matches!(
                    it.kind,
                    super::BarItemKind::Button {
                        action: super::FloatingBarAction::Stop,
                        ..
                    }
                )
            })
            .expect("Stop button present");
        let [l, t, r, b] = stop_item.rect;
        let hit = super::hit_test_button(&items, (l + r) / 2, (t + b) / 2);
        assert_eq!(
            hit.map(|(_, a, en)| (a, en)),
            Some((super::FloatingBarAction::Stop, true))
        );

        // Saved mode must expose OpenVideo, OpenFolder, ExpandStudio, Dismiss
        let saved_state = super::FloatingBarState {
            mode: super::FloatingBarMode::Saved {
                file_name: "recording_2026_12_15_very_long_name.mp4".into(),
            },
            ..state
        };
        let (_, _, saved_items) = super::compute_floating_bar_layout(&saved_state);
        let actions: Vec<_> = saved_items
            .iter()
            .filter_map(|it| match it.kind {
                super::BarItemKind::Button { action, .. } => Some(action),
                _ => None,
            })
            .collect();
        assert_eq!(
            actions,
            vec![
                super::FloatingBarAction::OpenVideo,
                super::FloatingBarAction::OpenFolder,
                super::FloatingBarAction::ExpandStudio,
                super::FloatingBarAction::Dismiss,
            ]
        );
    }
}
