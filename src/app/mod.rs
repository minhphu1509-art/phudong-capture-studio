mod theme;

use crate::annotation::{Annotation, ResizeCorner, Tool, render_annotations};
use crate::capture::{self, MonitorInfo, WindowInfo};
use crate::effects::{self, Adjustments};
use crate::geometry::Rect as CaptureRect;
use crate::platform::{
    AppCommand, FloatingBarAction, FloatingBarMode, FloatingBarState, FloatingRecordBar,
    HotkeyBindings, Platform,
};
use crate::recorder::{self, RecordConfig, RecorderHandle, WebcamPreviewHandle};
use crate::settings::{
    FrameStyle, ImageFormat, Settings, VideoFormat, VideoQuality, WebcamPosition,
};
use crate::tools;
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, Key, Margin,
    Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureFilter, TextureHandle, TextureOptions,
    Vec2, ViewportCommand,
};
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::{
    AntTokens, ant_alert, ant_card, ant_danger_button, ant_primary_button, ant_segmented_tab,
    ant_tag, apply_ant_theme, draw_checkerboard,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Capture,
    Editor,
    Record,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    Annotate,
    Frame,
    Adjust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryFilter {
    All,
    Images,
    Videos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayPurpose {
    Screenshot,
    Window,
    Record,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordSource {
    FullScreen,
    Region,
    Window,
    WebcamOnly,
}

enum AppEvent {
    Captured(RgbaImage, String),
    OverlayReady {
        image: RgbaImage,
        monitor_index: usize,
        purpose: OverlayPurpose,
    },
    Error(String),
    Status(String),
    Devices(Vec<String>, Vec<String>),
    OcrDone(Result<String, String>),
    RecordStarted(Result<RecorderHandle, String>),
    RecordStopped(Result<PathBuf, String>),
    ThumbnailReady(PathBuf, RgbaImage),
    VideoToolDone(Result<PathBuf, String>),
    FfmpegDownloaded(Result<PathBuf, String>),
    FfmpegVersion(String, Option<String>),
}

struct OverlayState {
    image: RgbaImage,
    texture: TextureHandle,
    monitor_index: usize,
    purpose: OverlayPurpose,
    windows: Vec<(CaptureRect, String)>,
    drag_start: Option<Pos2>,
    drag_current: Option<Pos2>,
    settle_frames: u8,
    selected_window_label: Option<String>,
}

struct PinnedImage {
    id: u64,
    img: RgbaImage,
    texture: TextureHandle,
    scale: f32,
    opacity: f32,
}

pub struct CaptureApp {
    settings: Settings,
    platform: Platform,
    page: Page,
    applied_theme: Option<(bool, [u8; 3])>,
    monitors: Vec<MonitorInfo>,
    windows: Vec<WindowInfo>,
    selected_monitor: usize,
    selected_window: Option<usize>,
    browser_only: bool,
    window_search: String,
    status: String,
    status_is_error: bool,
    tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
    overlay: Option<OverlayState>,
    pending_record: Option<(Instant, RecordConfig)>,
    recorder: Option<RecorderHandle>,
    starting_record: bool,
    stopping_record: bool,
    last_record_stats: recorder::RecordStats,
    record_source: RecordSource,
    audio_devices: Vec<String>,
    video_devices: Vec<String>,
    webcam_preview: Option<WebcamPreviewHandle>,
    webcam_preview_tex: Option<TextureHandle>,
    webcam_bubble_float: bool,
    ffmpeg_downloading: bool,
    cached_ffmpeg_version: Option<String>,
    ffmpeg_checked_path: String,
    ffmpeg_checking: bool,
    // Editor
    editor_tab: EditorTab,
    current_image: Option<RgbaImage>,
    current_source: String,
    preview_texture: Option<TextureHandle>,
    preview_dirty: bool,
    annotations_dirty: bool,
    adjustments_dirty: bool,
    cached_annotated: Option<RgbaImage>,
    cached_adjusted: Option<RgbaImage>,
    preview_zoom: Option<f32>,
    last_fit_scale: f32,
    annotations: Vec<Annotation>,
    redo_annotations: Vec<Annotation>,
    image_undo: Vec<(RgbaImage, Vec<Annotation>)>,
    tool: Tool,
    ann_color: [u8; 3],
    ann_width: f32,
    ann_text: String,
    step_counter: u32,
    drawing: Option<Annotation>,
    selected_ann: Option<usize>,
    drag_ann_last: Option<(f32, f32)>,
    resize_ann_corner: Option<ResizeCorner>,
    adjustments: Adjustments,
    frame_on_export: bool,
    watermark_on: bool,
    tool_result: String,
    ocr_busy: bool,
    pins: Vec<PinnedImage>,
    next_pin_id: u64,
    // History & Video tools
    history: Vec<tools::HistoryItem>,
    history_textures: HashMap<PathBuf, TextureHandle>,
    thumbnail_loading: HashSet<PathBuf>,
    history_loaded: bool,
    history_filter: HistoryFilter,
    history_search: String,
    trim_target: Option<PathBuf>,
    trim_start: f32,
    trim_end: f32,
    trim_gif_fps: u32,
    video_tool_busy: bool,
    compact_bar: bool,
    compact_bar_settle: u8,
    compact_bar_user_pos: Option<Pos2>,
    auto_collapse_on_record: bool,
    hidden_for_record: bool,
    floating_bar: FloatingRecordBar,
    floating_bar_active: bool,
    last_webcam_frame_sig: Option<(usize, u32, u32, u64)>,
    last_recorded_video: Option<PathBuf>,
    app_icon: Option<TextureHandle>,
    donate_qr_tex: Option<TextureHandle>,
    show_donate_modal: bool,
    scroll_cancel: Option<Arc<AtomicBool>>,
    quitting: bool,
    unicode_hook_installed: bool,
    main_hwnd: isize,
    capturing_screen: bool,
    overlay_pending_restore_normal: bool,
    snapshot_was_visible: bool,
    pending_webcam_stop: Option<WebcamPreviewHandle>,
}

impl CaptureApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let settings = Settings::load();
        let frame_on_export = settings.frame_style != FrameStyle::None;
        let app_icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))
            .ok()
            .map(|img| load_texture(&cc.egui_ctx, "app-icon-thumb", &img.to_rgba8()));
        let donate_qr_tex = image::load_from_memory(include_bytes!("../../assets/donate-qr.png"))
            .ok()
            .map(|img| load_texture(&cc.egui_ctx, "donate-qr", &img.to_rgba8()));
        let (tx, rx) = channel();
        let platform = Platform::new_with_hotkeys(&hotkey_bindings_from_settings(&settings));
        let bar_repaint_ctx = cc.egui_ctx.clone();
        let floating_bar = FloatingRecordBar::new(move || {
            bar_repaint_ctx.request_repaint();
        });
        let mut app = Self {
            platform,
            page: Page::Capture,
            applied_theme: None,
            monitors: capture::monitors().unwrap_or_default(),
            windows: capture::windows().unwrap_or_default(),
            selected_monitor: capture::primary_monitor_index(),
            selected_window: None,
            browser_only: false,
            window_search: String::new(),
            status: "Sẵn sàng".into(),
            status_is_error: false,
            tx,
            rx,
            overlay: None,
            pending_record: None,
            recorder: None,
            starting_record: false,
            stopping_record: false,
            last_record_stats: recorder::RecordStats::default(),
            record_source: RecordSource::FullScreen,
            audio_devices: Vec::new(),
            video_devices: Vec::new(),
            webcam_preview: None,
            webcam_preview_tex: None,
            webcam_bubble_float: false,
            ffmpeg_downloading: false,
            cached_ffmpeg_version: None,
            ffmpeg_checked_path: String::new(),
            ffmpeg_checking: false,
            editor_tab: EditorTab::Annotate,
            current_image: None,
            current_source: String::new(),
            preview_texture: None,
            preview_dirty: true,
            annotations_dirty: true,
            adjustments_dirty: true,
            cached_annotated: None,
            cached_adjusted: None,
            preview_zoom: None,
            last_fit_scale: 1.0,
            annotations: Vec::new(),
            redo_annotations: Vec::new(),
            image_undo: Vec::new(),
            tool: Tool::Rectangle,
            ann_color: [22, 119, 255],
            ann_width: 4.0,
            ann_text: "Chú thích".into(),
            step_counter: 1,
            drawing: None,
            selected_ann: None,
            drag_ann_last: None,
            resize_ann_corner: None,
            adjustments: Adjustments::default(),
            frame_on_export,
            watermark_on: false,
            tool_result: String::new(),
            ocr_busy: false,
            pins: Vec::new(),
            next_pin_id: 0,
            history: Vec::new(),
            history_textures: HashMap::new(),
            thumbnail_loading: HashSet::new(),
            history_loaded: false,
            history_filter: HistoryFilter::All,
            history_search: String::new(),
            trim_target: None,
            trim_start: 0.0,
            trim_end: 10.0,
            trim_gif_fps: 12,
            video_tool_busy: false,
            compact_bar: false,
            compact_bar_settle: 0,
            compact_bar_user_pos: None,
            auto_collapse_on_record: true,
            hidden_for_record: false,
            floating_bar,
            floating_bar_active: false,
            last_webcam_frame_sig: None,
            last_recorded_video: None,
            app_icon,
            donate_qr_tex,
            show_donate_modal: false,
            scroll_cancel: None,
            quitting: false,
            unicode_hook_installed: false,
            main_hwnd: 0,
            capturing_screen: false,
            overlay_pending_restore_normal: false,
            snapshot_was_visible: false,
            pending_webcam_stop: None,
            settings,
        };
        if !app.platform.status.is_empty() {
            app.status = app.platform.status.clone();
        }
        app.select_first_browser();
        app.refresh_ffmpeg_version(&cc.egui_ctx);
        app.refresh_dshow_devices(&cc.egui_ctx);
        app
    }

    fn refresh_dshow_devices(&self, ctx: &egui::Context) {
        let tx = self.tx.clone();
        let path = self.settings.ffmpeg_path.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            if let Ok((v, a)) = recorder::list_dshow_devices(&path) {
                let _ = tx.send(AppEvent::Devices(v, a));
                ctx2.request_repaint();
            }
        });
    }

    fn refresh_ffmpeg_version(&mut self, ctx: &egui::Context) {
        let path = self.settings.ffmpeg_path.clone();
        self.ffmpeg_checked_path = path.clone();
        self.ffmpeg_checking = true;
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let ver = recorder::ffmpeg_version(&path);
            let _ = tx.send(AppEvent::FfmpegVersion(path, ver));
            ctx2.request_repaint();
        });
    }

    fn tokens(&self) -> AntTokens {
        AntTokens::from_settings(self.settings.dark_mode, self.settings.accent)
    }

    fn select_first_browser(&mut self) {
        self.selected_window = self
            .windows
            .iter()
            .position(|w| w.is_browser && !w.minimized)
            .or_else(|| self.windows.iter().position(|w| !w.minimized));
    }

    fn refresh_sources(&mut self) {
        self.monitors = capture::monitors().unwrap_or_default();
        self.windows = capture::windows().unwrap_or_default();
        if self.selected_monitor >= self.monitors.len() {
            self.selected_monitor = capture::primary_monitor_index();
        }
        self.select_first_browser();
        self.set_status(format!(
            "Đã làm mới: {} màn hình, {} cửa sổ",
            self.monitors.len(),
            self.windows.len()
        ));
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_is_error = false;
    }

    fn set_error(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_is_error = true;
    }

    // ---------- capture actions ----------
    fn hide_for_capture(&mut self, ctx: &egui::Context) {
        self.capturing_screen = true;
        self.compact_bar_settle = 0;
        for pin in &self.pins {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of(("phudong-pin", pin.id)),
                ViewportCommand::Visible(false),
            );
        }
        if self.webcam_bubble_float {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of("phudong-webcam-bubble"),
                ViewportCommand::Visible(false),
            );
        }
        crate::platform::hide_window_for_capture(self.main_hwnd);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn restore_after_capture(&mut self, ctx: &egui::Context, focus: bool) {
        self.capturing_screen = false;
        let restore_overlay_chrome = std::mem::take(&mut self.overlay_pending_restore_normal);
        for pin in &self.pins {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of(("phudong-pin", pin.id)),
                ViewportCommand::Visible(true),
            );
        }
        if self.webcam_bubble_float {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of("phudong-webcam-bubble"),
                ViewportCommand::Visible(true),
            );
        }
        if self.compact_bar {
            crate::platform::show_window_after_capture(self.main_hwnd, focus);
            self.enter_compact_bar(ctx);
        } else {
            if restore_overlay_chrome {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(980.0, 640.0)));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1320.0, 860.0)));
            }
            crate::platform::show_window_after_capture(self.main_hwnd, focus);
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            if focus {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
        }
    }

    fn restore_from_hidden_for_record(&mut self, ctx: &egui::Context) {
        self.hidden_for_record = false;
        if self.compact_bar {
            crate::platform::show_window_after_capture(self.main_hwnd, true);
            self.enter_compact_bar(ctx);
        } else {
            crate::platform::show_window_after_capture(self.main_hwnd, true);
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    fn spawn_capture<F>(&mut self, ctx: &egui::Context, delay: u32, label: &str, f: F)
    where
        F: FnOnce() -> anyhow::Result<RgbaImage> + Send + 'static,
    {
        if self.settings.hide_app_before_capture {
            self.hide_for_capture(ctx);
        }
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150 + delay as u64 * 1000));
            crate::platform::dwm_flush();
            match f() {
                Ok(img) => {
                    let _ = tx.send(AppEvent::Captured(img, label));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Error(format!("{e:#}")));
                }
            }
            ctx2.request_repaint();
        });
    }

    fn start_region(&mut self, ctx: &egui::Context, purpose: OverlayPurpose) {
        self.monitors = capture::monitors().unwrap_or_else(|_| self.monitors.clone());
        if self.selected_monitor >= self.monitors.len() {
            self.selected_monitor = capture::primary_monitor_index();
        }
        let monitor_index = self.selected_monitor;
        // Always hide the app window synchronously before freezing the monitor so DWM
        // finishes composing a clean frame without the app UI.
        self.hide_for_capture(ctx);
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let delay = self.settings.delay_seconds;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150 + delay as u64 * 1000));
            crate::platform::dwm_flush();
            match capture::capture_monitor(monitor_index) {
                Ok(image) => {
                    let _ = tx.send(AppEvent::OverlayReady {
                        image,
                        monitor_index,
                        purpose,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Error(format!("{e:#}")));
                }
            }
            ctx2.request_repaint();
        });
        self.set_status(match purpose {
            OverlayPurpose::Window => "Di chuột lên cửa sổ cần chụp rồi click, nhấn Esc để hủy",
            _ => "Kéo chuột để chọn vùng, nhấn Esc để hủy",
        });
    }

    fn capture_full(&mut self, ctx: &egui::Context, all: bool) {
        let idx = self.selected_monitor;
        let delay = self.settings.delay_seconds;
        if all {
            self.spawn_capture(
                ctx,
                delay,
                "Toàn bộ màn hình",
                capture::capture_all_monitors,
            );
        } else {
            self.spawn_capture(ctx, delay, "Toàn màn hình", move || {
                capture::capture_monitor(idx)
            });
        }
    }

    fn capture_selected_window(&mut self, ctx: &egui::Context) {
        let Some(pos) = self.selected_window else {
            self.set_error("Chưa chọn cửa sổ. Hãy làm mới danh sách rồi chọn một cửa sổ.");
            return;
        };
        let Some(info) = self.windows.get(pos).cloned() else {
            return;
        };
        let delay = self.settings.delay_seconds;
        let label = format!("Cửa sổ: {}", info.title);
        self.spawn_capture(ctx, delay, &label, move || {
            capture::capture_window_by_id(info.id)
        });
    }

    fn capture_last_region(&mut self, ctx: &egui::Context) {
        let Some([x, y, w, h]) = self.settings.last_region else {
            self.set_error("Chưa có vùng chụp gần nhất");
            return;
        };
        let idx = self.selected_monitor;
        let delay = self.settings.delay_seconds;
        self.spawn_capture(ctx, delay, "Vùng gần nhất", move || {
            capture::capture_region(
                idx,
                CaptureRect {
                    x,
                    y,
                    width: w,
                    height: h,
                },
            )
        });
    }

    fn render_thumbnail_popup(&mut self, ui: &mut egui::Ui, size: f32) -> egui::Response {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();
        let resp = if let Some(tex) = self.app_icon.clone() {
            ui.add(
                egui::Image::new((tex.id(), Vec2::splat(size)))
                    .corner_radius(CornerRadius::same(6))
                    .sense(Sense::click_and_drag()),
            )
        } else {
            ui.add(
                egui::Button::new(RichText::new("PD").strong().color(tokens.text_on_primary))
                    .fill(tokens.primary)
                    .min_size(Vec2::splat(size)),
            )
        }
        .on_hover_text("Chuột phải: chọn nhanh chế độ chụp màn hình & quay video");

        resp.context_menu(|ui| {
            ui.set_min_width(215.0);
            ui.label(
                RichText::new("CHỤP MÀN HÌNH")
                    .size(11.0)
                    .strong()
                    .color(tokens.text_tertiary),
            );
            if ui.button("Chụp vùng tùy chọn  (PrtSc)").clicked() {
                self.start_region(&ctx, OverlayPurpose::Screenshot);
                ui.close();
            }
            if ui.button("Chụp toàn màn hình  (Ctrl+PrtSc)").clicked() {
                self.capture_full(&ctx, false);
                ui.close();
            }
            if ui.button("Chụp tất cả màn hình").clicked() {
                self.capture_full(&ctx, true);
                ui.close();
            }
            if ui.button("Chụp cửa sổ / trình duyệt").clicked() {
                self.start_region(&ctx, OverlayPurpose::Window);
                ui.close();
            }
            if ui.button("Chụp cuộn trang (Beta)").clicked() {
                self.start_region(&ctx, OverlayPurpose::Scroll);
                ui.close();
            }

            ui.separator();
            ui.label(
                RichText::new("QUAY VIDEO")
                    .size(11.0)
                    .strong()
                    .color(tokens.text_tertiary),
            );
            if self.recorder.is_some() {
                if ui.button("Dừng & Lưu video đang quay").clicked() {
                    self.stop_recording(&ctx);
                    ui.close();
                }
            } else {
                if ui.button("Quay toàn màn hình").clicked() {
                    self.record_source = RecordSource::FullScreen;
                    self.start_record_source(&ctx);
                    ui.close();
                }
                if ui.button("Quay vùng chọn").clicked() {
                    self.record_source = RecordSource::Region;
                    self.start_record_source(&ctx);
                    ui.close();
                }
                if ui.button("Quay cửa sổ đã chọn").clicked() {
                    self.record_source = RecordSource::Window;
                    self.start_record_source(&ctx);
                    ui.close();
                }
            }

            ui.separator();
            if self.compact_bar {
                if ui.button("Mở rộng cửa sổ đầy đủ").clicked() {
                    self.exit_compact_bar(&ctx);
                    ui.close();
                }
            } else if ui.button("Thu gọn thành thanh nổi phía trên").clicked() {
                self.enter_compact_bar(&ctx);
                ui.close();
            }
        });
        resp
    }

    fn compact_bar_geometry(&self, ctx: &egui::Context) -> (Vec2, Pos2) {
        let ctx_scale = ctx.pixels_per_point().max(1.0);
        let bar_h = 54.0f32;
        if let Some(m) = self.monitors.get(self.selected_monitor) {
            let mon_scale = if m.scale.is_finite() && m.scale > 0.5 {
                m.scale
            } else {
                ctx_scale
            };
            let mon_logical_w = if m.width > 0 {
                (m.width as f32 / mon_scale).max(624.0)
            } else {
                960.0
            };
            let bar_w = 920.0f32.min((mon_logical_w - 24.0).max(600.0));
            let default_pos = {
                let mon_x = m.x as f32 / ctx_scale;
                let mon_y = m.y as f32 / ctx_scale;
                let cx = mon_x + (mon_logical_w - bar_w) * 0.5;
                Pos2::new(cx.max(mon_x + 12.0), mon_y + 8.0)
            };
            (Vec2::new(bar_w, bar_h), self.compact_bar_user_pos.unwrap_or(default_pos))
        } else {
            (
                Vec2::new(920.0, bar_h),
                self.compact_bar_user_pos.unwrap_or(Pos2::new(240.0, 8.0)),
            )
        }
    }

    fn apply_compact_bar_viewport(&self, ctx: &egui::Context, size: Vec2, pos: Pos2) {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(560.0, 44.0)));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(
            egui::WindowLevel::AlwaysOnTop,
        ));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    }

    fn enter_compact_bar(&mut self, ctx: &egui::Context) {
        self.compact_bar = true;
        let is_max_or_fs = ctx.input(|i| {
            let vp = i.viewport();
            vp.maximized.unwrap_or(false) || vp.fullscreen.unwrap_or(false)
        });
        if is_max_or_fs {
            // Un-fullscreen & unmaximize FIRST so Win32 SW_RESTORE completes cleanly
            // before stripping decorations and resizing; App::ui finishes settling
            // over the next few frames.
            self.compact_bar_settle = 8;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(560.0, 44.0)));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        } else {
            self.compact_bar_settle = 6;
            let (size, pos) = self.compact_bar_geometry(ctx);
            self.apply_compact_bar_viewport(ctx, size, pos);
        }
        ctx.request_repaint();
        self.set_status("Đã thu gọn thành thanh công cụ nổi phía trên");
    }

    fn exit_compact_bar(&mut self, ctx: &egui::Context) {
        if !self.compact_bar {
            return;
        }
        self.compact_bar = false;
        self.compact_bar_settle = 0;
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(980.0, 640.0)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1320.0, 860.0)));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn compact_bar_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();
        let rec_info = self.recorder.as_ref().map(|rec| {
            (
                rec.is_paused(),
                rec.elapsed(),
                rec.supports_pause(),
                rec.has_webcam,
                rec.is_laser_enabled(),
            )
        });

        egui::Frame::default()
            .fill(tokens.bg_container)
            .stroke(Stroke::new(1.5, tokens.primary_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding = Vec2::new(9.0, 5.0);
                ui.horizontal_centered(|ui| {
                    // Thumbnail with right-click quick popup + drag handle
                    let thumb_resp = self.render_thumbnail_popup(ui, 28.0);
                    if thumb_resp.drag_started() {
                        self.compact_bar_settle = 0;
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    let drag_resp = ui.add(
                        egui::Label::new(
                            RichText::new("⋮⋮")
                                .size(14.0)
                                .strong()
                                .color(tokens.text_tertiary),
                        )
                        .sense(Sense::drag()),
                    );
                    if drag_resp.drag_started() {
                        self.compact_bar_settle = 0;
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    ui.separator();

                    // When actively recording, show focused recording controls
                    if let Some((is_paused, elapsed, can_pause, has_webcam, laser_on)) = rec_info {
                        let (badge_text, badge_fg, badge_bg) = if is_paused {
                            (
                                format!(
                                    "TẠM DỪNG {:02}:{:02}",
                                    elapsed.as_secs() / 60,
                                    elapsed.as_secs() % 60
                                ),
                                tokens.warning,
                                tokens.warning_bg,
                            )
                        } else {
                            (
                                format!(
                                    "REC {:02}:{:02}",
                                    elapsed.as_secs() / 60,
                                    elapsed.as_secs() % 60
                                ),
                                tokens.error,
                                tokens.error_bg,
                            )
                        };
                        ant_tag(ui, &badge_text, badge_fg, badge_bg);
                        let pause_resp = ui
                            .add_enabled(
                                can_pause,
                                egui::Button::new(if is_paused { "Tiếp tục" } else { "Tạm dừng" }),
                            )
                            .on_disabled_hover_text(
                                "Không hỗ trợ tạm dừng khi đang quay kèm âm thanh hoặc webcam (tránh lệch tiếng/hình)",
                            );
                        if pause_resp.clicked()
                            && let Some(r) = &mut self.recorder
                        {
                            r.toggle_pause();
                            self.platform.set_recording_state(true, r.is_paused());
                        }
                        if ui
                            .button("Chụp")
                            .on_hover_text("Chụp ảnh nhanh khi đang quay")
                            .clicked()
                        {
                            self.capture_snapshot_while_recording(&ctx);
                        }
                        if ant_segmented_tab(ui, &tokens, laser_on, "Bút laser")
                            .on_hover_text("Bật/tắt vệt bút laser theo con trỏ chuột")
                            .clicked()
                            && let Some(r) = &self.recorder
                        {
                            r.toggle_laser();
                        }
                        if has_webcam
                            && ant_segmented_tab(ui, &tokens, self.webcam_bubble_float, "Cam")
                                .on_hover_text("Hiện/ẩn bong bóng Webcam trực tiếp")
                                .clicked()
                        {
                            self.webcam_bubble_float = !self.webcam_bubble_float;
                        }
                        if ant_danger_button(ui, &tokens, "Dừng & Lưu", Vec2::new(92.0, 30.0))
                            .clicked()
                        {
                            self.stop_recording(&ctx);
                        }
                    } else if self.scroll_cancel.is_some() {
                        ant_tag(ui, "Đang chụp cuộn…", tokens.primary, tokens.primary_bg);
                        if ant_danger_button(
                            ui,
                            &tokens,
                            "Hủy chụp cuộn (Esc)",
                            Vec2::new(138.0, 30.0),
                        )
                        .clicked()
                            && let Some(flag) = &self.scroll_cancel
                        {
                            flag.store(true, Ordering::Relaxed);
                            self.set_status("Đang dừng chụp cuộn & ghép các khung đã chụp…");
                        }
                    } else if self.starting_record {
                        ant_tag(ui, "Đang khởi động quay…", tokens.warning, tokens.warning_bg);
                    } else if self.stopping_record {
                        ant_tag(ui, "Đang lưu…", tokens.primary, tokens.primary_bg);
                    } else if let Some((deadline, _)) = &self.pending_record {
                        let remain =
                            deadline.saturating_duration_since(Instant::now()).as_secs() + 1;
                        ant_tag(
                            ui,
                            &format!("Quay sau {remain}s"),
                            tokens.warning,
                            tokens.warning_bg,
                        );
                        if ui.button("Hủy").clicked() {
                            self.pending_record = None;
                        }
                    } else if let Some(saved_path) = self.last_recorded_video.clone() {
                        ant_tag(ui, "Đã lưu video", tokens.success, tokens.success_bg);
                        let fname = saved_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| saved_path.display().to_string());
                        ui.scope(|ui| {
                            ui.set_max_width(180.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(fname).small().color(tokens.text_secondary),
                                )
                                .truncate(),
                            )
                            .on_hover_text(saved_path.display().to_string());
                        });
                        if ui.button("Mở video").clicked() {
                            let _ = open::that(&saved_path);
                        }
                        if ui.button("Mở thư mục").clicked()
                            && let Some(parent) = saved_path.parent()
                        {
                            let _ = open::that(parent);
                        }
                        if ui.button("×").on_hover_text("Đóng thông báo").clicked() {
                            self.last_recorded_video = None;
                        }
                    } else {
                        // Quick Screenshot controls
                        if ant_primary_button(ui, &tokens, "Chụp vùng", Vec2::new(82.0, 30.0))
                            .clicked()
                        {
                            self.start_region(&ctx, OverlayPurpose::Screenshot);
                        }
                        if ui.button("Toàn màn").clicked() {
                            self.capture_full(&ctx, false);
                        }
                        if ui.button("Cửa sổ").clicked() {
                            self.start_region(&ctx, OverlayPurpose::Window);
                        }
                        if ui.button("Cuộn").clicked() {
                            self.start_region(&ctx, OverlayPurpose::Scroll);
                        }

                        ui.separator();

                        if ant_danger_button(ui, &tokens, "REC Quay", Vec2::new(82.0, 30.0))
                            .clicked()
                        {
                            let _ = self.settings.save();
                            self.start_record_source(&ctx);
                        }
                        let src_label = match self.record_source {
                            RecordSource::FullScreen => "Màn",
                            RecordSource::Region => "Vùng",
                            RecordSource::Window => "Cửa sổ",
                            RecordSource::WebcamOnly => "Webcam",
                        };
                        if ui
                            .button(src_label)
                            .on_hover_text("Đổi nguồn quay: Toàn màn / Vùng / Cửa sổ / Webcam")
                            .clicked()
                        {
                            self.record_source = match self.record_source {
                                RecordSource::FullScreen => RecordSource::Region,
                                RecordSource::Region => RecordSource::Window,
                                RecordSource::Window => RecordSource::WebcamOnly,
                                RecordSource::WebcamOnly => RecordSource::FullScreen,
                            };
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Ẩn").on_hover_text("Thu vào khay hệ thống").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        }
                        if ui.button("Mở rộng").clicked() {
                            self.exit_compact_bar(&ctx);
                        }
                    });
                });
            });
    }

    fn capture_snapshot_while_recording(&mut self, ctx: &egui::Context) {
        let idx = self.selected_monitor;
        let should_hide = !self.hidden_for_record && self.settings.hide_app_before_capture;
        if should_hide {
            self.snapshot_was_visible = true;
            self.hide_for_capture(ctx);
        }
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            if should_hide {
                std::thread::sleep(Duration::from_millis(150));
                crate::platform::dwm_flush();
            }
            match capture::capture_monitor(idx) {
                Ok(img) => {
                    let _ = tx.send(AppEvent::Captured(img, "Ảnh khi đang quay".into()));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Error(format!("{e:#}")));
                }
            }
            ctx2.request_repaint();
        });
    }

    fn on_captured(&mut self, ctx: &egui::Context, image: RgbaImage, source: String) {
        let is_recording = self.recorder.is_some();
        if image.width() == 0 || image.height() == 0 {
            if is_recording {
                if std::mem::take(&mut self.snapshot_was_visible) {
                    self.restore_after_capture(ctx, false);
                } else {
                    self.capturing_screen = false;
                }
            } else {
                self.restore_after_capture(ctx, true);
            }
            self.set_error("Ảnh chụp rỗng (0×0 px), không thể lưu hoặc mở trình sửa");
            return;
        }
        if is_recording {
            if std::mem::take(&mut self.snapshot_was_visible) {
                self.restore_after_capture(ctx, false);
            } else {
                self.capturing_screen = false;
            }
            let mut notes = Vec::new();
            if self.settings.copy_after_capture {
                match tools::copy_image_to_clipboard(&image) {
                    Ok(()) => notes.push("đã sao chép clipboard".to_string()),
                    Err(e) => notes.push(format!("clipboard lỗi: {e}")),
                }
            }
            let path = self
                .settings
                .output_path("capture", self.settings.image_format.extension());
            match tools::save_image(
                &image,
                &path,
                self.settings.image_format,
                self.settings.jpeg_quality,
            ) {
                Ok(()) => {
                    self.history_loaded = false;
                    notes.push(format!("đã lưu {}", path.display()));
                }
                Err(e) => notes.push(format!("lưu lỗi: {e:#}")),
            }
            self.set_status(if notes.is_empty() {
                format!("Đã chụp: {source}")
            } else {
                format!("Đã chụp {source} — {}", notes.join(", "))
            });
            return;
        }
        if self.compact_bar && self.settings.open_editor_after_capture {
            self.exit_compact_bar(ctx);
        }
        self.restore_after_capture(ctx, true);
        self.current_image = Some(image);
        self.current_source = source.clone();
        self.annotations.clear();
        self.redo_annotations.clear();
        self.image_undo.clear();
        self.adjustments = Adjustments::default();
        self.step_counter = 1;
        self.selected_ann = None;
        self.drag_ann_last = None;
        self.resize_ann_corner = None;
        self.annotations_dirty = true;
        self.adjustments_dirty = true;
        self.cached_annotated = None;
        self.cached_adjusted = None;
        self.preview_dirty = true;
        self.history_loaded = false;
        if self.settings.open_editor_after_capture {
            self.page = Page::Editor;
        }
        let mut notes = Vec::new();
        if self.settings.copy_after_capture {
            let exported = self.export_image();
            let to_copy = exported
                .as_ref()
                .unwrap_or_else(|| self.current_image.as_ref().unwrap());
            match tools::copy_image_to_clipboard(to_copy) {
                Ok(()) => notes.push("đã sao chép clipboard".to_string()),
                Err(e) => notes.push(format!("clipboard lỗi: {e}")),
            }
        }
        if self.settings.save_after_capture {
            match self.export_to_file() {
                Ok(path) => notes.push(format!("đã lưu {}", path.display())),
                Err(e) => notes.push(format!("lưu lỗi: {e:#}")),
            }
        }
        self.set_status(if notes.is_empty() {
            format!("Đã chụp: {source}")
        } else {
            format!("Đã chụp {source} — {}", notes.join(", "))
        });
    }

    fn set_frame_style(&mut self, style: FrameStyle) {
        self.settings.frame_style = style;
        self.frame_on_export = style != FrameStyle::None;
        if style != FrameStyle::None && self.settings.frame_width == 0 {
            self.settings.frame_width = 6;
        }
        self.preview_dirty = true;
    }

    fn set_frame_width(&mut self, width: u32) {
        self.settings.frame_width = width.min(64);
        if width > 0 {
            if self.settings.frame_style == FrameStyle::None {
                self.settings.frame_style = FrameStyle::Solid;
            }
            self.frame_on_export = true;
        }
        self.preview_dirty = true;
    }

    fn frame_controls(&mut self, ui: &mut egui::Ui, tokens: &AntTokens, id_prefix: &str) {
        ui.horizontal(|ui| {
            ui.label("Kiểu khung:");
            let mut style = self.settings.frame_style;
            egui::ComboBox::from_id_salt(format!("{id_prefix}-frame-style"))
                .selected_text(style.label())
                .show_ui(ui, |ui| {
                    for candidate in FrameStyle::ALL {
                        ui.selectable_value(&mut style, candidate, candidate.label());
                    }
                });
            if style != self.settings.frame_style {
                self.set_frame_style(style);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Màu 1:");
            if ui
                .color_edit_button_srgb(&mut self.settings.frame_color)
                .changed()
            {
                self.preview_dirty = true;
            }
            ui.add_space(8.0);
            ui.label("Màu 2:");
            if ui
                .color_edit_button_srgb(&mut self.settings.frame_color_2)
                .changed()
            {
                self.preview_dirty = true;
            }
        });
        ui.add_space(4.0);
        ui.label("Độ dày khung (px):");
        let mut width = self.settings.frame_width;
        if ui
            .add(egui::Slider::new(&mut width, 0..=64).suffix(" px"))
            .changed()
        {
            self.set_frame_width(width);
        }
        ui.horizontal_wrapped(|ui| {
            for preset in [0, 2, 4, 8, 12, 16, 24] {
                if ant_segmented_tab(
                    ui,
                    tokens,
                    self.settings.frame_width == preset,
                    &format!("{preset}"),
                )
                .clicked()
                {
                    self.set_frame_width(preset);
                }
            }
        });
        ui.label(
            RichText::new(if self.settings.frame_width == 0 {
                "0 px = không viền, giữ nguyên pixel gốc"
            } else {
                "Viền vẽ ngoài ảnh, không che nội dung"
            })
            .small()
            .color(tokens.text_tertiary),
        );
        ui.add_space(4.0);
        ui.label("Lề nền (px):");
        if ui
            .add(egui::Slider::new(&mut self.settings.frame_padding, 0..=200).suffix(" px"))
            .changed()
        {
            self.preview_dirty = true;
        }
        ui.label("Bo góc (px):");
        if ui
            .add(egui::Slider::new(&mut self.settings.corner_radius, 0..=120).suffix(" px"))
            .changed()
        {
            self.preview_dirty = true;
        }
    }

    fn export_image_cached(&mut self) -> Option<RgbaImage> {
        let src = self.current_image.as_ref()?;
        if self.annotations_dirty || self.cached_annotated.is_none() {
            self.cached_annotated = Some(render_annotations(src, &self.annotations));
            self.annotations_dirty = false;
            self.adjustments_dirty = true;
        }
        let annotated = self.cached_annotated.as_ref()?;
        if self.adjustments_dirty || self.cached_adjusted.is_none() {
            self.cached_adjusted = Some(effects::apply_adjustments(annotated, self.adjustments));
            self.adjustments_dirty = false;
        }
        let adjusted = self.cached_adjusted.as_ref()?;
        let framed = if self.frame_on_export {
            effects::apply_frame(adjusted, &self.settings)
        } else {
            adjusted.clone()
        };
        Some(if self.watermark_on {
            effects::apply_watermark(&framed, &self.settings.watermark)
        } else {
            framed
        })
    }

    fn export_image(&self) -> Option<RgbaImage> {
        let src = self.current_image.as_ref()?;
        let annotated = render_annotations(src, &self.annotations);
        let adjusted = effects::apply_adjustments(&annotated, self.adjustments);
        let framed = if self.frame_on_export {
            effects::apply_frame(&adjusted, &self.settings)
        } else {
            adjusted
        };
        Some(if self.watermark_on {
            effects::apply_watermark(&framed, &self.settings.watermark)
        } else {
            framed
        })
    }

    fn export_to_file(&mut self) -> anyhow::Result<PathBuf> {
        let img = self
            .export_image()
            .ok_or_else(|| anyhow::anyhow!("Chưa có ảnh để lưu"))?;
        if img.width() == 0 || img.height() == 0 {
            anyhow::bail!("Ảnh chụp rỗng (0×0 px), không thể lưu");
        }
        let path = self
            .settings
            .output_path("capture", self.settings.image_format.extension());
        tools::save_image(
            &img,
            &path,
            self.settings.image_format,
            self.settings.jpeg_quality,
        )?;
        self.history_loaded = false;
        Ok(path)
    }

    fn stop_webcam_preview(&mut self) {
        if let Some(h) = self.webcam_preview.take() {
            std::thread::spawn(move || h.stop());
        }
        self.webcam_preview_tex = None;
        self.webcam_bubble_float = false;
    }

    fn toggle_webcam_preview(&mut self, ctx: &egui::Context) {
        if self.webcam_preview.is_some() {
            self.stop_webcam_preview();
            self.set_status("Đã tắt xem trước Webcam");
            return;
        }
        if self.recorder.is_some() || self.starting_record {
            self.set_error("Đang quay video, không thể bật xem trước Webcam lúc này.");
            return;
        }
        if self.settings.webcam_device.trim().is_empty() {
            if let Some(first) = self.video_devices.first().cloned() {
                self.settings.webcam_device = first;
                let _ = self.settings.save();
            } else {
                self.refresh_dshow_devices(ctx);
                self.set_error(
                    "Chưa tìm thấy thiết bị Webcam. Đang quét lại thiết bị… Vui lòng bấm lại sau vài giây.",
                );
                return;
            }
        }
        let dev = self.settings.webcam_device.clone();
        match WebcamPreviewHandle::start(
            &self.settings.ffmpeg_path,
            dev,
            self.settings.webcam_mirror,
            self.settings.webcam_round,
            self.settings.webcam_border,
        ) {
            Ok(h) => {
                self.webcam_preview = Some(h);
                self.set_status("Đang xem trước Webcam trực tiếp");
            }
            Err(e) => self.set_error(format!("Không mở được Webcam: {e:#}")),
        }
    }

    fn start_download_ffmpeg(&mut self, ctx: &egui::Context) {
        if self.ffmpeg_downloading {
            return;
        }
        let dest_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("tools")))
            .unwrap_or_else(|| self.settings.output_dir.join("tools"));
        self.ffmpeg_downloading = true;
        self.set_status("Đang tải FFmpeg tự động (~75 MB), vui lòng đợi…");
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = recorder::download_ffmpeg(&dest_dir).map_err(|e| format!("{e:#}"));
            let _ = tx.send(AppEvent::FfmpegDownloaded(res));
            ctx2.request_repaint();
        });
    }

    // ---------- recording ----------
    fn record_config(&self, region: Option<CaptureRect>) -> RecordConfig {
        let origin = self
            .monitors
            .get(self.selected_monitor)
            .map(|m| (m.x, m.y))
            .unwrap_or((0, 0));
        let webcam_only = self.record_source == RecordSource::WebcamOnly;
        RecordConfig {
            monitor_index: self.selected_monitor,
            monitor_origin: origin,
            region,
            fps: self.settings.video_fps,
            format: self.settings.video_format,
            quality: self.settings.video_quality,
            bitrate_kbps: self.settings.video_bitrate_kbps,
            use_hw_encoder: self.settings.use_hw_encoder,
            output: self
                .settings
                .video_output_path("record", self.settings.video_format.extension()),
            ffmpeg_path: self.settings.ffmpeg_path.clone(),
            audio_device: if self.settings.audio_enabled
                && !self.settings.audio_device.trim().is_empty()
                && self.settings.video_format != VideoFormat::Gif
            {
                Some(self.settings.audio_device.clone())
            } else {
                None
            },
            audio_device_2: if self.settings.audio_enabled
                && self.settings.audio_2_enabled
                && !self.settings.audio_device_2.trim().is_empty()
                && self.settings.video_format != VideoFormat::Gif
            {
                Some(self.settings.audio_device_2.clone())
            } else {
                None
            },
            webcam_device: if (self.settings.webcam_enabled || webcam_only)
                && !self.settings.webcam_device.trim().is_empty()
                && (self.settings.video_format != VideoFormat::Gif || webcam_only)
            {
                Some(self.settings.webcam_device.clone())
            } else {
                None
            },
            webcam_width: self.settings.webcam_width,
            webcam_position: self.settings.webcam_position,
            webcam_round: self.settings.webcam_round,
            webcam_mirror: self.settings.webcam_mirror,
            webcam_border: self.settings.webcam_border,
            webcam_only,
            cursor_highlight: self.settings.cursor_highlight,
            click_ripple: self.settings.click_ripple,
            keystroke_hud: self.settings.keystroke_hud,
            auto_zoom: self.settings.auto_zoom,
            video_frame_color: if self.settings.video_frame_enabled {
                Some(self.settings.frame_color)
            } else {
                None
            },
        }
    }

    fn start_recording_async(&mut self, ctx: &egui::Context, cfg: RecordConfig) {
        self.starting_record = true;
        self.set_status("Đang khởi động bộ quay video…");
        let hide_for_record = self.auto_collapse_on_record;
        if hide_for_record {
            self.hidden_for_record = true;
            if self.floating_bar.is_available() {
                self.floating_bar_active = true;
            }
            self.compact_bar_settle = 0;
            crate::platform::hide_window_for_capture(self.main_hwnd);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.sync_floating_bar(ctx);
        }
        let pending_preview = self.pending_webcam_stop.take();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            if let Some(preview) = pending_preview {
                preview.stop();
            }
            if hide_for_record {
                std::thread::sleep(Duration::from_millis(180));
                crate::platform::dwm_flush();
            }
            let res = recorder::start_recording(cfg).map_err(|e| format!("{e:#}"));
            let _ = tx.send(AppEvent::RecordStarted(res));
            ctx2.request_repaint();
        });
    }

    fn queue_record(&mut self, ctx: &egui::Context, region: Option<CaptureRect>) {
        if self.starting_record || self.stopping_record {
            return;
        }
        if self.recorder.is_some() {
            self.stop_recording(ctx);
            return;
        }
        self.last_recorded_video = None;

        // Auto-select webcam / audio device if empty before building RecordConfig.
        let need_webcam =
            self.settings.webcam_enabled || self.record_source == RecordSource::WebcamOnly;
        let mut settings_dirty = false;
        if need_webcam && self.settings.webcam_device.trim().is_empty() {
            if let Some(first) = self.video_devices.first().cloned() {
                self.settings.webcam_device = first;
                settings_dirty = true;
            } else {
                self.refresh_dshow_devices(ctx);
                if self.record_source == RecordSource::WebcamOnly {
                    self.set_error(
                        "Chưa tìm thấy Webcam để quay. Đang quét thiết bị… Vui lòng bấm lại sau vài giây.",
                    );
                    return;
                }
            }
        }
        if self.settings.audio_enabled
            && self.settings.audio_device.trim().is_empty()
            && let Some(first) = self.audio_devices.first().cloned()
        {
            self.settings.audio_device = first;
            settings_dirty = true;
        }
        if settings_dirty {
            let _ = self.settings.save();
        }

        // Release DirectShow webcam (or idle preview) before FFmpeg recording opens it,
        // without blocking the UI thread.
        if self.webcam_preview.is_some()
            && (need_webcam || !self.webcam_bubble_float)
        {
            if let Some(old) = self.pending_webcam_stop.take() {
                std::thread::spawn(move || old.stop());
            }
            self.pending_webcam_stop = self.webcam_preview.take();
            self.webcam_preview_tex = None;
            self.webcam_bubble_float = false;
        }
        let cfg = self.record_config(region);
        self.page = Page::Record;
        if self.settings.countdown_seconds == 0 {
            self.start_recording_async(ctx, cfg);
        } else {
            let wait = Duration::from_secs(self.settings.countdown_seconds as u64);
            self.pending_record = Some((Instant::now() + wait, cfg));
            if self.auto_collapse_on_record && self.floating_bar.is_available() {
                self.hidden_for_record = true;
                self.floating_bar_active = true;
                self.compact_bar_settle = 0;
                crate::platform::hide_window_for_capture(self.main_hwnd);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.sync_floating_bar(ctx);
            }
            self.set_status(format!(
                "Bắt đầu quay sau {} giây…",
                self.settings.countdown_seconds
            ));
        }
    }

    fn start_record_source(&mut self, ctx: &egui::Context) {
        match self.record_source {
            RecordSource::FullScreen | RecordSource::WebcamOnly => self.queue_record(ctx, None),
            RecordSource::Region => self.start_region(ctx, OverlayPurpose::Record),
            RecordSource::Window => {
                let Some(pos) = self.selected_window else {
                    self.set_error("Chưa chọn cửa sổ để quay");
                    return;
                };
                let Some(info) = self.windows.get(pos).cloned() else {
                    return;
                };
                let cx = info.x + info.width as i32 / 2;
                let cy = info.y + info.height as i32 / 2;
                let Some((mi, mon)) = self
                    .monitors
                    .iter()
                    .enumerate()
                    .find(|(_, m)| {
                        cx >= m.x
                            && cx < m.x + m.width as i32
                            && cy >= m.y
                            && cy < m.y + m.height as i32
                    })
                    .map(|(i, m)| (i, m.clone()))
                else {
                    self.set_error("Không xác định được màn hình của cửa sổ");
                    return;
                };
                self.selected_monitor = mi;
                let rect = CaptureRect {
                    x: (info.x - mon.x).max(0) as u32,
                    y: (info.y - mon.y).max(0) as u32,
                    width: info.width,
                    height: info.height,
                }
                .clamp_to(mon.width, mon.height)
                .map(|r| r.even());
                match rect {
                    Some(r) => {
                        self.set_status(format!(
                            "Quay khu vực cửa sổ '{}' (cố định vị trí ban đầu)",
                            info.title
                        ));
                        self.queue_record(ctx, Some(r));
                    }
                    None => self.set_error("Khu vực cửa sổ không hợp lệ"),
                }
            }
        }
    }

    fn stop_recording(&mut self, ctx: &egui::Context) {
        if let Some(rec) = self.recorder.take() {
            self.platform.set_recording_state(false, false);
            self.stopping_record = true;
            self.set_status("Đang hoàn tất & đóng file video…");
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let res = rec.stop().map_err(|e| format!("{e:#}"));
                let _ = tx.send(AppEvent::RecordStopped(res));
                ctx2.request_repaint();
            });
        }
    }

    fn handle_command(&mut self, ctx: &egui::Context, cmd: AppCommand) {
        match cmd {
            AppCommand::Region => self.start_region(ctx, OverlayPurpose::Screenshot),
            AppCommand::FullScreen => self.capture_full(ctx, false),
            AppCommand::Window => self.start_region(ctx, OverlayPurpose::Window),
            AppCommand::Scroll => self.start_region(ctx, OverlayPurpose::Scroll),
            AppCommand::RecordFull => {
                self.record_source = RecordSource::FullScreen;
                self.start_record_source(ctx);
            }
            AppCommand::RecordRegion => {
                self.record_source = RecordSource::Region;
                self.start_record_source(ctx);
            }
            AppCommand::RecordToggle => {
                if self.pending_record.is_some() {
                    self.pending_record = None;
                    if let Some(h) = self.pending_webcam_stop.take() {
                        std::thread::spawn(move || h.stop());
                    }
                    self.floating_bar_active = false;
                    self.floating_bar.hide();
                    if self.hidden_for_record {
                        self.restore_from_hidden_for_record(ctx);
                    }
                    self.set_status("Đã hủy đếm ngược quay video");
                } else if self.recorder.is_some() {
                    self.stop_recording(ctx);
                } else {
                    self.start_record_source(ctx);
                }
            }
            AppCommand::PauseToggle => {
                if let Some(r) = &mut self.recorder {
                    if r.supports_pause() {
                        r.toggle_pause();
                        let paused = r.is_paused();
                        self.platform.set_recording_state(true, paused);
                        self.set_status(if paused {
                            "Đã tạm dừng quay video"
                        } else {
                            "Đã tiếp tục quay video"
                        });
                    } else {
                        self.set_status(
                            "Không hỗ trợ tạm dừng khi đang quay kèm âm thanh hoặc webcam",
                        );
                    }
                }
            }
            AppCommand::CompactBar => {
                self.floating_bar_active = false;
                self.floating_bar.hide();
                self.hidden_for_record = false;
                self.enter_compact_bar(ctx);
            }
            AppCommand::Show => {
                self.floating_bar_active = false;
                self.floating_bar.hide();
                self.hidden_for_record = false;
                if self.compact_bar {
                    self.exit_compact_bar(ctx);
                }
                self.restore_after_capture(ctx, true);
            }
            AppCommand::Quit => {
                self.floating_bar_active = false;
                self.floating_bar.hide();
                self.stop_webcam_preview();
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn handle_floating_bar_action(&mut self, ctx: &egui::Context, action: FloatingBarAction) {
        match action {
            FloatingBarAction::Stop => self.stop_recording(ctx),
            FloatingBarAction::TogglePause => {
                if let Some(r) = &mut self.recorder
                    && r.supports_pause()
                {
                    r.toggle_pause();
                    let paused = r.is_paused();
                    self.platform.set_recording_state(true, paused);
                    self.set_status(if paused {
                        "Đã tạm dừng quay video"
                    } else {
                        "Đã tiếp tục quay video"
                    });
                }
            }
            FloatingBarAction::Snapshot => self.capture_snapshot_while_recording(ctx),
            FloatingBarAction::ToggleLaser => {
                if let Some(r) = &self.recorder {
                    r.toggle_laser();
                }
            }
            FloatingBarAction::ToggleWebcam => {
                self.webcam_bubble_float = !self.webcam_bubble_float;
            }
            FloatingBarAction::OpenVideo => {
                if let Some(path) = &self.last_recorded_video {
                    let _ = open::that(path);
                }
            }
            FloatingBarAction::OpenFolder => {
                if let Some(path) = &self.last_recorded_video
                    && let Some(parent) = path.parent()
                {
                    let _ = open::that(parent);
                }
            }
            FloatingBarAction::ExpandStudio => {
                self.floating_bar_active = false;
                self.floating_bar.hide();
                self.hidden_for_record = false;
                if self.compact_bar {
                    self.exit_compact_bar(ctx);
                }
                self.restore_after_capture(ctx, true);
            }
            FloatingBarAction::Dismiss => {
                self.floating_bar_active = false;
                self.floating_bar.hide();
                self.last_recorded_video = None;
                if self.hidden_for_record {
                    if !self.settings.minimize_to_tray {
                        self.restore_from_hidden_for_record(ctx);
                    } else {
                        self.hidden_for_record = false;
                    }
                }
            }
            FloatingBarAction::CancelCountdown => {
                self.pending_record = None;
                if let Some(h) = self.pending_webcam_stop.take() {
                    std::thread::spawn(move || h.stop());
                }
                self.floating_bar_active = false;
                self.floating_bar.hide();
                if self.hidden_for_record {
                    self.restore_from_hidden_for_record(ctx);
                }
                self.set_status("Đã hủy đếm ngược quay video");
            }
            FloatingBarAction::Unavailable => {
                self.floating_bar_active = false;
                self.floating_bar.hide();
                if self.hidden_for_record {
                    self.restore_from_hidden_for_record(ctx);
                }
                self.set_status(
                    "Không thể bật thanh điều khiển nổi trên máy này — đang hiển thị cửa sổ chính.",
                );
            }
        }
    }

    fn sync_floating_bar(&mut self, ctx: &egui::Context) {
        if !self.floating_bar_active || !self.floating_bar.is_available() {
            self.floating_bar.hide();
            return;
        }
        let mode = if let Some(rec) = &self.recorder {
            FloatingBarMode::Recording {
                elapsed_secs: rec.elapsed().as_secs(),
                paused: rec.is_paused(),
                can_pause: rec.supports_pause(),
                laser_on: rec.is_laser_enabled(),
                has_webcam: rec.has_webcam,
                webcam_float: self.webcam_bubble_float,
            }
        } else if self.stopping_record {
            FloatingBarMode::Stopping
        } else if self.starting_record {
            FloatingBarMode::Starting
        } else if let Some((deadline, _)) = &self.pending_record {
            FloatingBarMode::Countdown {
                seconds_left: deadline.saturating_duration_since(Instant::now()).as_secs() + 1,
            }
        } else if let Some(path) = &self.last_recorded_video {
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            FloatingBarMode::Saved { file_name }
        } else {
            self.floating_bar_active = false;
            FloatingBarMode::Hidden
        };

        let ctx_scale = ctx.pixels_per_point().max(1.0);
        let (monitor_rect, scale) = if let Some(m) = self.monitors.get(self.selected_monitor) {
            let s = if m.scale.is_finite() && m.scale > 0.5 {
                m.scale
            } else {
                ctx_scale
            };
            ((m.x, m.y, m.width as i32, m.height as i32), s)
        } else {
            ((0, 0, 1920, 1080), ctx_scale)
        };

        self.floating_bar.update(FloatingBarState {
            mode,
            dark_mode: self.settings.dark_mode,
            accent: self.settings.accent,
            scale,
            monitor_rect,
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                AppEvent::Captured(img, label) => {
                    self.scroll_cancel = None;
                    self.on_captured(ctx, img, label);
                }
                AppEvent::OverlayReady {
                    image,
                    monitor_index,
                    purpose,
                } => {
                    let texture = load_overlay_texture(ctx, "overlay", &image);
                    let mon_origin = self
                        .monitors
                        .get(monitor_index)
                        .map(|m| (m.x, m.y))
                        .unwrap_or((0, 0));
                    let win_rects: Vec<(CaptureRect, String)> = if purpose == OverlayPurpose::Window
                    {
                        capture::windows_z_order()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|w| !w.minimized)
                            .filter_map(|w| {
                                let rx = w.x - mon_origin.0;
                                let ry = w.y - mon_origin.1;
                                if rx >= image.width() as i32
                                    || ry >= image.height() as i32
                                    || rx + w.width as i32 <= 0
                                    || ry + w.height as i32 <= 0
                                {
                                    return None;
                                }
                                let x0 = rx.max(0) as u32;
                                let y0 = ry.max(0) as u32;
                                let x1 = (rx + w.width as i32).min(image.width() as i32) as u32;
                                let y1 = (ry + w.height as i32).min(image.height() as i32) as u32;
                                let r = CaptureRect {
                                    x: x0,
                                    y: y0,
                                    width: x1.saturating_sub(x0),
                                    height: y1.saturating_sub(y0),
                                }
                                .clamp_to(image.width(), image.height())?;
                                let label = if w.app_name.is_empty() {
                                    w.title
                                } else {
                                    format!("{} — {}", w.app_name, w.title)
                                };
                                Some((r, label))
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let (target_size, target_pos) = self.overlay_geometry(ctx, monitor_index, &image);
                    self.capturing_screen = false;
                    self.overlay = Some(OverlayState {
                        image,
                        texture,
                        monitor_index,
                        purpose,
                        windows: win_rects,
                        drag_start: None,
                        drag_current: None,
                        settle_frames: 6,
                        selected_window_label: None,
                    });
                    crate::platform::show_window_after_capture(self.main_hwnd, true);
                    apply_overlay_viewport(ctx, target_size, target_pos);
                    ctx.request_repaint();
                }
                AppEvent::Error(msg) => {
                    self.scroll_cancel = None;
                    let snap_was_vis = std::mem::take(&mut self.snapshot_was_visible);
                    if self.recorder.is_none() && !self.starting_record && !self.stopping_record {
                        self.floating_bar_active = false;
                        self.floating_bar.hide();
                        self.hidden_for_record = false;
                        self.restore_after_capture(ctx, true);
                    } else if snap_was_vis {
                        self.restore_after_capture(ctx, false);
                    } else {
                        self.capturing_screen = false;
                    }
                    self.set_error(format!("Lỗi: {msg}"));
                }
                AppEvent::Status(msg) => self.set_status(msg),
                AppEvent::Devices(video, audio) => {
                    let mut changed = false;
                    if let Some(first) = audio.first()
                        && self.settings.audio_device.trim().is_empty()
                    {
                        self.settings.audio_device = first.clone();
                        changed = true;
                    }
                    if let Some(first) = video.first()
                        && self.settings.webcam_device.trim().is_empty()
                    {
                        self.settings.webcam_device = first.clone();
                        changed = true;
                    }
                    if changed {
                        let _ = self.settings.save();
                    }
                    self.set_status(format!(
                        "Tìm thấy {} webcam, {} thiết bị âm thanh",
                        video.len(),
                        audio.len()
                    ));
                    self.video_devices = video;
                    self.audio_devices = audio;
                }
                AppEvent::OcrDone(res) => {
                    self.ocr_busy = false;
                    match res {
                        Ok(text) => {
                            self.tool_result = if text.is_empty() {
                                "Không nhận diện được chữ nào trong ảnh.".into()
                            } else {
                                text
                            };
                            self.set_status("Đã hoàn tất nhận dạng chữ (OCR)");
                        }
                        Err(e) => self.set_error(e),
                    }
                }
                AppEvent::RecordStarted(res) => {
                    self.starting_record = false;
                    match res {
                        Ok(handle) => {
                            self.last_record_stats = recorder::RecordStats::default();
                            self.last_recorded_video = None;
                            let out_display = handle.output.display().to_string();
                            self.recorder = Some(handle);
                            self.platform.set_recording_state(true, false);
                            if self.auto_collapse_on_record {
                                self.hidden_for_record = true;
                                if self.floating_bar.is_available() {
                                    self.floating_bar_active = true;
                                }
                                crate::platform::hide_window_for_capture(self.main_hwnd);
                                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                            }
                            self.set_status(format!("Đang quay: {out_display}"));
                        }
                        Err(e) => {
                            self.floating_bar_active = false;
                            self.floating_bar.hide();
                            if self.hidden_for_record {
                                self.restore_from_hidden_for_record(ctx);
                            }
                            if self.compact_bar {
                                self.exit_compact_bar(ctx);
                            }
                            self.set_error(format!("Không quay được: {e}"));
                        }
                    }
                }
                AppEvent::RecordStopped(res) => {
                    self.stopping_record = false;
                    self.platform.set_recording_state(false, false);
                    self.last_record_stats = recorder::RecordStats::default();
                    self.last_webcam_frame_sig = None;
                    if self.webcam_preview.is_none() {
                        self.webcam_preview_tex = None;
                        self.webcam_bubble_float = false;
                    }
                    match res {
                        Ok(path) => {
                            self.history_loaded = false;
                            self.last_recorded_video = Some(path.clone());
                            self.set_status(format!("Đã lưu video: {}", path.display()));
                            if !(self.floating_bar_active && self.floating_bar.is_available())
                                && self.hidden_for_record
                            {
                                self.restore_from_hidden_for_record(ctx);
                            }
                        }
                        Err(e) => {
                            self.floating_bar_active = false;
                            self.floating_bar.hide();
                            if self.hidden_for_record {
                                self.restore_from_hidden_for_record(ctx);
                            }
                            if self.compact_bar {
                                self.exit_compact_bar(ctx);
                            }
                            self.set_error(format!("Quay video lỗi: {e}"));
                        }
                    }
                }
                AppEvent::ThumbnailReady(path, img) => {
                    self.thumbnail_loading.remove(&path);
                    let tex = load_texture(ctx, &path.to_string_lossy(), &img);
                    self.history_textures.insert(path, tex);
                }
                AppEvent::VideoToolDone(res) => {
                    self.video_tool_busy = false;
                    match res {
                        Ok(path) => {
                            self.history_loaded = false;
                            self.trim_target = None;
                            self.set_status(format!("Đã xuất xong: {}", path.display()));
                        }
                        Err(e) => self.set_error(e),
                    }
                }
                AppEvent::FfmpegDownloaded(res) => {
                    self.ffmpeg_downloading = false;
                    match res {
                        Ok(path) => {
                            self.settings.ffmpeg_path = path.to_string_lossy().to_string();
                            let _ = self.settings.save();
                            self.refresh_ffmpeg_version(ctx);
                            self.set_status(format!("Đã tải xong FFmpeg: {}", path.display()));
                        }
                        Err(e) => self.set_error(e),
                    }
                }
                AppEvent::FfmpegVersion(path, ver) => {
                    if path == self.settings.ffmpeg_path {
                        self.cached_ffmpeg_version = ver;
                        self.ffmpeg_checking = false;
                    }
                }
            }
        }
        for cmd in self.platform.poll() {
            self.handle_command(ctx, cmd);
        }
        for action in self.floating_bar.poll_actions() {
            self.handle_floating_bar_action(ctx, action);
        }
        if !self.starting_record
            && let Some((deadline, _)) = &self.pending_record
            && Instant::now() >= *deadline
        {
            let (_, cfg) = self.pending_record.take().unwrap();
            self.start_recording_async(ctx, cfg);
        }
        if !self.stopping_record
            && self.recorder.as_ref().is_some_and(|r| r.is_finished())
        {
            self.stop_recording(ctx);
        }
        self.sync_floating_bar(ctx);
    }

    fn overlay_geometry(
        &self,
        ctx: &egui::Context,
        monitor_index: usize,
        image: &RgbaImage,
    ) -> (Vec2, Pos2) {
        let ctx_scale = ctx.pixels_per_point().max(1.0);
        if let Some(mon) = self.monitors.get(monitor_index) {
            // egui-winit multiplies both OuterPosition and InnerSize by the active
            // viewport's pixels_per_point (`ctx_scale`), so divide all physical monitor
            // coordinates by `ctx_scale` consistently for mixed-DPI multi-monitor setups.
            let w = (mon.width.max(image.width()) as f32 / ctx_scale).max(320.0);
            let h = (mon.height.max(image.height()) as f32 / ctx_scale).max(240.0);
            let x = mon.x as f32 / ctx_scale;
            let y = mon.y as f32 / ctx_scale;
            (Vec2::new(w, h), Pos2::new(x, y))
        } else {
            (
                Vec2::new(
                    (image.width() as f32 / ctx_scale).max(320.0),
                    (image.height() as f32 / ctx_scale).max(240.0),
                ),
                Pos2::ZERO,
            )
        }
    }

    fn finish_overlay(&mut self, ctx: &egui::Context, rect: Option<CaptureRect>) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        let will_hide_for_scroll = matches!(overlay.purpose, OverlayPurpose::Scroll) && rect.is_some();
        let will_hide_for_record = matches!(overlay.purpose, OverlayPurpose::Record)
            && rect.is_some()
            && self.auto_collapse_on_record
            && (self.settings.countdown_seconds == 0 || self.floating_bar.is_available());
        let will_stay_hidden = will_hide_for_scroll || will_hide_for_record;

        if will_hide_for_scroll {
            self.overlay_pending_restore_normal = true;
            self.hide_for_capture(ctx);
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            if self.compact_bar {
                if !will_stay_hidden {
                    self.capturing_screen = false;
                    crate::platform::show_window_after_capture(self.main_hwnd, true);
                    self.enter_compact_bar(ctx);
                }
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(980.0, 640.0)));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1320.0, 860.0)));
                if !will_stay_hidden {
                    self.restore_after_capture(ctx, true);
                }
            }
        }
        let Some(rect) = rect else {
            self.set_status("Đã hủy chọn vùng");
            return;
        };
        self.settings.last_region = Some([rect.x, rect.y, rect.width, rect.height]);
        let _ = self.settings.save();
        match overlay.purpose {
            OverlayPurpose::Screenshot => match capture::crop_image(&overlay.image, rect) {
                Ok(img) => self.on_captured(ctx, img, "Chụp vùng".into()),
                Err(e) => self.set_error(format!("Lỗi cắt vùng: {e:#}")),
            },
            OverlayPurpose::Window => match capture::crop_image(&overlay.image, rect) {
                Ok(img) => {
                    let source = overlay
                        .selected_window_label
                        .map(|w| format!("Cửa sổ: {w}"))
                        .unwrap_or_else(|| "Cửa sổ".into());
                    self.on_captured(ctx, img, source);
                }
                Err(e) => self.set_error(format!("Lỗi chụp cửa sổ: {e:#}")),
            },
            OverlayPurpose::Record => {
                self.selected_monitor = overlay.monitor_index;
                self.queue_record(ctx, Some(rect.even()));
            }
            OverlayPurpose::Scroll => {
                let monitor_index = overlay.monitor_index;
                let cancel_flag = Arc::new(AtomicBool::new(false));
                // Flush GetAsyncKeyState(VK_ESCAPE) sticky bit from any prior Esc press.
                let _ = crate::platform::is_escape_pressed();
                self.scroll_cancel = Some(cancel_flag.clone());
                let tx = self.tx.clone();
                let ctx2 = ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(150));
                    crate::platform::dwm_flush();
                    let tx_progress = tx.clone();
                    let result = capture::scrolling_capture_cancellable(
                        monitor_index,
                        rect,
                        40,
                        &cancel_flag,
                        &move |n| {
                            let _ = tx_progress
                                .send(AppEvent::Status(format!("Chụp cuộn: đã ghép {n} khung…")));
                        },
                    );
                    match result {
                        Ok(img) => {
                            let _ = tx.send(AppEvent::Captured(img, "Chụp cuộn trang".into()));
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::Error(format!("{e:#}")));
                        }
                    }
                    ctx2.request_repaint();
                });
                self.set_status("Đang chụp cuộn, nhấn Esc để dừng sớm…");
            }
        }
    }
}

fn hotkey_bindings_from_settings(s: &Settings) -> HotkeyBindings {
    HotkeyBindings {
        region: s.hotkey_region.clone(),
        full: s.hotkey_full.clone(),
        window: s.hotkey_window.clone(),
        record: s.hotkey_record.clone(),
        pause: s.hotkey_pause.clone(),
    }
}

fn apply_overlay_viewport(ctx: &egui::Context, size: Vec2, pos: Pos2) {
    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(1.0, 1.0)));
    ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(
        egui::WindowLevel::AlwaysOnTop,
    ));
    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
}

fn load_overlay_texture(ctx: &egui::Context, name: &str, img: &RgbaImage) -> TextureHandle {
    let color = ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    // Avoid NPOT mipmap generation on full-screen overlay textures: faster upload
    // and prevents OpenGL driver black-texture artifacts on some Windows GPUs.
    ctx.load_texture(
        name,
        color,
        TextureOptions {
            magnification: TextureFilter::Nearest,
            minification: TextureFilter::Linear,
            wrap_mode: egui::TextureWrapMode::ClampToEdge,
            mipmap_mode: None,
        },
    )
}

fn load_texture(ctx: &egui::Context, name: &str, img: &RgbaImage) -> TextureHandle {
    let color = ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    ctx.load_texture(
        name,
        color,
        TextureOptions {
            magnification: TextureFilter::Nearest,
            minification: TextureFilter::Linear,
            wrap_mode: egui::TextureWrapMode::ClampToEdge,
            mipmap_mode: Some(TextureFilter::Linear),
        },
    )
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "noto".into(),
        FontData::from_static(effects::FONT_REGULAR).into(),
    );
    fonts.font_data.insert(
        "noto-bold".into(),
        FontData::from_static(effects::FONT_BOLD).into(),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "noto".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "noto".into());
    ctx.set_fonts(fonts);
}

impl CaptureApp {
    fn action_card(
        &self,
        ui: &mut egui::Ui,
        tokens: &AntTokens,
        badge: &str,
        title: &str,
        desc: &str,
        hotkey: &str,
    ) -> bool {
        let mut clicked = false;
        ant_card(ui, tokens, |ui| {
            ui.set_width(480.0);
            ui.horizontal(|ui| {
                ant_tag(ui, badge, tokens.primary, tokens.primary_bg);
                ui.label(RichText::new(title).size(16.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ant_tag(ui, hotkey, tokens.text_secondary, tokens.bg_subtle);
                });
            });
            ui.add_space(4.0);
            ui.label(RichText::new(desc).size(13.0).color(tokens.text_secondary));
            ui.add_space(10.0);
            if ant_primary_button(ui, tokens, "Bắt đầu chụp", Vec2::new(448.0, 34.0)).clicked() {
                clicked = true;
            }
        });
        clicked
    }

    fn capture_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading("Chụp màn hình");
                ui.label(
                    RichText::new("Chọn chế độ chụp vùng, toàn màn hình, cửa sổ ứng dụng hoặc cuộn trang tự động.")
                        .color(tokens.text_secondary),
                );
            });
        });
        ui.add_space(12.0);

        egui::Grid::new("capture-cards")
            .num_columns(2)
            .spacing(Vec2::new(14.0, 14.0))
            .show(ui, |ui| {
                let hk_region = self.settings.hotkey_region.clone();
                let hk_full = self.settings.hotkey_full.clone();
                let hk_window = self.settings.hotkey_window.clone();
                if self.action_card(
                    ui,
                    &tokens,
                    "01",
                    "Chụp vùng tùy chọn",
                    "Kéo chọn vùng trên màn hình đóng băng kèm kính lúp & mã màu HEX.",
                    &hk_region,
                ) {
                    self.start_region(&ctx, OverlayPurpose::Screenshot);
                }
                if self.action_card(
                    ui,
                    &tokens,
                    "02",
                    "Chụp toàn màn hình",
                    "Chụp màn hình đã chọn ở độ phân giải gốc từng pixel.",
                    &hk_full,
                ) {
                    self.capture_full(&ctx, false);
                }
                ui.end_row();
                if self.action_card(
                    ui,
                    &tokens,
                    "03",
                    "Cửa sổ / Trình duyệt",
                    "Di chuột lên cửa sổ Chrome, Edge, Firefox, App bất kỳ rồi click để chụp.",
                    &hk_window,
                ) {
                    self.start_region(&ctx, OverlayPurpose::Window);
                }
                if self.action_card(
                    ui,
                    &tokens,
                    "04",
                    "Chụp cuộn trang",
                    "Tự động cuộn nội dung và ghép các khung hình theo độ chồng lấp.",
                    "Beta",
                ) {
                    self.start_region(&ctx, OverlayPurpose::Scroll);
                }
                ui.end_row();
            });

        ui.add_space(12.0);
        ant_card(ui, &tokens, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Chụp tất cả màn hình").clicked() {
                    self.capture_full(&ctx, true);
                }
                if ui.button("Chụp lại vùng gần nhất").clicked() {
                    self.capture_last_region(&ctx);
                }
                if ui.button("Cửa sổ đang hoạt động").clicked() {
                    self.spawn_capture(
                        &ctx,
                        self.settings.delay_seconds,
                        "Cửa sổ đang hoạt động",
                        capture::capture_focused_window,
                    );
                }
                ui.separator();
                ui.label("Độ trễ:");
                if ui
                    .add(
                        egui::Slider::new(&mut self.settings.delay_seconds, 0..=10)
                            .suffix(" giây"),
                    )
                    .changed()
                {
                    let _ = self.settings.save();
                }
                if ui
                    .checkbox(
                        &mut self.settings.hide_app_before_capture,
                        "Ẩn ứng dụng khi chụp",
                    )
                    .changed()
                {
                    let _ = self.settings.save();
                }
            });
        });

        ui.add_space(12.0);
        if let Some(saved_path) = self.last_recorded_video.clone() {
            ant_card(ui, &tokens, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ant_tag(ui, "Đã lưu video", tokens.success, tokens.success_bg);
                    ui.label(
                        RichText::new(saved_path.display().to_string())
                            .small()
                            .color(tokens.text_secondary),
                    );
                    if ui.button("Mở video").clicked() {
                        let _ = open::that(&saved_path);
                    }
                    if ui.button("Mở thư mục").clicked()
                        && let Some(parent) = saved_path.parent()
                    {
                        let _ = open::that(parent);
                    }
                    if ui.button("Đóng").clicked() {
                        self.last_recorded_video = None;
                    }
                });
            });
            ui.add_space(10.0);
        }

        ant_card(ui, &tokens, |ui| {
            self.video_output_dir_row(ui);
        });
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            ant_card(&mut cols[0], &tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Màn hình hiển thị").size(15.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Làm mới").clicked() {
                            self.refresh_sources();
                        }
                    });
                });
                ui.add_space(6.0);
                let monitors = self.monitors.clone();
                for m in monitors {
                    let selected = self.selected_monitor == m.index;
                    let label = format!(
                        "{}  ({}×{} · {}Hz · x{}){}",
                        m.name,
                        m.width,
                        m.height,
                        m.frequency.round() as i32,
                        m.scale,
                        if m.primary { " [Chính]" } else { "" }
                    );
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_monitor = m.index;
                    }
                }
            });

            ant_card(&mut cols[1], &tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cửa sổ & Trình duyệt").size(15.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Làm mới").clicked() {
                            self.refresh_sources();
                        }
                        ui.checkbox(&mut self.browser_only, "Chỉ trình duyệt");
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.window_search)
                        .hint_text("Tìm kiếm tên ứng dụng hoặc tiêu đề cửa sổ…")
                        .desired_width(ui.available_width()),
                );
                ui.add_space(6.0);
                let windows = self.windows.clone();
                egui::ScrollArea::vertical()
                    .id_salt("windows")
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for (pos, w) in windows.iter().enumerate() {
                            if self.browser_only && !w.is_browser {
                                continue;
                            }
                            if !self.window_search.is_empty()
                                && !format!("{} {}", w.app_name, w.title)
                                    .to_lowercase()
                                    .contains(&self.window_search.to_lowercase())
                            {
                                continue;
                            }
                            let prefix = if w.is_browser { "[Web]" } else { "[App]" };
                            let label = format!(
                                "{prefix} {} — {} ({}×{}){}",
                                w.app_name,
                                w.title,
                                w.width,
                                w.height,
                                if w.minimized { " (Thu nhỏ)" } else { "" }
                            );
                            if ui
                                .selectable_label(self.selected_window == Some(pos), label)
                                .clicked()
                            {
                                self.selected_window = Some(pos);
                            }
                        }
                    });
                ui.add_space(8.0);
                if ant_primary_button(
                    ui,
                    &tokens,
                    "Chụp cửa sổ đã chọn",
                    Vec2::new(ui.available_width(), 36.0),
                )
                .clicked()
                {
                    self.capture_selected_window(&ctx);
                }
            });
        });
    }

    fn video_output_dir_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Thư mục lưu video:");
            let mut path = self
                .settings
                .video_output_dir
                .to_string_lossy()
                .to_string();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut path)
                    .desired_width((ui.available_width() - 220.0).max(180.0)),
            );
            if resp.changed() {
                self.settings.video_output_dir = PathBuf::from(&path);
                self.history_loaded = false;
            }
            if resp.lost_focus() {
                let _ = self.settings.save();
            }
            if ui.button("Chọn thư mục…").clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.settings.video_output_dir = dir;
                let _ = self.settings.save();
                self.history_loaded = false;
                self.set_status(format!(
                    "Đã đổi thư mục lưu video: {}",
                    self.settings.video_output_dir.display()
                ));
            }
            if ui.button("Mở thư mục").clicked() {
                let target = if self.settings.video_output_dir.as_os_str().is_empty() {
                    self.settings.output_dir.clone()
                } else {
                    self.settings.video_output_dir.clone()
                };
                let _ = std::fs::create_dir_all(&target);
                let _ = open::that(&target);
            }
        });
    }

    fn record_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();

        ui.heading("Quay video màn hình");
        ui.label(
            RichText::new("Hỗ trợ MP4 H.264, WebM VP9, GIF chất lượng cao; tạm dừng, vòng sáng con trỏ, âm thanh & webcam.")
                .color(tokens.text_secondary),
        );
        ui.add_space(12.0);

        if self.starting_record {
            ant_card(ui, &tokens, |ui| {
                ui.label(
                    RichText::new("Đang khởi động bộ quay video, vui lòng chờ trong giây lát…")
                        .size(16.0)
                        .strong(),
                );
            });
            return;
        }

        if self.stopping_record {
            ant_card(ui, &tokens, |ui| {
                ui.label(
                    RichText::new("Đang hoàn tất file video, vui lòng chờ trong giây lát…")
                        .size(16.0)
                        .strong(),
                );
            });
            return;
        }

        if let Some(rec) = &self.recorder
            && let Ok(guard) = rec.stats.try_lock()
        {
            self.last_record_stats = guard.clone();
        }
        let rec_info = self.recorder.as_ref().map(|rec| {
            (
                rec.is_paused(),
                rec.elapsed(),
                rec.output.clone(),
                self.last_record_stats.clone(),
                rec.supports_pause(),
                rec.has_webcam,
                rec.is_laser_enabled(),
            )
        });
        if let Some((is_paused, elapsed, output, stats, can_pause, has_webcam, laser_on)) = rec_info
        {
            ant_card(ui, &tokens, |ui| {
                ui.horizontal(|ui| {
                    ant_tag(
                        ui,
                        if is_paused { "TẠM DỪNG" } else { "REC ĐANG QUAY" },
                        tokens.error,
                        tokens.error_bg,
                    );
                    ui.label(
                        RichText::new(format!(
                            "{:02}:{:02}",
                            elapsed.as_secs() / 60,
                            elapsed.as_secs() % 60
                        ))
                        .size(22.0)
                        .strong(),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{}×{} · {} khung hình · {} bỏ qua",
                            stats.width, stats.height, stats.frames, stats.dropped
                        ))
                        .color(tokens.text_secondary),
                    );
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Đích: {}", output.display()))
                        .small()
                        .color(tokens.text_tertiary),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let pause_label = if is_paused {
                        "Tiếp tục quay"
                    } else {
                        "Tạm dừng"
                    };
                    let pause_resp = ui
                        .add_enabled(can_pause, egui::Button::new(pause_label))
                        .on_disabled_hover_text(
                            "Không hỗ trợ tạm dừng khi đang quay kèm âm thanh hoặc webcam (tránh lệch tiếng/hình)",
                        );
                    if pause_resp.clicked()
                        && let Some(r) = &mut self.recorder
                    {
                        r.toggle_pause();
                        self.platform.set_recording_state(true, r.is_paused());
                    }
                    if ant_danger_button(ui, &tokens, "Dừng & Lưu video", Vec2::new(160.0, 34.0))
                        .clicked()
                    {
                        self.stop_recording(&ctx);
                    }
                    if ui.button("Chụp ảnh khi đang quay").clicked() {
                        self.capture_snapshot_while_recording(&ctx);
                    }
                    if ant_segmented_tab(ui, &tokens, laser_on, "Bút laser")
                        .on_hover_text("Bật/tắt vệt bút laser theo con trỏ chuột khi quay")
                        .clicked()
                        && let Some(r) = &self.recorder
                    {
                        r.toggle_laser();
                    }
                    if has_webcam
                        && ant_segmented_tab(
                            ui,
                            &tokens,
                            self.webcam_bubble_float,
                            "Bong bóng Cam",
                        )
                        .on_hover_text("Hiện/ẩn bong bóng Webcam trực tiếp")
                        .clicked()
                    {
                        self.webcam_bubble_float = !self.webcam_bubble_float;
                    }
                });
            });
            return;
        }

        if let Some((deadline, _)) = &self.pending_record {
            let remain = deadline.saturating_duration_since(Instant::now()).as_secs() + 1;
            ant_card(ui, &tokens, |ui| {
                ui.label(
                    RichText::new(format!("Bắt đầu quay sau {remain} giây…"))
                        .size(26.0)
                        .strong()
                        .color(tokens.primary),
                );
                ui.add_space(8.0);
                if ui.button("Hủy đếm ngược").clicked() {
                    self.pending_record = None;
                    self.set_status("Đã hủy quay video");
                }
            });
            return;
        }

        if let Some(saved_path) = self.last_recorded_video.clone() {
            ant_card(ui, &tokens, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ant_tag(ui, "Đã lưu video", tokens.success, tokens.success_bg);
                    ui.label(
                        RichText::new(saved_path.display().to_string())
                            .small()
                            .color(tokens.text_secondary),
                    );
                    if ui.button("Mở video").clicked() {
                        let _ = open::that(&saved_path);
                    }
                    if ui.button("Mở thư mục").clicked()
                        && let Some(parent) = saved_path.parent()
                    {
                        let _ = open::that(parent);
                    }
                    if ui.button("Đóng").clicked() {
                        self.last_recorded_video = None;
                    }
                });
            });
            ui.add_space(10.0);
        }

        ant_card(ui, &tokens, |ui| {
            self.video_output_dir_row(ui);
        });
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            ant_card(&mut cols[0], &tokens, |ui| {
                ui.label(RichText::new("1. Nguồn quay").size(15.0).strong());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (src, label) in [
                        (RecordSource::FullScreen, "Toàn màn hình"),
                        (RecordSource::Region, "Vùng chọn"),
                        (RecordSource::Window, "Cửa sổ / Web"),
                        (RecordSource::WebcamOnly, "Chỉ Webcam"),
                    ] {
                        if ant_segmented_tab(ui, &tokens, self.record_source == src, label).clicked()
                        {
                            self.record_source = src;
                        }
                    }
                });
                if self.record_source == RecordSource::Window {
                    ui.add_space(8.0);
                    if ui.button("Làm mới danh sách cửa sổ").clicked() {
                        self.refresh_sources();
                    }
                    ui.add_space(4.0);
                    let windows = self.windows.clone();
                    egui::ScrollArea::vertical()
                        .id_salt("record-windows")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for (pos, w) in windows.iter().enumerate() {
                                if w.minimized {
                                    continue;
                                }
                                if ui
                                    .selectable_label(
                                        self.selected_window == Some(pos),
                                        format!("{} — {} ({}×{})", w.app_name, w.title, w.width, w.height),
                                    )
                                    .clicked()
                                {
                                    self.selected_window = Some(pos);
                                }
                            }
                        });
                }
                ui.add_space(10.0);
                if self.ffmpeg_checking {
                    ant_alert(
                        ui,
                        "Đang kiểm tra FFmpeg…",
                        tokens.primary,
                        tokens.primary_bg,
                    );
                } else if let Some(v) = &self.cached_ffmpeg_version {
                    ant_alert(
                        ui,
                        &format!("FFmpeg sẵn sàng: {v}"),
                        tokens.success,
                        tokens.success_bg,
                    );
                } else {
                    ant_alert(
                        ui,
                        "Chưa tìm thấy FFmpeg. Đặt ffmpeg.exe cạnh ứng dụng hoặc bấm tải tự động bên dưới.",
                        tokens.warning,
                        tokens.warning_bg,
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.ffmpeg_downloading,
                                egui::Button::new(if self.ffmpeg_downloading {
                                    "Đang tải FFmpeg tự động…"
                                } else {
                                    "Tự tải FFmpeg (1-click)"
                                }),
                            )
                            .clicked()
                        {
                            self.start_download_ffmpeg(&ctx);
                        }
                        if ui.button("Kiểm tra lại").clicked() {
                            self.refresh_ffmpeg_version(&ctx);
                        }
                    });
                }
                if let Some(tex) = &self.webcam_preview_tex {
                    ui.add_space(10.0);
                    ui.label(RichText::new("Xem trước Webcam trực tiếp").small().strong());
                    ui.add_space(4.0);
                    ui.image((tex.id(), Vec2::splat(170.0)));
                }
            });

            ant_card(&mut cols[1], &tokens, |ui| {
                ui.label(RichText::new("2. Thông số & Thiết bị").size(15.0).strong());
                ui.add_space(6.0);
                egui::Grid::new("rec-params")
                    .num_columns(2)
                    .spacing(Vec2::new(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.label("Định dạng:");
                        egui::ComboBox::from_id_salt("video-format")
                            .selected_text(self.settings.video_format.label())
                            .show_ui(ui, |ui| {
                                for f in [VideoFormat::Mp4, VideoFormat::WebM, VideoFormat::Gif] {
                                    ui.selectable_value(&mut self.settings.video_format, f, f.label());
                                }
                            });
                        ui.end_row();

                        ui.label("Chất lượng:");
                        egui::ComboBox::from_id_salt("video-quality")
                            .selected_text(self.settings.video_quality.label())
                            .show_ui(ui, |ui| {
                                for quality in VideoQuality::ALL {
                                    ui.selectable_value(
                                        &mut self.settings.video_quality,
                                        quality,
                                        quality.label(),
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label("Tốc độ khung (FPS):");
                        ui.horizontal(|ui| {
                            for fps in [15, 24, 30, 60] {
                                if ant_segmented_tab(
                                    ui,
                                    &tokens,
                                    self.settings.video_fps == fps,
                                    &format!("{fps}"),
                                )
                                .clicked()
                                {
                                    self.settings.video_fps = fps;
                                }
                            }
                        });
                        ui.end_row();

                        ui.label("Bitrate:");
                        ui.add(
                            egui::Slider::new(&mut self.settings.video_bitrate_kbps, 1000..=80000)
                                .suffix(" kbps"),
                        );
                        ui.end_row();

                        ui.label("Đếm ngược:");
                        ui.add(
                            egui::Slider::new(&mut self.settings.countdown_seconds, 0..=10)
                                .suffix(" giây"),
                        );
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings.cursor_highlight, "Vòng sáng con trỏ");
                    ui.checkbox(&mut self.settings.click_ripple, "Sóng click chuột");
                    ui.checkbox(&mut self.settings.keystroke_hud, "Hiện phím tắt (HUD)");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut self.settings.auto_zoom,
                        "Auto-Zoom theo click (Screen Studio)",
                    );
                    ui.checkbox(
                        &mut self.settings.video_frame_enabled,
                        "Khung màu Studio cho video",
                    );
                });
                ui.checkbox(
                    &mut self.auto_collapse_on_record,
                    "Hiện thanh điều khiển nổi phía trên khi quay (ẩn khỏi video)",
                )
                .on_hover_text(
                    "Thu gọn cửa sổ chính và hiển thị thanh trạng thái nổi kéo tự do ở đỉnh màn hình, hoàn toàn trong suốt khỏi video quay.",
                );
                if self.settings.video_format == VideoFormat::Mp4 {
                    ui.checkbox(
                        &mut self.settings.use_hw_encoder,
                        "Tăng tốc phần cứng GPU (NVENC / QSV / AMF nếu có)",
                    );
                }

                if self.settings.video_format != VideoFormat::Gif {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.settings.audio_enabled, "Thu âm thanh");
                        if ui
                            .checkbox(&mut self.settings.webcam_enabled, "Webcam góc màn hình")
                            .changed()
                            && !self.settings.webcam_enabled
                            && self.record_source != RecordSource::WebcamOnly
                            && self.webcam_preview.is_some()
                        {
                            self.stop_webcam_preview();
                        }
                        if ui.button("Quét thiết bị").clicked() {
                            let tx = self.tx.clone();
                            let path = self.settings.ffmpeg_path.clone();
                            let ctx2 = ctx.clone();
                            std::thread::spawn(move || {
                                match recorder::list_dshow_devices(&path) {
                                    Ok((v, a)) => {
                                        let _ = tx.send(AppEvent::Devices(v, a));
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(format!("{e:#}")));
                                    }
                                }
                                ctx2.request_repaint();
                            });
                        }
                    });
                    if self.settings.audio_enabled {
                        ui.horizontal(|ui| {
                            ui.label("Audio 1:");
                            egui::ComboBox::from_id_salt("audio-device")
                                .selected_text(if self.settings.audio_device.is_empty() {
                                    "Chưa chọn".into()
                                } else {
                                    self.settings.audio_device.clone()
                                })
                                .show_ui(ui, |ui| {
                                    for d in self.audio_devices.clone() {
                                        ui.selectable_value(
                                            &mut self.settings.audio_device,
                                            d.clone(),
                                            d,
                                        );
                                    }
                                });
                            ui.text_edit_singleline(&mut self.settings.audio_device);
                        });
                        ui.checkbox(
                            &mut self.settings.audio_2_enabled,
                            "Trộn thêm kênh âm thanh 2 (Mic + Hệ thống)",
                        );
                        if self.settings.audio_2_enabled {
                            ui.horizontal(|ui| {
                                ui.label("Audio 2:");
                                egui::ComboBox::from_id_salt("audio-device-2")
                                    .selected_text(if self.settings.audio_device_2.is_empty() {
                                        "Chưa chọn".into()
                                    } else {
                                        self.settings.audio_device_2.clone()
                                    })
                                    .show_ui(ui, |ui| {
                                        for d in self.audio_devices.clone() {
                                            ui.selectable_value(
                                                &mut self.settings.audio_device_2,
                                                d.clone(),
                                                d,
                                            );
                                        }
                                    });
                                ui.text_edit_singleline(&mut self.settings.audio_device_2);
                            });
                        }
                    }
                    if self.settings.webcam_enabled || self.record_source == RecordSource::WebcamOnly
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Webcam:");
                            let prev_webcam = self.settings.webcam_device.clone();
                            egui::ComboBox::from_id_salt("webcam-device")
                                .selected_text(if self.settings.webcam_device.is_empty() {
                                    "Chưa chọn".into()
                                } else {
                                    self.settings.webcam_device.clone()
                                })
                                .show_ui(ui, |ui| {
                                    for d in self.video_devices.clone() {
                                        ui.selectable_value(
                                            &mut self.settings.webcam_device,
                                            d.clone(),
                                            d,
                                        );
                                    }
                                });
                            if self.settings.webcam_device != prev_webcam {
                                let _ = self.settings.save();
                                if self.webcam_preview.is_some() {
                                    self.stop_webcam_preview();
                                }
                            }
                            for (label, px) in [("S", 200u32), ("M", 280), ("L", 380)] {
                                if ant_segmented_tab(
                                    ui,
                                    &tokens,
                                    self.settings.webcam_width == px,
                                    label,
                                )
                                .clicked()
                                {
                                    self.settings.webcam_width = px;
                                }
                            }
                            ui.add(
                                egui::Slider::new(&mut self.settings.webcam_width, 160..=640)
                                    .suffix(" px"),
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            if self.record_source != RecordSource::WebcamOnly {
                                ui.label("Vị trí:");
                                egui::ComboBox::from_id_salt("webcam-pos")
                                    .selected_text(self.settings.webcam_position.label())
                                    .show_ui(ui, |ui| {
                                        for pos in WebcamPosition::ALL {
                                            ui.selectable_value(
                                                &mut self.settings.webcam_position,
                                                pos,
                                                pos.label(),
                                            );
                                        }
                                    });
                            }
                            ui.checkbox(&mut self.settings.webcam_mirror, "Lật gương");
                            ui.checkbox(&mut self.settings.webcam_round, "Bo tròn");
                            ui.checkbox(&mut self.settings.webcam_border, "Viền sáng");
                        });
                        ui.horizontal_wrapped(|ui| {
                            let preview_label = if self.webcam_preview.is_some() {
                                "Tắt xem trước Webcam"
                            } else {
                                "Bật xem trước Webcam"
                            };
                            if ui.button(preview_label).clicked() {
                                self.toggle_webcam_preview(&ctx);
                            }
                            if self.webcam_preview.is_some() {
                                ui.checkbox(
                                    &mut self.webcam_bubble_float,
                                    "Mở bong bóng nổi trên màn hình",
                                );
                            }
                        });
                    }
                }
            });
        });

        ui.add_space(14.0);
        if ant_danger_button(
            ui,
            &tokens,
            "REC  BẮT ĐẦU QUAY VIDEO",
            Vec2::new(ui.available_width(), 44.0),
        )
        .clicked()
        {
            let _ = self.settings.save();
            self.start_record_source(&ctx);
        }
    }

    fn history_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();

        let has_separate_video_dir = !self.settings.video_output_dir.as_os_str().is_empty()
            && self.settings.video_output_dir != self.settings.output_dir;

        ui.horizontal(|ui| {
            ui.heading("Thư viện lưu trữ");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_separate_video_dir && ui.button("Mở thư mục video").clicked() {
                    let _ = std::fs::create_dir_all(&self.settings.video_output_dir);
                    let _ = open::that(&self.settings.video_output_dir);
                }
                if ui.button("Mở thư mục ảnh").clicked() {
                    let _ = std::fs::create_dir_all(&self.settings.output_dir);
                    let _ = open::that(&self.settings.output_dir);
                }
                if ui.button("Làm mới").clicked() {
                    self.history_loaded = false;
                }
            });
        });
        let dirs_label = if has_separate_video_dir {
            format!(
                "Ảnh: {}   |   Video: {}",
                self.settings.output_dir.display(),
                self.settings.video_output_dir.display()
            )
        } else {
            self.settings.output_dir.display().to_string()
        };
        ui.label(RichText::new(dirs_label).small().color(tokens.text_tertiary));
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            for (filter, label) in [
                (HistoryFilter::All, "Tất cả"),
                (HistoryFilter::Images, "Ảnh chụp"),
                (HistoryFilter::Videos, "Video"),
            ] {
                if ant_segmented_tab(ui, &tokens, self.history_filter == filter, label).clicked() {
                    self.history_filter = filter;
                }
            }
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.history_search)
                    .hint_text("Tìm theo tên file…")
                    .desired_width(240.0),
            );
        });
        ui.add_space(10.0);

        if let Some(target_path) = self.trim_target.clone() {
            ant_card(ui, &tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Hậu kỳ nhanh: Cắt video & Xuất GIF").size(15.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Đóng").clicked() {
                            self.trim_target = None;
                        }
                    });
                });
                ui.label(
                    RichText::new(target_path.display().to_string())
                        .small()
                        .color(tokens.text_tertiary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Từ (giây):");
                    ui.add(
                        egui::DragValue::new(&mut self.trim_start)
                            .speed(0.5)
                            .range(0.0..=36000.0)
                            .suffix("s"),
                    );
                    ui.label("Đến (giây):");
                    ui.add(
                        egui::DragValue::new(&mut self.trim_end)
                            .speed(0.5)
                            .range(0.5..=36000.0)
                            .suffix("s"),
                    );
                    ui.label("GIF FPS:");
                    ui.add(
                        egui::DragValue::new(&mut self.trim_gif_fps)
                            .range(5..=24)
                            .suffix(" fps"),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.video_tool_busy,
                            egui::Button::new("Cắt nhanh (Lossless)"),
                        )
                        .clicked()
                    {
                        let ext = target_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("mp4");
                        let out = self.settings.video_output_path("trim", ext);
                        let ffmpeg = self.settings.ffmpeg_path.clone();
                        let s = self.trim_start;
                        let e = self.trim_end;
                        let tx = self.tx.clone();
                        let ctx2 = ctx.clone();
                        let inp = target_path.clone();
                        self.video_tool_busy = true;
                        self.set_status("Đang cắt video bằng FFmpeg…");
                        std::thread::spawn(move || {
                            let res = recorder::trim_video(&ffmpeg, &inp, &out, s, e)
                                .map_err(|err| format!("{err:#}"));
                            let _ = tx.send(AppEvent::VideoToolDone(res));
                            ctx2.request_repaint();
                        });
                    }
                    if ui
                        .add_enabled(
                            !self.video_tool_busy,
                            egui::Button::new("Xuất GIF (từ đoạn chọn)"),
                        )
                        .clicked()
                    {
                        let out = self.settings.video_output_path("clip", "gif");
                        let ffmpeg = self.settings.ffmpeg_path.clone();
                        let s = Some(self.trim_start);
                        let e = if self.trim_end > self.trim_start {
                            Some(self.trim_end)
                        } else {
                            None
                        };
                        let fps = self.trim_gif_fps;
                        let tx = self.tx.clone();
                        let ctx2 = ctx.clone();
                        let inp = target_path.clone();
                        self.video_tool_busy = true;
                        self.set_status("Đang chuyển video sang GIF…");
                        std::thread::spawn(move || {
                            let res = recorder::convert_video_to_gif(&ffmpeg, &inp, &out, s, e, fps)
                                .map_err(|err| format!("{err:#}"));
                            let _ = tx.send(AppEvent::VideoToolDone(res));
                            ctx2.request_repaint();
                        });
                    }
                });
            });
            ui.add_space(10.0);
        }

        if !self.history_loaded {
            let mut combined = tools::scan_history(&self.settings.output_dir, 120);
            if !self.settings.video_output_dir.as_os_str().is_empty()
                && self.settings.video_output_dir != self.settings.output_dir
            {
                combined.extend(tools::scan_history(&self.settings.video_output_dir, 120));
            }
            let mut seen = HashSet::new();
            combined.retain(|item| {
                let key = item
                    .path
                    .canonicalize()
                    .unwrap_or_else(|_| item.path.clone());
                seen.insert(key)
            });
            combined.sort_by_key(|i| std::cmp::Reverse(i.modified));
            combined.truncate(120);
            self.history = combined;
            let valid_paths: HashSet<PathBuf> =
                self.history.iter().map(|i| i.path.clone()).collect();
            self.history_textures
                .retain(|p, _| valid_paths.contains(p));
            self.thumbnail_loading
                .retain(|p| valid_paths.contains(p));
            self.history_loaded = true;
        }
        let filtered: Vec<_> = self
            .history
            .iter()
            .filter(|item| match self.history_filter {
                HistoryFilter::All => true,
                HistoryFilter::Images => !item.is_video,
                HistoryFilter::Videos => item.is_video,
            })
            .filter(|item| {
                self.history_search.is_empty()
                    || item
                        .name
                        .to_lowercase()
                        .contains(&self.history_search.to_lowercase())
            })
            .cloned()
            .collect();

        if filtered.is_empty() {
            ant_card(ui, &tokens, |ui| {
                ui.label(
                    RichText::new("Chưa có tệp nào phù hợp trong thư mục lưu.")
                        .color(tokens.text_secondary),
                );
            });
            return;
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for item in filtered {
                    ant_card(ui, &tokens, |ui| {
                        ui.set_width(226.0);
                        if item.is_video {
                            egui::Frame::default()
                                .fill(tokens.bg_subtle)
                                .corner_radius(CornerRadius::same(6))
                                .show(ui, |ui| {
                                    ui.set_min_size(Vec2::new(210.0, 126.0));
                                    ui.centered_and_justified(|ui| {
                                        ant_tag(ui, "VIDEO", tokens.primary, tokens.primary_bg);
                                    });
                                });
                        } else if let Some(texture) = self.history_textures.get(&item.path).cloned() {
                            let size = texture.resolution_vec2();
                            let scale = (210.0 / size.x).min(126.0 / size.y).min(1.0);
                            ui.image((texture.id(), size * scale));
                        } else {
                            if !self.thumbnail_loading.contains(&item.path)
                                && self.thumbnail_loading.len() < 4
                            {
                                self.thumbnail_loading.insert(item.path.clone());
                                let tx = self.tx.clone();
                                let ctx2 = ctx.clone();
                                let p = item.path.clone();
                                std::thread::spawn(move || {
                                    let img = tools::load_thumbnail(&p, 360)
                                        .unwrap_or_else(|| RgbaImage::new(2, 2));
                                    let _ = tx.send(AppEvent::ThumbnailReady(p, img));
                                    ctx2.request_repaint();
                                });
                            }
                            egui::Frame::default()
                                .fill(tokens.bg_subtle)
                                .corner_radius(CornerRadius::same(6))
                                .show(ui, |ui| {
                                    ui.set_min_size(Vec2::new(210.0, 126.0));
                                    ui.centered_and_justified(|ui| {
                                        ui.label(
                                            RichText::new("Đang tải…")
                                                .small()
                                                .color(tokens.text_tertiary),
                                        );
                                    });
                                });
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new(&item.name).small().strong());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tools::human_size(item.size))
                                    .small()
                                    .color(tokens.text_tertiary),
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if !item.is_video && ui.button("Sửa").clicked() {
                                match image::open(&item.path) {
                                    Ok(img) => {
                                        self.current_image = Some(img.to_rgba8());
                                        self.current_source = item.name.clone();
                                        self.annotations.clear();
                                        self.redo_annotations.clear();
                                        self.image_undo.clear();
                                        self.selected_ann = None;
                                        self.annotations_dirty = true;
                                        self.adjustments_dirty = true;
                                        self.preview_dirty = true;
                                        self.page = Page::Editor;
                                    }
                                    Err(e) => self.set_error(format!("Không mở được ảnh: {e}")),
                                }
                            }
                            if !item.is_video && ui.button("Sao chép").clicked() {
                                match image::open(&item.path) {
                                    Ok(img) => match tools::copy_image_to_clipboard(&img.to_rgba8())
                                    {
                                        Ok(()) => {
                                            self.set_status(format!("Đã sao chép {}", item.name));
                                        }
                                        Err(e) => self.set_error(format!("Clipboard lỗi: {e:#}")),
                                    },
                                    Err(e) => self.set_error(format!("Không mở được ảnh: {e}")),
                                }
                            }
                            if !item.is_video && ui.button("Ghim").clicked() {
                                match image::open(&item.path) {
                                    Ok(img) => self.add_pin(&ctx, img.to_rgba8()),
                                    Err(e) => self.set_error(format!("Không mở được ảnh: {e}")),
                                }
                            }
                            if item.is_video && ui.button("Cắt / GIF").clicked() {
                                self.trim_target = Some(item.path.clone());
                                self.trim_start = 0.0;
                                self.trim_end = 10.0;
                            }
                            if ui.button("Mở").clicked() {
                                let _ = open::that(&item.path);
                            }
                            if ui.button("Thư mục").clicked() {
                                tools::reveal_in_explorer(&item.path);
                            }
                            if ui.button("Xóa").clicked() {
                                match tools::move_to_trash(&item.path) {
                                    Ok(()) => {
                                        self.history_textures.remove(&item.path);
                                        self.history_loaded = false;
                                        self.set_status(format!(
                                            "Đã chuyển vào Thùng rác: {}",
                                            item.name
                                        ));
                                    }
                                    Err(e) => self.set_error(format!("Xóa lỗi: {e:#}")),
                                }
                            }
                        });
                    });
                }
            });
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let tokens = self.tokens();
        ui.heading("Cài đặt hệ thống");
        ui.label(
            RichText::new("Tùy chỉnh thư mục lưu trữ, định dạng xuất, giao diện Ant Design và phím tắt.")
                .color(tokens.text_secondary),
        );
        ui.add_space(12.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            ant_card(ui, &tokens, |ui| {
                ui.label(RichText::new("Lưu trữ & Xuất file").size(15.0).strong());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Thư mục lưu ảnh:");
                    let mut path = self.settings.output_dir.to_string_lossy().to_string();
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut path)
                            .desired_width((ui.available_width() - 220.0).max(180.0)),
                    );
                    if resp.changed() {
                        self.settings.output_dir = PathBuf::from(&path);
                        self.history_loaded = false;
                    }
                    if resp.lost_focus() {
                        let _ = self.settings.save();
                    }
                    if ui.button("Chọn thư mục…").clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        self.settings.output_dir = dir;
                        let _ = self.settings.save();
                        self.history_loaded = false;
                    }
                    if ui.button("Mở thư mục").clicked() {
                        let _ = std::fs::create_dir_all(&self.settings.output_dir);
                        let _ = open::that(&self.settings.output_dir);
                    }
                });
                self.video_output_dir_row(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Định dạng ảnh:");
                    egui::ComboBox::from_id_salt("image-format")
                        .selected_text(self.settings.image_format.label())
                        .show_ui(ui, |ui| {
                            for f in [
                                ImageFormat::Png,
                                ImageFormat::Jpeg,
                                ImageFormat::WebP,
                                ImageFormat::Bmp,
                            ] {
                                ui.selectable_value(&mut self.settings.image_format, f, f.label());
                            }
                        });
                    ui.label("Chất lượng JPEG:");
                    ui.add(
                        egui::Slider::new(&mut self.settings.jpeg_quality, 40..=100).suffix("%"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Mẫu tên file:");
                    ui.text_edit_singleline(&mut self.settings.filename_pattern);
                    ui.label(
                        RichText::new("Biến: {date} {time} {kind}")
                            .small()
                            .color(tokens.text_tertiary),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut self.settings.copy_after_capture,
                        "Tự sao chép clipboard sau khi chụp",
                    );
                    ui.checkbox(&mut self.settings.save_after_capture, "Tự lưu file sau khi chụp");
                    ui.checkbox(
                        &mut self.settings.open_editor_after_capture,
                        "Mở trình sửa sau khi chụp",
                    );
                });
            });

            ui.add_space(10.0);
            ant_card(ui, &tokens, |ui| {
                ui.label(
                    RichText::new("Giao diện Ant Design & Khung ảnh mặc định")
                        .size(15.0)
                        .strong(),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Chế độ hiển thị:");
                    if ant_segmented_tab(ui, &tokens, !self.settings.dark_mode, "Sáng (Light)")
                        .clicked()
                    {
                        self.settings.dark_mode = false;
                    }
                    if ant_segmented_tab(ui, &tokens, self.settings.dark_mode, "Tối (Dark)")
                        .clicked()
                    {
                        self.settings.dark_mode = true;
                    }
                    ui.separator();
                    ui.label("Màu nhấn:");
                    ui.color_edit_button_srgb(&mut self.settings.accent);
                });
                ui.horizontal_wrapped(|ui| {
                    for (name, c1, c2) in [
                        ("Ant Blue", [22, 119, 255], [114, 46, 209]),
                        ("PhuDong Cam", [250, 140, 22], [124, 58, 237]),
                        ("Emerald", [16, 185, 129], [14, 165, 233]),
                        ("Hồng Neon", [235, 47, 150], [114, 46, 209]),
                        ("Đen trắng", [38, 38, 38], [140, 140, 140]),
                    ] {
                        if ui.button(name).clicked() {
                            self.settings.accent = c1;
                            self.settings.frame_color = c1;
                            self.settings.frame_color_2 = c2;
                            self.preview_dirty = true;
                        }
                    }
                });
                ui.separator();
                self.frame_controls(ui, &tokens, "settings");
                ui.horizontal(|ui| {
                    ui.label("Chữ ký / Watermark:");
                    ui.text_edit_singleline(&mut self.settings.watermark);
                });
            });

            ui.add_space(10.0);
            ant_card(ui, &tokens, |ui| {
                ui.label(RichText::new("Hệ thống & Phím tắt").size(15.0).strong());
                ui.add_space(6.0);
                egui::Grid::new("hotkey-settings")
                    .num_columns(2)
                    .spacing(Vec2::new(12.0, 6.0))
                    .show(ui, |ui| {
                        ui.label("Chụp vùng tùy chọn:");
                        ui.text_edit_singleline(&mut self.settings.hotkey_region);
                        ui.end_row();

                        ui.label("Chụp toàn màn hình:");
                        ui.text_edit_singleline(&mut self.settings.hotkey_full);
                        ui.end_row();

                        ui.label("Chụp cửa sổ:");
                        ui.text_edit_singleline(&mut self.settings.hotkey_window);
                        ui.end_row();

                        ui.label("Bắt đầu / Dừng quay:");
                        ui.text_edit_singleline(&mut self.settings.hotkey_record);
                        ui.end_row();

                        ui.label("Tạm dừng / Tiếp tục quay:");
                        ui.text_edit_singleline(&mut self.settings.hotkey_pause);
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Áp dụng phím tắt").clicked() {
                        let bindings = hotkey_bindings_from_settings(&self.settings);
                        self.platform.rebind(&bindings);
                        match self.settings.save() {
                            Ok(()) => {
                                if self.platform.status.is_empty() {
                                    self.set_status("Đã áp dụng & lưu phím tắt mới");
                                } else {
                                    self.set_status(self.platform.status.clone());
                                }
                            }
                            Err(e) => self.set_error(format!("Lưu phím tắt lỗi: {e:#}")),
                        }
                    }
                    ui.label(
                        RichText::new("Ví dụ: PrintScreen, Ctrl+Shift+A, Alt+F10, F9")
                            .small()
                            .color(tokens.text_tertiary),
                    );
                });
                ui.add_space(6.0);
                let mut autostart = self.settings.autostart;
                if ui.checkbox(&mut autostart, "Khởi động cùng Windows").changed() {
                    match crate::platform::set_autostart(autostart) {
                        Ok(()) => self.settings.autostart = autostart,
                        Err(e) => self.set_error(format!("Không đổi được autostart: {e:#}")),
                    }
                }
                ui.checkbox(
                    &mut self.settings.minimize_to_tray,
                    "Đóng cửa sổ thì thu vào khay hệ thống",
                );
                let ctx = ui.ctx().clone();
                ui.horizontal(|ui| {
                    ui.label("Đường dẫn FFmpeg:");
                    let path_resp = ui.text_edit_singleline(&mut self.settings.ffmpeg_path);
                    if path_resp.lost_focus()
                        && self.settings.ffmpeg_path != self.ffmpeg_checked_path
                    {
                        self.refresh_ffmpeg_version(&ctx);
                    }
                    if ui.button("Chọn ffmpeg.exe…").clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .add_filter("FFmpeg", &["exe"])
                            .pick_file()
                    {
                        self.settings.ffmpeg_path = file.to_string_lossy().to_string();
                        self.refresh_ffmpeg_version(&ctx);
                    }
                    if ui
                        .add_enabled(!self.ffmpeg_checking, egui::Button::new("Kiểm tra"))
                        .clicked()
                    {
                        self.refresh_ffmpeg_version(&ctx);
                    }
                });
                if self.ffmpeg_checking {
                    ant_alert(
                        ui,
                        "Đang kiểm tra FFmpeg…",
                        tokens.primary,
                        tokens.primary_bg,
                    );
                } else if let Some(v) = &self.cached_ffmpeg_version {
                    ant_alert(ui, v, tokens.success, tokens.success_bg);
                } else {
                    ant_alert(
                        ui,
                        "Chưa tìm thấy FFmpeg (cần để quay MP4/WebM/GIF)",
                        tokens.warning,
                        tokens.warning_bg,
                    );
                    ui.add_space(4.0);
                    if ui
                        .add_enabled(
                            !self.ffmpeg_downloading,
                            egui::Button::new(if self.ffmpeg_downloading {
                                "Đang tải FFmpeg…"
                            } else {
                                "Tự tải FFmpeg (1-click)"
                            }),
                        )
                        .clicked()
                    {
                        self.start_download_ffmpeg(&ctx);
                    }
                }
            });

            ui.add_space(12.0);
            ant_card(ui, &tokens, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Bản quyền: PhuDong AI - 0766771509")
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ant_primary_button(
                            ui,
                            &tokens,
                            "Ủng hộ nhà phát triển",
                            Vec2::new(172.0, 32.0),
                        )
                        .clicked()
                        {
                            self.show_donate_modal = true;
                        }
                    });
                });
            });

            ui.add_space(12.0);
            if ant_primary_button(ui, &tokens, "Lưu cài đặt", Vec2::new(200.0, 38.0)).clicked() {
                let ctx = ui.ctx().clone();
                if self.settings.ffmpeg_path != self.ffmpeg_checked_path {
                    self.refresh_ffmpeg_version(&ctx);
                }
                let bindings = hotkey_bindings_from_settings(&self.settings);
                self.platform.rebind(&bindings);
                match self.settings.save() {
                    Ok(()) => {
                        if self.platform.status.is_empty() {
                            self.set_status("Đã lưu cài đặt");
                        } else {
                            self.set_status(format!("Đã lưu cài đặt · {}", self.platform.status));
                        }
                    }
                    Err(e) => self.set_error(format!("Lưu cài đặt lỗi: {e:#}")),
                }
                self.preview_dirty = true;
            }
        });
    }
}

impl CaptureApp {
    fn editor_inspector_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (tab, label) in [
                (EditorTab::Annotate, "Chú thích"),
                (EditorTab::Frame, "Khung"),
                (EditorTab::Adjust, "Màu sắc"),
            ] {
                if ant_segmented_tab(ui, &tokens, self.editor_tab == tab, label).clicked() {
                    self.editor_tab = tab;
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("inspector-scroll")
            .show(ui, |ui| match self.editor_tab {
                EditorTab::Annotate => {
                    if let Some(sel_idx) = self.selected_ann
                        && sel_idx < self.annotations.len()
                    {
                        ant_card(ui, &tokens, |ui| {
                            ui.horizontal(|ui| {
                                ant_tag(
                                    ui,
                                    &format!("Đang chọn #{}", sel_idx + 1),
                                    tokens.primary,
                                    tokens.primary_bg,
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Xóa mục này").clicked() {
                                            let removed = self.annotations.remove(sel_idx);
                                            self.redo_annotations.push(removed);
                                            self.selected_ann = None;
                                            self.annotations_dirty = true;
                                            self.preview_dirty = true;
                                        }
                                    },
                                );
                            });
                            if let Some(sel_idx) = self.selected_ann
                                && let Some(ann) = self.annotations.get_mut(sel_idx)
                                && matches!(ann.tool, Tool::Text | Tool::Callout)
                            {
                                ui.add_space(4.0);
                                ui.label("Sửa nội dung chữ (Enter để xuống dòng):");
                                if ui
                                    .add(
                                        egui::TextEdit::multiline(&mut ann.text)
                                            .desired_rows(2)
                                            .desired_width(ui.available_width()),
                                    )
                                    .changed()
                                {
                                    self.annotations_dirty = true;
                                    self.preview_dirty = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                    }
                    ui.label(RichText::new("Thuộc tính nét vẽ").strong());
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Màu:");
                        if ui.color_edit_button_srgb(&mut self.ann_color).changed()
                            && let Some(idx) = self.selected_ann
                            && let Some(ann) = self.annotations.get_mut(idx)
                        {
                            ann.color = self.ann_color;
                            self.annotations_dirty = true;
                            self.preview_dirty = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for c in [
                            [22, 119, 255],
                            [255, 77, 79],
                            [250, 140, 22],
                            [250, 173, 20],
                            [82, 196, 26],
                            [114, 46, 209],
                            [255, 255, 255],
                            [0, 0, 0],
                        ] {
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(4),
                                Color32::from_rgb(c[0], c[1], c[2]),
                            );
                            if self.ann_color == c {
                                ui.painter().rect_stroke(
                                    rect.expand(1.5),
                                    CornerRadius::same(5),
                                    Stroke::new(2.0, tokens.primary),
                                    StrokeKind::Outside,
                                );
                            }
                            if resp.clicked() {
                                self.ann_color = c;
                                if let Some(idx) = self.selected_ann
                                    && let Some(ann) = self.annotations.get_mut(idx)
                                {
                                    ann.color = c;
                                    self.annotations_dirty = true;
                                    self.preview_dirty = true;
                                }
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.label("Độ dày nét:");
                    if ui
                        .add(egui::Slider::new(&mut self.ann_width, 1.0..=24.0).suffix(" px"))
                        .changed()
                        && let Some(idx) = self.selected_ann
                        && let Some(ann) = self.annotations.get_mut(idx)
                    {
                        ann.width = self.ann_width;
                        self.annotations_dirty = true;
                        self.preview_dirty = true;
                    }

                    if matches!(self.tool, Tool::Text | Tool::Callout) {
                        ui.add_space(4.0);
                        ui.label(if self.tool == Tool::Callout {
                            "Nội dung ghi chú (Callout, Enter xuống dòng):"
                        } else {
                            "Nội dung chữ (Enter xuống dòng):"
                        });
                        ui.add(
                            egui::TextEdit::multiline(&mut self.ann_text)
                                .desired_rows(2)
                                .desired_width(ui.available_width()),
                        );
                    }
                    if self.tool == Tool::Step {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(format!("Số bước tiếp theo: {}", self.step_counter));
                            if ui.button("Đặt lại 1").clicked() {
                                self.step_counter = 1;
                            }
                        });
                    }

                    ui.separator();
                    ui.label(RichText::new("Biến đổi ảnh").strong());
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Xoay trái").clicked() {
                            self.transform_image(image::imageops::rotate270);
                        }
                        if ui.button("Xoay phải").clicked() {
                            self.transform_image(image::imageops::rotate90);
                        }
                        if ui.button("Lật ngang").clicked() {
                            self.transform_image(image::imageops::flip_horizontal);
                        }
                        if ui.button("Lật dọc").clicked() {
                            self.transform_image(image::imageops::flip_vertical);
                        }
                    });
                    ui.add_space(4.0);
                    ui.label("Đổi kích thước:");
                    ui.horizontal_wrapped(|ui| {
                        for percent in [25u32, 50, 75, 150, 200] {
                            if ui.button(format!("{percent}%")).clicked() {
                                self.transform_image(move |img| {
                                    image::imageops::resize(
                                        img,
                                        ((img.width() as u64 * percent as u64 / 100) as u32).max(1),
                                        ((img.height() as u64 * percent as u64 / 100) as u32)
                                            .max(1),
                                        image::imageops::FilterType::Lanczos3,
                                    )
                                });
                            }
                        }
                    });

                    ui.separator();
                    ui.label(RichText::new("Công cụ thông minh").strong());
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let ocr_btn = ui.add_enabled(
                            !self.ocr_busy,
                            egui::Button::new(if self.ocr_busy {
                                "Đang nhận dạng…"
                            } else {
                                "OCR chữ"
                            }),
                        );
                        if ocr_btn.clicked()
                            && let Some(img) = self.current_image.clone()
                        {
                            self.ocr_busy = true;
                            self.set_status("Đang chạy Tesseract OCR…");
                            let tx = self.tx.clone();
                            let ctx2 = ctx.clone();
                            std::thread::spawn(move || {
                                let res = tools::ocr_image(&img).map_err(|e| format!("{e:#}"));
                                let _ = tx.send(AppEvent::OcrDone(res));
                                ctx2.request_repaint();
                            });
                        }
                        if ui.button("Quét QR").clicked()
                            && let Some(img) = &self.current_image
                        {
                            let codes = tools::decode_qr(img);
                            self.tool_result = if codes.is_empty() {
                                "Không tìm thấy mã QR trong ảnh".into()
                            } else {
                                codes.join("\n")
                            };
                        }
                    });
                    if !self.tool_result.is_empty() {
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut self.tool_result)
                                .desired_rows(4)
                                .desired_width(ui.available_width()),
                        );
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Sao chép kết quả").clicked() {
                                let _ = tools::copy_text_to_clipboard(&self.tool_result);
                                self.set_status("Đã sao chép kết quả");
                            }
                            let trimmed = self.tool_result.trim();
                            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                                let url = trimmed.lines().next().unwrap_or(trimmed).to_string();
                                if ui.button("Mở liên kết").clicked() {
                                    let _ = open::that(&url);
                                    self.set_status(format!("Đang mở liên kết: {url}"));
                                }
                            }
                        });
                    }
                }
                EditorTab::Frame => {
                    let mut frame_on = self.frame_on_export;
                    if ui.checkbox(&mut frame_on, "Bật khung / nền màu").changed() {
                        if frame_on && self.settings.frame_style == FrameStyle::None {
                            self.set_frame_style(FrameStyle::Solid);
                        } else {
                            self.frame_on_export = frame_on;
                            self.preview_dirty = true;
                        }
                    }
                    if ui.checkbox(&mut self.watermark_on, "Hiển thị Watermark").changed() {
                        self.preview_dirty = true;
                    }
                    ui.separator();
                    self.frame_controls(ui, &tokens, "editor");
                }
                EditorTab::Adjust => {
                    let before = (
                        self.adjustments.brightness,
                        self.adjustments.contrast,
                        self.adjustments.saturation,
                        self.adjustments.blur,
                    );
                    ui.label("Độ sáng:");
                    ui.add(egui::Slider::new(&mut self.adjustments.brightness, -100..=100));
                    ui.label("Tương phản:");
                    ui.add(egui::Slider::new(&mut self.adjustments.contrast, 0.5..=1.8));
                    ui.label("Độ bão hòa:");
                    ui.add(egui::Slider::new(&mut self.adjustments.saturation, 0.0..=2.0));
                    ui.label("Làm mờ:");
                    ui.add(egui::Slider::new(&mut self.adjustments.blur, 0.0..=8.0));
                    let after = (
                        self.adjustments.brightness,
                        self.adjustments.contrast,
                        self.adjustments.saturation,
                        self.adjustments.blur,
                    );
                    if before != after {
                        self.adjustments_dirty = true;
                        self.preview_dirty = true;
                    }
                    ui.add_space(6.0);
                    for (label, flag) in [
                        ("Đen trắng (Grayscale)", &mut self.adjustments.grayscale),
                        ("Cổ điển (Sepia)", &mut self.adjustments.sepia),
                        ("Âm bản (Invert)", &mut self.adjustments.invert),
                        ("Làm nét (Unsharp mask)", &mut self.adjustments.sharpen),
                    ] {
                        if ui.checkbox(flag, label).changed() {
                            self.adjustments_dirty = true;
                            self.preview_dirty = true;
                        }
                    }
                    ui.add_space(8.0);
                    if ui.button("Đặt lại tất cả hiệu ứng").clicked() {
                        self.adjustments = Adjustments::default();
                        self.adjustments_dirty = true;
                        self.preview_dirty = true;
                    }
                }
            });
    }

    fn editor_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = self.tokens();

        if self.current_image.is_none() {
            ant_card(ui, &tokens, |ui| {
                ui.heading("Trình sửa ảnh & Chú thích");
                ui.label(
                    RichText::new("Chưa có ảnh nào được mở. Hãy chụp màn hình mới hoặc chọn ảnh từ máy tính.")
                        .color(tokens.text_secondary),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ant_primary_button(ui, &tokens, "Chụp vùng mới", Vec2::new(140.0, 34.0))
                        .clicked()
                    {
                        self.start_region(&ctx, OverlayPurpose::Screenshot);
                    }
                    if ui.button("Dán từ clipboard (Ctrl+V)").clicked() {
                        self.paste_image_from_clipboard();
                    }
                    if ui.button("Mở ảnh từ máy…").clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .add_filter("Ảnh", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                            .pick_file()
                    {
                        match image::open(&file) {
                            Ok(img) => {
                                self.current_image = Some(img.to_rgba8());
                                self.current_source = file.display().to_string();
                                self.annotations.clear();
                                self.redo_annotations.clear();
                                self.image_undo.clear();
                                self.annotations_dirty = true;
                                self.adjustments_dirty = true;
                                self.preview_dirty = true;
                            }
                            Err(e) => self.set_error(format!("Không mở được ảnh: {e}")),
                        }
                    }
                });
            });
            return;
        }

        // Top compact Ant Design toolbar
        egui::Frame::default()
            .fill(tokens.bg_container)
            .stroke(Stroke::new(1.0, tokens.border_secondary))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for tool in Tool::ALL {
                        if ant_segmented_tab(ui, &tokens, self.tool == tool, tool.label()).clicked()
                        {
                            self.tool = tool;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Hoàn tác (Ctrl+Z)").clicked() {
                        self.undo();
                    }
                    if ui.button("Làm lại (Ctrl+Y)").clicked() {
                        self.redo();
                    }
                    if ui.button("Xóa chú thích").clicked() && !self.annotations.is_empty() {
                        if let Some(img) = self.current_image.clone() {
                            self.image_undo.push((img, self.annotations.clone()));
                        }
                        self.annotations.clear();
                        self.selected_ann = None;
                        self.annotations_dirty = true;
                        self.preview_dirty = true;
                    }
                    ui.separator();
                    if ant_segmented_tab(ui, &tokens, self.preview_zoom.is_none(), "Vừa khung")
                        .clicked()
                    {
                        self.preview_zoom = None;
                    }
                    for (label, zoom) in [("50%", 0.5), ("100%", 1.0), ("200%", 2.0)] {
                        if ant_segmented_tab(
                            ui,
                            &tokens,
                            self.preview_zoom == Some(zoom),
                            label,
                        )
                        .clicked()
                        {
                            self.preview_zoom = Some(zoom);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ant_primary_button(ui, &tokens, "Lưu ảnh", Vec2::new(96.0, 30.0))
                            .clicked()
                        {
                            match self.export_to_file() {
                                Ok(path) => self.set_status(format!("Đã lưu {}", path.display())),
                                Err(e) => self.set_error(format!("Lưu lỗi: {e:#}")),
                            }
                        }
                        if ui.button("Lưu thành…").clicked()
                            && let Some(mut path) = rfd::FileDialog::new()
                                .add_filter("PNG (*.png)", &["png"])
                                .add_filter("JPEG (*.jpg, *.jpeg)", &["jpg", "jpeg"])
                                .add_filter("WebP (*.webp)", &["webp"])
                                .add_filter("BMP (*.bmp)", &["bmp"])
                                .set_file_name(format!(
                                    "PhuDong.{}",
                                    self.settings.image_format.extension()
                                ))
                                .save_file()
                            && let Some(img) = self.export_image()
                        {
                            if img.width() == 0 || img.height() == 0 {
                                self.set_error("Ảnh chụp rỗng (0×0 px), không thể lưu");
                            } else {
                                if path.extension().is_none() {
                                    path.set_extension(self.settings.image_format.extension());
                                }
                                let fmt = match path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .map(|s| s.to_ascii_lowercase())
                                    .as_deref()
                                {
                                    Some("png") => ImageFormat::Png,
                                    Some("jpg") | Some("jpeg") => ImageFormat::Jpeg,
                                    Some("webp") => ImageFormat::WebP,
                                    Some("bmp") => ImageFormat::Bmp,
                                    _ => self.settings.image_format,
                                };
                                match tools::save_image(
                                    &img,
                                    &path,
                                    fmt,
                                    self.settings.jpeg_quality,
                                ) {
                                    Ok(()) => {
                                        self.history_loaded = false;
                                        self.set_status(format!("Đã lưu {}", path.display()));
                                    }
                                    Err(e) => self.set_error(format!("Lưu lỗi: {e:#}")),
                                }
                            }
                        }
                        if ui.button("Sao chép").clicked()
                            && let Some(img) = self.export_image()
                        {
                            match tools::copy_image_to_clipboard(&img) {
                                Ok(()) => self.set_status("Đã sao chép ảnh vào clipboard"),
                                Err(e) => self.set_error(format!("Clipboard lỗi: {e:#}")),
                            }
                        }
                        if ui.button("Ghim").clicked()
                            && let Some(img) = self.export_image()
                        {
                            self.add_pin(&ctx, img);
                        }
                    });
                });
            });

        ui.add_space(8.0);

        if self.preview_dirty {
            if let Some(img) = self.export_image_cached() {
                let preview = if img.width() > 4096 || img.height() > 4096 {
                    let scale = 4096.0 / img.width().max(img.height()) as f32;
                    image::imageops::resize(
                        &img,
                        ((img.width() as f32 * scale).round() as u32).max(1),
                        ((img.height() as f32 * scale).round() as u32).max(1),
                        image::imageops::FilterType::Lanczos3,
                    )
                } else {
                    img
                };
                self.preview_texture = Some(load_texture(&ctx, "preview", &preview));
            }
            self.preview_dirty = false;
        }
        let Some(texture) = self.preview_texture.clone() else {
            return;
        };
        let src_dims = self
            .current_image
            .as_ref()
            .map(|i| (i.width(), i.height()))
            .unwrap_or((1, 1));
        let pad = if self.frame_on_export {
            effects::frame_inset(&self.settings) as f32
        } else {
            0.0
        };
        let export_dims = if self.frame_on_export {
            effects::framed_dimensions(src_dims.0, src_dims.1, &self.settings)
        } else {
            src_dims
        };
        let export_size = Vec2::new(export_dims.0 as f32, export_dims.1 as f32);
        let avail = ui.available_size();
        let fit_scale = (avail.x / export_size.x)
            .min((avail.y - 28.0).max(160.0) / export_size.y)
            .min(1.0);
        self.last_fit_scale = fit_scale;
        let scale = self.preview_zoom.unwrap_or(fit_scale);
        let display_size = export_size * scale;

        let scroll_h = (avail.y - 26.0).max(160.0);
        egui::ScrollArea::both()
            .id_salt("editor-canvas")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.editor_canvas(ui, &texture, display_size, export_size, pad, scale);
            });

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} · Gốc: {}×{} px · Xuất: {}×{} px · Thu phóng: {}%",
                    self.current_source,
                    src_dims.0,
                    src_dims.1,
                    export_dims.0,
                    export_dims.1,
                    (scale * 100.0).round() as i32
                ))
                .small()
                .color(tokens.text_tertiary),
            );
        });
    }

    fn editor_canvas(
        &mut self,
        ui: &mut egui::Ui,
        texture: &TextureHandle,
        display_size: Vec2,
        export_size: Vec2,
        pad: f32,
        scale: f32,
    ) {
        let dark = self.settings.dark_mode;
        let (rect, response) = ui.allocate_exact_size(display_size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        draw_checkerboard(&painter, rect, dark);
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let to_image = |pos: Pos2| -> (f32, f32) {
            let nx = (pos.x - rect.min.x) / rect.width();
            let ny = (pos.y - rect.min.y) / rect.height();
            (nx * export_size.x - pad, ny * export_size.y - pad)
        };
        let to_display = |p: (f32, f32)| -> Pos2 {
            Pos2::new(
                rect.min.x + (p.0 + pad) / export_size.x * rect.width(),
                rect.min.y + (p.1 + pad) / export_size.y * rect.height(),
            )
        };
        if let Some(ann) = &self.drawing {
            draw_annotation_preview(&painter, ann, &to_display, scale);
        }
        let selected_corners: Option<[(ResizeCorner, Pos2); 4]> = if self.tool == Tool::Select
            && let Some(sel_idx) = self.selected_ann
            && let Some(ann) = self.annotations.get(sel_idx)
            && let Some((x0, y0, x1, y1)) = ann.bounding_box()
        {
            let sel_rect =
                Rect::from_two_pos(to_display((x0, y0)), to_display((x1, y1))).expand(4.0);
            let sel_color = Color32::from_rgb(22, 119, 255);
            painter.rect_stroke(
                sel_rect,
                CornerRadius::same(2),
                Stroke::new(1.5, sel_color),
                StrokeKind::Outside,
            );
            let corners = [
                (ResizeCorner::TopLeft, sel_rect.left_top()),
                (ResizeCorner::TopRight, sel_rect.right_top()),
                (ResizeCorner::BottomLeft, sel_rect.left_bottom()),
                (ResizeCorner::BottomRight, sel_rect.right_bottom()),
            ];
            for (_, corner) in corners {
                painter.rect_filled(
                    Rect::from_center_size(corner, Vec2::splat(8.0)),
                    CornerRadius::same(1),
                    sel_color,
                );
            }
            Some(corners)
        } else {
            None
        };

        if let (Some(corners), Some(hover_pos)) = (selected_corners, response.hover_pos()) {
            for (corner_kind, corner_pos) in corners {
                if hover_pos.distance(corner_pos) <= 10.0 {
                    let icon = match corner_kind {
                        ResizeCorner::TopLeft | ResizeCorner::BottomRight => {
                            egui::CursorIcon::ResizeNwSe
                        }
                        ResizeCorner::TopRight | ResizeCorner::BottomLeft => {
                            egui::CursorIcon::ResizeNeSw
                        }
                    };
                    ui.ctx().set_cursor_icon(icon);
                    break;
                }
            }
        }

        let click_or_drag_start = response.clicked() || response.drag_started();
        if click_or_drag_start && let Some(pos) = response.interact_pointer_pos() {
            let p = to_image(pos);
            match self.tool {
                Tool::Select => {
                    let hit_corner = selected_corners.and_then(|corners| {
                        corners
                            .into_iter()
                            .find(|(_, cpos)| pos.distance(*cpos) <= 10.0)
                            .map(|(kind, _)| kind)
                    });
                    if let Some(corner) = hit_corner {
                        self.resize_ann_corner = Some(corner);
                        self.drag_ann_last = None;
                    } else {
                        self.resize_ann_corner = None;
                        let hit = self
                            .annotations
                            .iter()
                            .enumerate()
                            .rev()
                            .find(|(_, a)| a.hit_test(p.0, p.1, 8.0 / scale.max(0.25)))
                            .map(|(i, _)| i);
                        if let Some(idx) = hit {
                            self.selected_ann = Some(idx);
                            self.drag_ann_last = Some(p);
                            self.ann_color = self.annotations[idx].color;
                            self.ann_width = self.annotations[idx].width;
                            self.set_status(format!(
                                "Đã chọn chú thích #{} — kéo góc để đổi cỡ, kéo thân để di chuyển, Delete để xóa",
                                idx + 1
                            ));
                        } else {
                            self.selected_ann = None;
                            self.drag_ann_last = None;
                            if let Some(img) = &self.current_image {
                                let (x, y) = (p.0 as i32, p.1 as i32);
                                if x >= 0
                                    && y >= 0
                                    && (x as u32) < img.width()
                                    && (y as u32) < img.height()
                                {
                                    let px = img.get_pixel(x as u32, y as u32);
                                    self.ann_color = [px[0], px[1], px[2]];
                                    let hex = tools::color_hex(self.ann_color);
                                    let _ = tools::copy_text_to_clipboard(&hex);
                                    self.set_status(format!("Mã màu tại điểm: {hex} (đã sao chép)"));
                                }
                            }
                        }
                    }
                }
                Tool::Eyedropper => {
                    if let Some(img) = &self.current_image {
                        let (x, y) = (p.0 as i32, p.1 as i32);
                        if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height()
                        {
                            let px = img.get_pixel(x as u32, y as u32);
                            self.ann_color = [px[0], px[1], px[2]];
                            let hex = tools::color_hex(self.ann_color);
                            let _ = tools::copy_text_to_clipboard(&hex);
                            self.set_status(format!("Mã màu tại điểm: {hex} (đã sao chép)"));
                        }
                    }
                }
                Tool::Text | Tool::Callout => {
                    self.annotations.push(Annotation {
                        tool: self.tool,
                        points: vec![p],
                        color: self.ann_color,
                        width: self.ann_width,
                        text: self.ann_text.clone(),
                        step: 0,
                    });
                    self.redo_annotations.clear();
                    self.annotations_dirty = true;
                    self.preview_dirty = true;
                }
                Tool::Step => {
                    self.annotations.push(Annotation {
                        tool: Tool::Step,
                        points: vec![p],
                        color: self.ann_color,
                        width: self.ann_width,
                        text: String::new(),
                        step: self.step_counter,
                    });
                    self.step_counter += 1;
                    self.redo_annotations.clear();
                    self.annotations_dirty = true;
                    self.preview_dirty = true;
                }
                _ if response.drag_started() => {
                    self.drawing = Some(Annotation {
                        tool: self.tool,
                        points: vec![p, p],
                        color: self.ann_color,
                        width: self.ann_width,
                        text: String::new(),
                        step: 0,
                    });
                }
                _ => {}
            }
        }
        if response.dragged() && let Some(pos) = response.interact_pointer_pos() {
            let p = to_image(pos);
            if self.tool == Tool::Select
                && let (Some(idx), Some(corner)) = (self.selected_ann, self.resize_ann_corner)
                && let Some(ann) = self.annotations.get_mut(idx)
            {
                ann.resize_from_corner(corner, p);
                self.annotations_dirty = true;
                self.preview_dirty = true;
            } else if self.tool == Tool::Select
                && let (Some(idx), Some(last)) = (self.selected_ann, self.drag_ann_last)
                && let Some(ann) = self.annotations.get_mut(idx)
            {
                let (dx, dy) = (p.0 - last.0, p.1 - last.1);
                if dx.abs() > 0.25 || dy.abs() > 0.25 {
                    ann.translate(dx, dy);
                    self.drag_ann_last = Some(p);
                    self.annotations_dirty = true;
                    self.preview_dirty = true;
                }
            } else if let Some(ann) = &mut self.drawing {
                if ann.tool == Tool::Freehand {
                    ann.points.push(p);
                } else if ann.points.len() >= 2 {
                    let last = ann.points.len() - 1;
                    ann.points[last] = p;
                }
            }
        }
        if response.drag_stopped() {
            self.drag_ann_last = None;
            self.resize_ann_corner = None;
        }
        if response.drag_stopped()
            && let Some(ann) = self.drawing.take()
        {
            if ann.tool == Tool::Crop {
                if ann.points.len() >= 2 {
                    let r = CaptureRect::from_points(
                        ann.points[0].0,
                        ann.points[0].1,
                        ann.points[1].0,
                        ann.points[1].1,
                    );
                    if let Some(img) = self.current_image.clone()
                        && let Ok(cropped) = capture::crop_image(&img, r)
                    {
                        let prev_anns = std::mem::take(&mut self.annotations);
                        self.image_undo.push((img, prev_anns));
                        self.current_image = Some(cropped);
                        self.annotations_dirty = true;
                        self.preview_dirty = true;
                        self.set_status("Đã cắt ảnh");
                    }
                }
            } else {
                self.annotations.push(ann);
                self.redo_annotations.clear();
                self.annotations_dirty = true;
                self.preview_dirty = true;
            }
        }
    }

    fn undo(&mut self) {
        self.selected_ann = None;
        self.drag_ann_last = None;
        self.resize_ann_corner = None;
        if let Some(a) = self.annotations.pop() {
            self.redo_annotations.push(a);
            self.annotations_dirty = true;
            self.preview_dirty = true;
        } else if let Some((img, anns)) = self.image_undo.pop() {
            self.current_image = Some(img);
            self.annotations = anns;
            self.annotations_dirty = true;
            self.preview_dirty = true;
        }
    }

    fn redo(&mut self) {
        if let Some(a) = self.redo_annotations.pop() {
            self.annotations.push(a);
            self.annotations_dirty = true;
            self.preview_dirty = true;
        }
    }

    fn paste_image_from_clipboard(&mut self) {
        let result: anyhow::Result<RgbaImage> = (|| {
            let mut clipboard = arboard::Clipboard::new()
                .map_err(|e| anyhow::anyhow!("Không mở được clipboard: {e}"))?;
            let img_data = clipboard
                .get_image()
                .map_err(|e| anyhow::anyhow!("Clipboard không chứa ảnh: {e}"))?;
            RgbaImage::from_raw(
                img_data.width as u32,
                img_data.height as u32,
                img_data.bytes.into_owned(),
            )
            .ok_or_else(|| anyhow::anyhow!("Dữ liệu ảnh clipboard không hợp lệ"))
        })();
        match result {
            Ok(img) => {
                let (w, h) = (img.width(), img.height());
                if let Some(prev) = self.current_image.clone() {
                    let prev_anns = std::mem::take(&mut self.annotations);
                    self.image_undo.push((prev, prev_anns));
                }
                self.current_image = Some(img);
                self.current_source = "Clipboard".into();
                self.annotations.clear();
                self.redo_annotations.clear();
                self.selected_ann = None;
                self.drag_ann_last = None;
                self.resize_ann_corner = None;
                self.adjustments = Adjustments::default();
                self.step_counter = 1;
                self.annotations_dirty = true;
                self.adjustments_dirty = true;
                self.cached_annotated = None;
                self.cached_adjusted = None;
                self.preview_dirty = true;
                self.preview_zoom = None;
                self.set_status(format!("Đã dán ảnh từ clipboard ({w}×{h} px)"));
            }
            Err(e) => self.set_error(format!("{e:#}")),
        }
    }

    fn transform_image(&mut self, f: impl FnOnce(&RgbaImage) -> RgbaImage) {
        if let Some(img) = self.current_image.clone() {
            let prev_anns = std::mem::take(&mut self.annotations);
            self.image_undo.push((img.clone(), prev_anns));
            self.current_image = Some(f(&img));
            self.selected_ann = None;
            self.drag_ann_last = None;
            self.resize_ann_corner = None;
            self.annotations_dirty = true;
            self.preview_dirty = true;
        }
    }

    fn add_pin(&mut self, ctx: &egui::Context, img: RgbaImage) {
        let id = self.next_pin_id;
        self.next_pin_id = self.next_pin_id.wrapping_add(1);
        let texture = load_texture(ctx, &format!("pinned-{id}"), &img);
        self.pins.push(PinnedImage {
            id,
            img,
            texture,
            scale: 1.0,
            opacity: 1.0,
        });
        self.set_status(format!(
            "Đã ghim ảnh #{} (đang ghim {})",
            id + 1,
            self.pins.len()
        ));
    }

    fn render_pinned_windows(&mut self, ctx: &egui::Context) {
        let mut to_close: Vec<u64> = Vec::new();
        let mut to_copy: Vec<RgbaImage> = Vec::new();
        let mut to_save: Vec<RgbaImage> = Vec::new();
        let mut to_edit: Option<(u64, RgbaImage)> = None;

        for pin in &mut self.pins {
            let mut open = true;
            let mut pin_scale = pin.scale;
            let mut pin_opacity = pin.opacity;
            let id = pin.id;
            let tex_id = pin.texture.id();
            let img_w = pin.img.width() as f32;
            let img_h = pin.img.height() as f32;

            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("phudong-pin", id)),
                egui::ViewportBuilder::default()
                    .with_title(format!("Ảnh ghim #{} — PhuDong Capture", id + 1))
                    .with_inner_size([
                        (img_w * pin_scale).clamp(320.0, 1100.0),
                        (img_h * pin_scale + 38.0).clamp(180.0, 820.0),
                    ])
                    .with_always_on_top(),
                |ui, _class| {
                    let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll_y.abs() > 0.5 {
                        pin_scale = (pin_scale * if scroll_y > 0.0 { 1.1 } else { 0.9 })
                            .clamp(0.25, 4.0);
                    }
                    egui::Panel::top(format!("pin-bar-{id}")).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("-").clicked() {
                                pin_scale = (pin_scale - 0.15).clamp(0.25, 4.0);
                            }
                            if ui
                                .button(format!("{}%", (pin_scale * 100.0).round() as i32))
                                .clicked()
                            {
                                pin_scale = 1.0;
                            }
                            if ui.button("+").clicked() {
                                pin_scale = (pin_scale + 0.15).clamp(0.25, 4.0);
                            }
                            ui.separator();
                            ui.label("Độ mờ:");
                            ui.add(
                                egui::Slider::new(&mut pin_opacity, 0.3..=1.0)
                                    .show_value(false),
                            )
                            .on_hover_text(format!("{}%", (pin_opacity * 100.0).round() as i32));
                            ui.separator();
                            if ui.button("Sửa").clicked() {
                                to_edit = Some((id, pin.img.clone()));
                            }
                            if ui.button("Sao chép").clicked() {
                                to_copy.push(pin.img.clone());
                            }
                            if ui.button("Lưu").clicked() {
                                to_save.push(pin.img.clone());
                            }
                            if ui.button("Đóng").clicked() {
                                open = false;
                            }
                        });
                    });
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            egui::ScrollArea::both()
                                .id_salt(format!("pin-scroll-{id}"))
                                .show(ui, |ui| {
                                    let size = Vec2::new(img_w * pin_scale, img_h * pin_scale);
                                    let tint = Color32::from_white_alpha(
                                        (pin_opacity * 255.0).round() as u8,
                                    );
                                    ui.add(egui::Image::new((tex_id, size)).tint(tint));
                                });
                            if ui.input(|i| i.viewport().close_requested()) {
                                open = false;
                            }
                        });
                },
            );

            pin.scale = pin_scale;
            pin.opacity = pin_opacity;
            if !open {
                to_close.push(id);
            }
        }

        if !to_close.is_empty() {
            self.pins.retain(|p| !to_close.contains(&p.id));
        }
        for img in to_copy {
            match tools::copy_image_to_clipboard(&img) {
                Ok(()) => self.set_status("Đã sao chép ảnh ghim vào clipboard"),
                Err(e) => self.set_error(format!("Clipboard lỗi: {e:#}")),
            }
        }
        for img in to_save {
            if img.width() == 0 || img.height() == 0 {
                self.set_error("Ảnh ghim rỗng (0×0 px), không thể lưu");
                continue;
            }
            let path = self
                .settings
                .output_path("pin", self.settings.image_format.extension());
            match tools::save_image(
                &img,
                &path,
                self.settings.image_format,
                self.settings.jpeg_quality,
            ) {
                Ok(()) => {
                    self.history_loaded = false;
                    self.set_status(format!("Đã lưu ảnh ghim: {}", path.display()));
                }
                Err(e) => self.set_error(format!("Lưu ảnh ghim lỗi: {e:#}")),
            }
        }
        if let Some((id, img)) = to_edit {
            self.current_image = Some(img);
            self.current_source = format!("Ảnh ghim #{}", id + 1);
            self.annotations.clear();
            self.redo_annotations.clear();
            self.image_undo.clear();
            self.adjustments = Adjustments::default();
            self.step_counter = 1;
            self.selected_ann = None;
            self.drag_ann_last = None;
            self.resize_ann_corner = None;
            self.annotations_dirty = true;
            self.adjustments_dirty = true;
            self.cached_annotated = None;
            self.cached_adjusted = None;
            self.preview_dirty = true;
            self.preview_zoom = None;
            self.page = Page::Editor;
            if self.compact_bar {
                self.exit_compact_bar(ctx);
            }
            self.restore_after_capture(ctx, true);
            self.set_status(format!("Đã mở ảnh ghim #{} vào trình sửa", id + 1));
        }
    }

    fn overlay_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let screen = ui.max_rect();
        let tokens = self.tokens();
        let settle_info = self
            .overlay
            .as_ref()
            .filter(|o| o.settle_frames > 0)
            .map(|o| self.overlay_geometry(&ctx, o.monitor_index, &o.image));
        let Some(overlay) = &mut self.overlay else {
            return;
        };
        if let Some((target_size, target_pos)) = settle_info {
            let (is_max, is_fs, current_size, current_pos) = ui.input(|i| {
                let vp = i.viewport();
                (
                    vp.maximized.unwrap_or(false),
                    vp.fullscreen.unwrap_or(false),
                    vp.inner_rect.map(|r| r.size()),
                    vp.outer_rect.map(|r| r.min),
                )
            });
            let size_mismatch = current_size.is_none_or(|s| {
                (s.x - target_size.x).abs() > 4.0 || (s.y - target_size.y).abs() > 4.0
            });
            let pos_mismatch = current_pos.is_none_or(|p| {
                (p.x - target_pos.x).abs() > 8.0 || (p.y - target_pos.y).abs() > 8.0
            });
            if is_max || is_fs || size_mismatch || pos_mismatch {
                apply_overlay_viewport(&ctx, target_size, target_pos);
                overlay.settle_frames -= 1;
                ctx.request_repaint();
            } else {
                overlay.settle_frames = 0;
            }
        }
        if screen.width() <= 1.0 || screen.height() <= 1.0 {
            ctx.request_repaint();
            return;
        }
        let painter = ui.painter_at(screen);
        painter.image(
            overlay.texture.id(),
            screen,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        painter.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(90));
        let response = ui.allocate_rect(screen, Sense::click_and_drag());
        let pointer = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos());
        if response.drag_started() {
            overlay.drag_start = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            overlay.drag_current = response.interact_pointer_pos().or(overlay.drag_start);
        }
        if response.dragged() {
            overlay.drag_current = response.interact_pointer_pos();
        }
        let mut finished: Option<Option<CaptureRect>> = None;
        let sx = overlay.image.width() as f32 / screen.width();
        let sy = overlay.image.height() as f32 / screen.height();

        // Highlight topmost window under cursor in Window Picker mode (native Z-order)
        let hovered_win =
            if overlay.purpose == OverlayPurpose::Window && overlay.drag_start.is_none() {
                pointer.and_then(|pos| {
                    let ix = ((pos.x - screen.min.x) * sx) as i32;
                    let iy = ((pos.y - screen.min.y) * sy) as i32;
                    if ix < 0 || iy < 0 {
                        return None;
                    }
                    let (ux, uy) = (ix as u32, iy as u32);
                    overlay
                        .windows
                        .iter()
                        .find(|(r, _)| {
                            ux >= r.x && ux < r.x + r.width && uy >= r.y && uy < r.y + r.height
                        })
                        .cloned()
                })
            } else {
                None
            };

        if let Some((wr, ref wlabel)) = hovered_win {
            let w_screen = Rect::from_min_max(
                Pos2::new(
                    screen.min.x + wr.x as f32 / sx,
                    screen.min.y + wr.y as f32 / sy,
                ),
                Pos2::new(
                    screen.min.x + (wr.x + wr.width) as f32 / sx,
                    screen.min.y + (wr.y + wr.height) as f32 / sy,
                ),
            )
            .intersect(screen);
            let uv = Rect::from_min_max(
                Pos2::new(
                    (wr.x as f32 / overlay.image.width() as f32).clamp(0.0, 1.0),
                    (wr.y as f32 / overlay.image.height() as f32).clamp(0.0, 1.0),
                ),
                Pos2::new(
                    ((wr.x + wr.width) as f32 / overlay.image.width() as f32).clamp(0.0, 1.0),
                    ((wr.y + wr.height) as f32 / overlay.image.height() as f32).clamp(0.0, 1.0),
                ),
            );
            painter.image(overlay.texture.id(), w_screen, uv, Color32::WHITE);
            painter.rect_stroke(
                w_screen,
                CornerRadius::ZERO,
                Stroke::new(2.5, tokens.primary),
                StrokeKind::Inside,
            );
            let tip = format!("Click chọn cửa sổ: {wlabel} ({}×{})", wr.width, wr.height);
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(
                        (w_screen.min.x + 6.0).min((screen.max.x - 240.0).max(screen.min.x + 6.0)),
                        (w_screen.min.y + 6.0).max(screen.min.y + 58.0),
                    ),
                    Vec2::new((tip.chars().count() as f32 * 7.2).clamp(220.0, 560.0), 26.0),
                ),
                CornerRadius::same(6),
                Color32::from_black_alpha(205),
            );
            painter.text(
                Pos2::new(
                    (w_screen.min.x + 14.0).min((screen.max.x - 232.0).max(screen.min.x + 14.0)),
                    (w_screen.min.y + 12.0).max(screen.min.y + 64.0),
                ),
                egui::Align2::LEFT_TOP,
                tip,
                egui::FontId::proportional(13.0),
                Color32::WHITE,
            );
        }

        if response.clicked()
            && let Some((wr, wlabel)) = hovered_win
        {
            overlay.selected_window_label = Some(wlabel);
            finished = Some(Some(wr));
        }

        if response.drag_stopped()
            && let (Some(a), Some(b)) = (overlay.drag_start.take(), overlay.drag_current.take())
        {
            let rect = CaptureRect::from_points(
                (a.x - screen.min.x) * sx,
                (a.y - screen.min.y) * sy,
                (b.x - screen.min.x) * sx,
                (b.y - screen.min.y) * sy,
            )
            .clamp_to(overlay.image.width(), overlay.image.height());
            if let Some(r) = rect
                && r.width >= 4
                && r.height >= 4
            {
                finished = Some(Some(r));
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            finished = Some(None);
        }
        if let (Some(a), Some(b)) = (overlay.drag_start, overlay.drag_current) {
            let sel = Rect::from_two_pos(a, b).intersect(screen);
            if sel.width() > 0.5 && sel.height() > 0.5 {
                let uv = Rect::from_min_max(
                    Pos2::new(
                        ((sel.min.x - screen.min.x) / screen.width()).clamp(0.0, 1.0),
                        ((sel.min.y - screen.min.y) / screen.height()).clamp(0.0, 1.0),
                    ),
                    Pos2::new(
                        ((sel.max.x - screen.min.x) / screen.width()).clamp(0.0, 1.0),
                        ((sel.max.y - screen.min.y) / screen.height()).clamp(0.0, 1.0),
                    ),
                );
                painter.image(overlay.texture.id(), sel, uv, Color32::WHITE);
                painter.rect_stroke(
                    sel,
                    CornerRadius::ZERO,
                    Stroke::new(2.0, tokens.primary),
                    StrokeKind::Inside,
                );
                let snapped = CaptureRect::from_points(
                    (sel.min.x - screen.min.x) * sx,
                    (sel.min.y - screen.min.y) * sy,
                    (sel.max.x - screen.min.x) * sx,
                    (sel.max.y - screen.min.y) * sy,
                );
                let label = format!("{} × {} px", snapped.width, snapped.height);
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(sel.min.x, (sel.min.y - 32.0).max(screen.min.y + 4.0)),
                        Vec2::new(146.0, 26.0),
                    ),
                    CornerRadius::same(6),
                    Color32::from_black_alpha(205),
                );
                painter.text(
                    Pos2::new(
                        sel.min.x + 10.0,
                        (sel.min.y - 26.0).max(screen.min.y + 10.0),
                    ),
                    egui::Align2::LEFT_TOP,
                    label,
                    egui::FontId::proportional(14.0),
                    Color32::WHITE,
                );
            }
        }
        if let Some(pos) = pointer {
            painter.line_segment(
                [
                    Pos2::new(screen.min.x, pos.y),
                    Pos2::new(screen.max.x, pos.y),
                ],
                Stroke::new(1.0, tokens.primary.gamma_multiply(0.6)),
            );
            painter.line_segment(
                [
                    Pos2::new(pos.x, screen.min.y),
                    Pos2::new(pos.x, screen.max.y),
                ],
                Stroke::new(1.0, tokens.primary.gamma_multiply(0.6)),
            );
            let sx = overlay.image.width() as f32 / screen.width();
            let sy = overlay.image.height() as f32 / screen.height();
            let ix = ((pos.x - screen.min.x) * sx) as i32;
            let iy = ((pos.y - screen.min.y) * sy) as i32;
            if ix >= 0
                && iy >= 0
                && (ix as u32) < overlay.image.width()
                && (iy as u32) < overlay.image.height()
            {
                let px = overlay.image.get_pixel(ix as u32, iy as u32);
                let hex = tools::color_hex([px[0], px[1], px[2]]);
                let mag_size = 150.0;
                let mag_pos = Pos2::new(
                    if pos.x + mag_size + 30.0 > screen.max.x {
                        pos.x - mag_size - 24.0
                    } else {
                        pos.x + 24.0
                    },
                    if pos.y + mag_size + 60.0 > screen.max.y {
                        pos.y - mag_size - 54.0
                    } else {
                        pos.y + 24.0
                    },
                );
                let mag_rect = Rect::from_min_size(mag_pos, Vec2::splat(mag_size));
                let half_x = 18.0 / overlay.image.width() as f32;
                let half_y = 18.0 / overlay.image.height() as f32;
                let uv = Rect::from_min_max(
                    Pos2::new(
                        ix as f32 / overlay.image.width() as f32 - half_x,
                        iy as f32 / overlay.image.height() as f32 - half_y,
                    ),
                    Pos2::new(
                        ix as f32 / overlay.image.width() as f32 + half_x,
                        iy as f32 / overlay.image.height() as f32 + half_y,
                    ),
                );
                painter.rect_filled(
                    mag_rect.expand(4.0),
                    CornerRadius::same(8),
                    Color32::from_black_alpha(220),
                );
                painter.image(overlay.texture.id(), mag_rect, uv, Color32::WHITE);
                painter.rect_stroke(
                    mag_rect,
                    CornerRadius::same(6),
                    Stroke::new(2.0, tokens.primary),
                    StrokeKind::Inside,
                );
                painter.text(
                    Pos2::new(mag_pos.x, mag_pos.y + mag_size + 8.0),
                    egui::Align2::LEFT_TOP,
                    format!("{ix}, {iy} · {hex}"),
                    egui::FontId::proportional(14.0),
                    Color32::WHITE,
                );
            }
        }
        let purpose_label = match overlay.purpose {
            OverlayPurpose::Screenshot => "Kéo để chụp vùng · thả chuột để xác nhận · Esc hủy",
            OverlayPurpose::Window => "Click chọn cửa sổ nổi bật hoặc kéo chọn vùng · Esc hủy",
            OverlayPurpose::Record => "Kéo để chọn vùng quay · thả chuột để xác nhận · Esc hủy",
            OverlayPurpose::Scroll => "Kéo chọn vùng trang cần chụp cuộn · thả chuột để xác nhận · Esc hủy",
        };
        painter.rect_filled(
            Rect::from_center_size(
                Pos2::new(screen.center().x, screen.min.y + 32.0),
                Vec2::new(560.0, 40.0),
            ),
            CornerRadius::same(20),
            Color32::from_black_alpha(205),
        );
        painter.text(
            Pos2::new(screen.center().x, screen.min.y + 32.0),
            egui::Align2::CENTER_CENTER,
            purpose_label,
            egui::FontId::proportional(15.0),
            Color32::WHITE,
        );
        if let Some(rect) = finished {
            self.finish_overlay(&ctx, rect);
        }
    }
}

fn draw_annotation_preview(
    painter: &egui::Painter,
    ann: &Annotation,
    to_display: &dyn Fn((f32, f32)) -> Pos2,
    scale: f32,
) {
    let color = Color32::from_rgb(ann.color[0], ann.color[1], ann.color[2]);
    let stroke = Stroke::new((ann.width * scale).max(1.5), color);
    match ann.tool {
        Tool::Freehand | Tool::Line => {
            for pair in ann.points.windows(2) {
                painter.line_segment([to_display(pair[0]), to_display(pair[1])], stroke);
            }
        }
        Tool::Arrow => {
            if ann.points.len() >= 2 {
                painter.arrow(
                    to_display(ann.points[0]),
                    to_display(*ann.points.last().unwrap()) - to_display(ann.points[0]),
                    stroke,
                );
            }
        }
        Tool::Rectangle
        | Tool::Crop
        | Tool::Blur
        | Tool::Pixelate
        | Tool::Highlight
        | Tool::Spotlight => {
            if ann.points.len() >= 2 {
                let rect = Rect::from_two_pos(
                    to_display(ann.points[0]),
                    to_display(*ann.points.last().unwrap()),
                );
                if ann.tool == Tool::Highlight {
                    painter.rect_filled(rect, CornerRadius::ZERO, color.gamma_multiply(0.35));
                } else {
                    painter.rect_stroke(rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);
                }
            }
        }
        Tool::Ellipse if ann.points.len() >= 2 => {
            let rect = Rect::from_two_pos(
                to_display(ann.points[0]),
                to_display(*ann.points.last().unwrap()),
            );
            painter.add(egui::Shape::ellipse_stroke(
                rect.center(),
                rect.size() / 2.0,
                stroke,
            ));
        }
        _ => {}
    }
}

impl CaptureApp {
    fn ensure_window_hooks(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.unicode_hook_installed {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = frame.window_handle()
                && let RawWindowHandle::Win32(win) = handle.as_raw()
            {
                let hwnd = win.hwnd.get();
                self.main_hwnd = hwnd;
                let repaint_ctx = ctx.clone();
                crate::platform::install_unicode_input_hook(hwnd, move || {
                    repaint_ctx.request_repaint();
                });
            }
            self.unicode_hook_installed = true;
        }
    }

    fn update_webcam_and_child_viewports(&mut self, ctx: &egui::Context) {
        let tokens = self.tokens();
        let live_webcam_visible = self.webcam_bubble_float
            || (!self.hidden_for_record && !self.compact_bar && self.page == Page::Record);
        if self.webcam_preview.is_some() {
            let (err, img) = {
                let preview = self.webcam_preview.as_ref().unwrap();
                (
                    preview.error.lock().ok().and_then(|mut g| g.take()),
                    preview.latest.lock().ok().and_then(|mut g| g.take()),
                )
            };
            if let Some(err) = err {
                self.stop_webcam_preview();
                self.set_error(err);
            }
            if let Some(img) = img {
                if let Some(tex) = &mut self.webcam_preview_tex {
                    let color = ColorImage::from_rgba_unmultiplied(
                        [img.width() as usize, img.height() as usize],
                        img.as_raw(),
                    );
                    tex.set(
                        color,
                        TextureOptions {
                            magnification: TextureFilter::Nearest,
                            minification: TextureFilter::Linear,
                            wrap_mode: egui::TextureWrapMode::ClampToEdge,
                            mipmap_mode: Some(TextureFilter::Linear),
                        },
                    );
                } else {
                    self.webcam_preview_tex = Some(load_texture(ctx, "webcam-preview", &img));
                }
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if let Some(rec) = &self.recorder
            && rec.has_webcam
            && live_webcam_visible
        {
            if let Ok(guard) = rec.live_webcam.try_lock()
                && let Some(img) = guard.as_ref()
            {
                let raw = img.as_raw();
                let sample = if raw.len() >= 16 {
                    let mid = (raw.len() / 2) & !3;
                    u64::from_le_bytes([
                        raw[0],
                        raw[1],
                        raw[2],
                        raw[3],
                        raw[mid],
                        raw[mid + 1],
                        raw[raw.len() - 4],
                        raw[raw.len() - 3],
                    ])
                } else {
                    0
                };
                let sig = (raw.as_ptr() as usize, img.width(), img.height(), sample);
                if self.last_webcam_frame_sig != Some(sig) {
                    self.last_webcam_frame_sig = Some(sig);
                    if let Some(tex) = &mut self.webcam_preview_tex {
                        let color = ColorImage::from_rgba_unmultiplied(
                            [img.width() as usize, img.height() as usize],
                            raw,
                        );
                        tex.set(
                            color,
                            TextureOptions {
                                magnification: TextureFilter::Nearest,
                                minification: TextureFilter::Linear,
                                wrap_mode: egui::TextureWrapMode::ClampToEdge,
                                mipmap_mode: Some(TextureFilter::Linear),
                            },
                        );
                    } else {
                        self.webcam_preview_tex = Some(load_texture(ctx, "webcam-preview", img));
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        if self.capturing_screen || self.overlay.is_some() {
            return;
        }

        self.render_pinned_windows(ctx);
        if self.webcam_bubble_float
            && let Some(tex) = self.webcam_preview_tex.clone()
        {
            let mut keep_open = true;
            let bubble_size = (self.settings.webcam_width as f32).clamp(180.0, 340.0);
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("phudong-webcam-bubble"),
                egui::ViewportBuilder::default()
                    .with_title("Webcam Preview — PhuDong")
                    .with_inner_size([bubble_size, bubble_size + 28.0])
                    .with_decorations(false)
                    .with_always_on_top(),
                |ui, _class| {
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::default()
                                .fill(tokens.bg_container)
                                .stroke(Stroke::new(1.5, tokens.primary_border))
                                .corner_radius(CornerRadius::same(12)),
                        )
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let drag = ui.add(
                                    egui::Label::new(
                                        RichText::new("⋮⋮ Webcam")
                                            .small()
                                            .strong()
                                            .color(tokens.primary),
                                    )
                                    .sense(Sense::drag()),
                                );
                                if drag.drag_started() {
                                    ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("×").clicked() {
                                            keep_open = false;
                                        }
                                    },
                                );
                            });
                            ui.image((tex.id(), Vec2::splat(bubble_size - 8.0)));
                            if ui.input(|i| i.viewport().close_requested()) {
                                keep_open = false;
                            }
                        });
                },
            );
            if !keep_open {
                self.webcam_bubble_float = false;
            }
        }
    }
}

impl eframe::App for CaptureApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(text) = crate::platform::take_pending_unicode_text() {
            raw_input.events.push(egui::Event::Text(text));
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.ensure_window_hooks(ctx, frame);
        self.poll_events(ctx);

        if self.scroll_cancel.is_some()
            && self.overlay.is_none()
            && crate::platform::is_escape_pressed()
            && let Some(flag) = &self.scroll_cancel
        {
            flag.store(true, Ordering::Relaxed);
            self.set_status("Đang dừng chụp cuộn & ghép các khung đã chụp…");
        }

        self.update_webcam_and_child_viewports(ctx);

        if ctx.input(|i| i.viewport().close_requested())
            && self.settings.minimize_to_tray
            && !self.quitting
            && self.overlay.is_none()
        {
            if !self.webcam_bubble_float && self.webcam_preview.is_some() {
                self.stop_webcam_preview();
            }
            self.hidden_for_record = false;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.set_status("Ứng dụng vẫn chạy trong khay hệ thống. Nhấn PrintScreen để chụp.");
        }

        if self.pending_record.is_some()
            || self.starting_record
            || self.stopping_record
            || self.recorder.is_some()
            || self.scroll_cancel.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ensure_window_hooks(&ctx, frame);
        let theme_key = (self.settings.dark_mode, self.settings.accent);
        if self.applied_theme != Some(theme_key) {
            let tokens = self.tokens();
            apply_ant_theme(&ctx, &tokens);
            self.applied_theme = Some(theme_key);
        }
        let tokens = self.tokens();

        if self.overlay.is_some() {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.overlay_ui(ui));
            return;
        }
        if self.scroll_cancel.is_some()
            && self.overlay.is_none()
            && ui.input(|i| i.key_pressed(Key::Escape))
            && let Some(flag) = &self.scroll_cancel
        {
            flag.store(true, Ordering::Relaxed);
            self.set_status("Đang dừng chụp cuộn & ghép các khung đã chụp…");
        }
        if self.compact_bar {
            if self.compact_bar_settle > 0 && !self.capturing_screen {
                if ui.input(|i| i.pointer.any_down()) {
                    // User started interacting/dragging: stop settling immediately so we never snap back.
                    self.compact_bar_settle = 0;
                } else {
                    let (is_maximized, is_fullscreen, current_size, current_pos) = ui.input(|i| {
                        let vp = i.viewport();
                        (
                            vp.maximized.unwrap_or(false),
                            vp.fullscreen.unwrap_or(false),
                            vp.inner_rect.map(|r| r.size()),
                            vp.outer_rect.map(|r| r.min),
                        )
                    });
                    let (target_size, target_pos) = self.compact_bar_geometry(&ctx);
                    let size_mismatch = current_size.is_none_or(|s| {
                        (s.x - target_size.x).abs() > 4.0 || (s.y - target_size.y).abs() > 4.0
                    });
                    let pos_mismatch = current_pos.is_none_or(|p| {
                        (p.x - target_pos.x).abs() > 8.0 || (p.y - target_pos.y).abs() > 8.0
                    });

                    if is_maximized || is_fullscreen {
                        if self.compact_bar_settle > 4 {
                            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(
                                560.0, 44.0,
                            )));
                        } else {
                            self.apply_compact_bar_viewport(&ctx, target_size, target_pos);
                        }
                        self.compact_bar_settle -= 1;
                        ctx.request_repaint_after(Duration::from_millis(30));
                    } else if size_mismatch || pos_mismatch {
                        self.apply_compact_bar_viewport(&ctx, target_size, target_pos);
                        self.compact_bar_settle -= 1;
                        ctx.request_repaint_after(Duration::from_millis(30));
                    } else {
                        self.compact_bar_settle = 0;
                    }
                }
            } else if let Some(pos) = ui.input(|i| i.viewport().outer_rect.map(|r| r.min)) {
                self.compact_bar_user_pos = Some(pos);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.compact_bar_ui(ui));
            return;
        }

        // Ant Design Pro Header
        egui::Panel::top("topbar")
            .frame(
                egui::Frame::default()
                    .fill(tokens.bg_container)
                    .stroke(Stroke::new(1.0, tokens.border_secondary))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.render_thumbnail_popup(ui, 26.0);
                    ui.label(
                        RichText::new("PhuDong Capture Studio")
                            .size(18.0)
                            .strong()
                            .color(tokens.primary),
                    );
                    ant_tag(ui, "v1.1", tokens.primary, tokens.primary_bg);
                    ui.separator();
                    if self.recorder.is_some() {
                        ant_tag(ui, "REC ĐANG QUAY", tokens.error, tokens.error_bg);
                    }
                    if self.scroll_cancel.is_some()
                        && ant_danger_button(
                            ui,
                            &tokens,
                            "Hủy chụp cuộn (Esc)",
                            Vec2::new(148.0, 26.0),
                        )
                        .clicked()
                        && let Some(flag) = &self.scroll_cancel
                    {
                        flag.store(true, Ordering::Relaxed);
                        self.set_status("Đang dừng chụp cuộn & ghép các khung đã chụp…");
                    }
                    let status_color = if self.status_is_error {
                        tokens.error
                    } else {
                        tokens.text_secondary
                    };
                    ui.label(RichText::new(&self.status).size(13.0).color(status_color));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme_label = if self.settings.dark_mode {
                            "Giao diện Sáng"
                        } else {
                            "Giao diện Tối"
                        };
                        if ui.button(theme_label).clicked() {
                            self.settings.dark_mode = !self.settings.dark_mode;
                            let _ = self.settings.save();
                        }
                        if ui
                            .button("Thu gọn thanh trên")
                            .on_hover_text("Thu gọn thành thanh công cụ nổi ngang phía trên màn hình")
                            .clicked()
                        {
                            self.enter_compact_bar(&ctx);
                        }
                        if ant_primary_button(ui, &tokens, "Chụp nhanh", Vec2::new(100.0, 28.0))
                            .clicked()
                        {
                            self.start_region(&ctx, OverlayPurpose::Screenshot);
                        }
                    });
                });
            });

        // Ant Design Sider
        egui::Panel::left("nav")
            .exact_size(216.0)
            .frame(
                egui::Frame::default()
                    .fill(tokens.bg_container)
                    .stroke(Stroke::new(1.0, tokens.border_secondary))
                    .inner_margin(Margin::same(12)),
            )
            .show(ui, |ui| {
                ui.add_space(4.0);
                let nav_groups = [
                    (
                        "CHỤP & QUAY",
                        vec![
                            (Page::Capture, "Chụp màn hình"),
                            (Page::Record, "Quay video"),
                        ],
                    ),
                    (
                        "HẬU KỲ & LƯU TRỮ",
                        vec![
                            (Page::Editor, "Trình sửa ảnh"),
                            (Page::History, "Thư viện"),
                        ],
                    ),
                    ("HỆ THỐNG", vec![(Page::Settings, "Cài đặt")]),
                ];

                for (group_title, items) in nav_groups {
                    ui.label(
                        RichText::new(group_title)
                            .size(11.0)
                            .strong()
                            .color(tokens.text_tertiary),
                    );
                    ui.add_space(4.0);
                    for (page, label) in items {
                        let selected = self.page == page;
                        let fill = if selected {
                            tokens.primary_bg
                        } else {
                            Color32::TRANSPARENT
                        };
                        let fg = if selected {
                            tokens.primary
                        } else {
                            tokens.text_primary
                        };
                        let stroke = if selected {
                            Stroke::new(1.0, tokens.primary_border)
                        } else {
                            Stroke::NONE
                        };
                        let text = if selected {
                            RichText::new(label).size(14.5).strong().color(fg)
                        } else {
                            RichText::new(label).size(14.5).color(fg)
                        };
                        let btn = egui::Button::new(text)
                            .min_size(Vec2::new(ui.available_width(), 38.0))
                            .corner_radius(CornerRadius::same(6))
                            .fill(fill)
                            .stroke(stroke);
                        if ui.add(btn).clicked() {
                            if page != Page::Record
                                && !self.webcam_bubble_float
                                && self.webcam_preview.is_some()
                            {
                                self.stop_webcam_preview();
                            }
                            self.page = page;
                            if page == Page::History {
                                self.history_loaded = false;
                            }
                        }
                    }
                    ui.add_space(12.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        RichText::new("© PhuDong AI - 0766771509\nRust Native · Windows 10/11")
                            .size(11.5)
                            .color(tokens.text_tertiary),
                    );
                    ui.add_space(6.0);
                    if ant_primary_button(
                        ui,
                        &tokens,
                        "Ủng hộ nhà phát triển",
                        Vec2::new(ui.available_width(), 34.0),
                    )
                    .clicked()
                    {
                        self.show_donate_modal = true;
                    }
                    ui.add_space(8.0);
                    egui::Frame::default()
                        .fill(tokens.bg_subtle)
                        .stroke(Stroke::new(1.0, tokens.border_secondary))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Phím tắt toàn cục")
                                    .size(12.0)
                                    .strong()
                                    .color(tokens.text_secondary),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} — Vùng\n{} — Toàn màn\n{} — Cửa sổ\n{} — Quay/Dừng\n{} — Tạm dừng",
                                    self.settings.hotkey_region,
                                    self.settings.hotkey_full,
                                    self.settings.hotkey_window,
                                    self.settings.hotkey_record,
                                    self.settings.hotkey_pause,
                                ))
                                .size(11.5)
                                .color(tokens.text_tertiary),
                            );
                        });
                });
            });

        // Right Inspector Panel when in Editor with an active image
        if self.page == Page::Editor && self.current_image.is_some() {
            egui::Panel::right("editor-inspector")
                .exact_size(305.0)
                .frame(
                    egui::Frame::default()
                        .fill(tokens.bg_container)
                        .stroke(Stroke::new(1.0, tokens.border_secondary))
                        .inner_margin(Margin::same(12)),
                )
                .show(ui, |ui| self.editor_inspector_panel(ui));
        }

        // Main Content Area
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(tokens.bg_layout)
                    .inner_margin(Margin::same(16)),
            )
            .show(ui, |ui| {
                if self.page == Page::Editor && self.current_image.is_some() {
                    self.editor_page(ui);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("main-scroll")
                        .show(ui, |ui| match self.page {
                            Page::Capture => self.capture_page(ui),
                            Page::Editor => self.editor_page(ui),
                            Page::Record => self.record_page(ui),
                            Page::History => self.history_page(ui),
                            Page::Settings => self.settings_page(ui),
                        });
                }
            });

        if self.show_donate_modal {
            let mut open = self.show_donate_modal;
            let mut close_clicked = false;
            let mut copied_msg: Option<&'static str> = None;
            egui::Window::new("Ủng hộ nhà phát triển — PhuDong AI")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(360.0)
                .show(&ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Cảm ơn bạn đã sử dụng PhuDong Capture Studio!")
                                .strong()
                                .color(tokens.text_primary),
                        );
                        ui.label(
                            RichText::new("Quét mã VietQR bên dưới để ủng hộ tác giả phát triển phần mềm.")
                                .small()
                                .color(tokens.text_secondary),
                        );
                        ui.add_space(8.0);
                        if let Some(tex) = &self.donate_qr_tex {
                            let sz = tex.resolution_vec2();
                            let w = 240.0;
                            let h = if sz.x > 0.0 { w * sz.y / sz.x } else { w };
                            egui::Frame::default()
                                .fill(Color32::WHITE)
                                .stroke(Stroke::new(1.0, tokens.border_secondary))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(6))
                                .show(ui, |ui| {
                                    ui.image((tex.id(), Vec2::new(w, h)));
                                });
                        }
                    });
                    ui.add_space(10.0);
                    ant_card(ui, &tokens, |ui| {
                        egui::Grid::new("donate-info-grid")
                            .num_columns(3)
                            .spacing(Vec2::new(8.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new("Ngân hàng:").strong());
                                ui.label("MBBank");
                                ui.label("");
                                ui.end_row();

                                ui.label(RichText::new("Số tài khoản:").strong());
                                ui.label(RichText::new("0766771509").strong().color(tokens.primary));
                                if ui.small_button("Sao chép").clicked() {
                                    let _ = tools::copy_text_to_clipboard("0766771509");
                                    copied_msg = Some("Đã sao chép STK MBBank: 0766771509");
                                }
                                ui.end_row();

                                ui.label(RichText::new("Chủ tài khoản:").strong());
                                ui.label("Dong Minh Phu");
                                ui.label("");
                                ui.end_row();

                                ui.label(RichText::new("PayPal:").strong());
                                ui.label("minhphu1509@gmail.com");
                                if ui.small_button("Sao chép").clicked() {
                                    let _ = tools::copy_text_to_clipboard("minhphu1509@gmail.com");
                                    copied_msg = Some("Đã sao chép PayPal: minhphu1509@gmail.com");
                                }
                                ui.end_row();

                                ui.label(RichText::new("Ví MoMo:").strong());
                                ui.label("0766771509");
                                if ui.small_button("Sao chép").clicked() {
                                    let _ = tools::copy_text_to_clipboard("0766771509");
                                    copied_msg = Some("Đã sao chép Ví MoMo: 0766771509");
                                }
                                ui.end_row();
                            });
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Bản quyền: PhuDong AI - 0766771509")
                                .small()
                                .color(tokens.text_tertiary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Đóng").clicked() {
                                close_clicked = true;
                            }
                        });
                    });
                });
            if let Some(msg) = copied_msg {
                self.set_status(msg);
            }
            self.show_donate_modal = open && !close_clicked;
        }

        if self.page == Page::Editor && !ctx.egui_wants_keyboard_input() {
            let (undo_pressed, redo_pressed, copy_pressed, paste_pressed, delete_pressed, zoom_delta, ctrl_scroll_y) =
                ui.input(|i| {
                    let ctrl = i.modifiers.ctrl;
                    let shift = i.modifiers.shift;
                    let redo = ctrl && ((shift && i.key_pressed(Key::Z)) || i.key_pressed(Key::Y));
                    let undo = ctrl && !shift && i.key_pressed(Key::Z);
                    let copy = ctrl && i.key_pressed(Key::C);
                    let paste = ctrl && i.key_pressed(Key::V);
                    let del = i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace);
                    let zd = i.zoom_delta();
                    let sy = if ctrl { i.smooth_scroll_delta.y } else { 0.0 };
                    (undo, redo, copy, paste, del, zd, sy)
                });
            if redo_pressed {
                self.redo();
            } else if undo_pressed {
                self.undo();
            }
            if copy_pressed
                && let Some(img) = self.export_image()
            {
                match tools::copy_image_to_clipboard(&img) {
                    Ok(()) => self.set_status("Đã sao chép ảnh vào clipboard (Ctrl+C)"),
                    Err(e) => self.set_error(format!("Clipboard lỗi: {e:#}")),
                }
            }
            if paste_pressed {
                self.paste_image_from_clipboard();
            }
            if delete_pressed
                && let Some(idx) = self.selected_ann.take()
                && idx < self.annotations.len()
            {
                let removed = self.annotations.remove(idx);
                self.redo_annotations.push(removed);
                self.drag_ann_last = None;
                self.resize_ann_corner = None;
                self.annotations_dirty = true;
                self.preview_dirty = true;
                self.set_status("Đã xóa chú thích đang chọn");
            }
            if self.current_image.is_some() {
                if (zoom_delta - 1.0).abs() > 0.001 {
                    let base = self.preview_zoom.unwrap_or(self.last_fit_scale);
                    self.preview_zoom = Some((base * zoom_delta).clamp(0.25, 4.0));
                } else if ctrl_scroll_y.abs() > 0.5 {
                    let base = self.preview_zoom.unwrap_or(self.last_fit_scale);
                    let factor = if ctrl_scroll_y > 0.0 { 1.1 } else { 1.0 / 1.1 };
                    self.preview_zoom = Some((base * factor).clamp(0.25, 4.0));
                }
            }
        }
        if self.page == Page::Editor
            && self.current_image.is_some()
            && ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S))
        {
            match self.export_to_file() {
                Ok(path) => self.set_status(format!("Đã lưu {}", path.display())),
                Err(e) => self.set_error(format!("Lưu lỗi: {e:#}")),
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_webcam_preview();
        if let Some(h) = self.pending_webcam_stop.take() {
            h.stop();
        }
        if let Some(rec) = self.recorder.take() {
            let _ = rec.stop();
        }
    }
}

impl Drop for CaptureApp {
    fn drop(&mut self) {
        self.stop_webcam_preview();
        if let Some(h) = self.pending_webcam_stop.take() {
            h.stop();
        }
    }
}
