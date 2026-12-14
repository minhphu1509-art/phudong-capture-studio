#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    Region,
    FullScreen,
    Window,
    Scroll,
    RecordFull,
    RecordRegion,
    RecordToggle,
    CompactBar,
    Show,
    Quit,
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
mod inner {
    use super::AppCommand;
    use global_hotkey::{
        GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
        hotkey::{Code, HotKey, Modifiers},
    };
    use tray_icon::{
        TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    pub struct Platform {
        _hotkeys: Option<GlobalHotKeyManager>,
        _tray: Option<TrayIcon>,
        hotkey_ids: Vec<(u32, AppCommand)>,
        pub status: String,
    }

    impl Platform {
        pub fn new() -> Self {
            let mut status = Vec::new();
            let mut hotkey_ids = Vec::new();
            let manager = match GlobalHotKeyManager::new() {
                Ok(manager) => {
                    let bindings = [
                        (
                            HotKey::new(None, Code::PrintScreen),
                            AppCommand::Region,
                            "PrintScreen",
                        ),
                        (
                            HotKey::new(Some(Modifiers::CONTROL), Code::PrintScreen),
                            AppCommand::FullScreen,
                            "Ctrl+PrintScreen",
                        ),
                        (
                            HotKey::new(Some(Modifiers::ALT), Code::PrintScreen),
                            AppCommand::Window,
                            "Alt+PrintScreen",
                        ),
                        (
                            HotKey::new(Some(Modifiers::SHIFT), Code::PrintScreen),
                            AppCommand::RecordToggle,
                            "Shift+PrintScreen",
                        ),
                    ];
                    for (hotkey, command, label) in bindings {
                        match manager.register(hotkey) {
                            Ok(()) => hotkey_ids.push((hotkey.id(), command)),
                            Err(e) => status
                                .push(format!("Phím tắt {label} đang bị ứng dụng khác dùng ({e})")),
                        }
                    }
                    Some(manager)
                }
                Err(e) => {
                    status.push(format!("Không đăng ký được phím tắt toàn cục: {e}"));
                    None
                }
            };
            let tray = build_tray().map_err(|e| status.push(e)).ok();
            Self {
                _hotkeys: manager,
                _tray: tray,
                hotkey_ids,
                status: status.join(" · "),
            }
        }

        pub fn poll(&self) -> Vec<AppCommand> {
            let mut out = Vec::new();
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.state == HotKeyState::Pressed
                    && let Some((_, cmd)) = self.hotkey_ids.iter().find(|(id, _)| *id == event.id)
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
    use super::AppCommand;
    pub struct Platform {
        pub status: String,
    }
    impl Platform {
        pub fn new() -> Self {
            Self {
                status: "Phím tắt toàn cục và khay hệ thống được bật trên Windows.".into(),
            }
        }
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
