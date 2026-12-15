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

#[cfg(target_os = "windows")]
pub fn exclude_window_from_capture(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    unsafe {
        let _ = SetWindowDisplayAffinity(HWND(hwnd as *mut _), WDA_EXCLUDEFROMCAPTURE);
    }
}
#[cfg(not(target_os = "windows"))]
pub fn exclude_window_from_capture(_hwnd: isize) {}

#[cfg(target_os = "windows")]
pub fn exclude_window_by_title(title: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    use windows::core::PCWSTR;
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, PCWSTR(wide.as_ptr()))
            && !hwnd.0.is_null()
        {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn exclude_window_by_title(_title: &str) -> bool {
    true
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
}
