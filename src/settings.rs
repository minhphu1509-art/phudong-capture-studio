use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
    Bmp,
}
impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG (không mất dữ liệu)",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP (không mất dữ liệu)",
            Self::Bmp => "BMP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoFormat {
    Mp4,
    WebM,
    Gif,
}
impl VideoFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::WebM => "webm",
            Self::Gif => "gif",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (H.264)",
            Self::WebM => "WebM (VP9)",
            Self::Gif => "GIF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoQuality {
    Sharp,
    Balanced,
    Compact,
}
impl VideoQuality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sharp => "Sắc nét (khuyên dùng)",
            Self::Balanced => "Cân bằng",
            Self::Compact => "Dung lượng nhẹ",
        }
    }
    pub const ALL: [Self; 3] = [Self::Sharp, Self::Balanced, Self::Compact];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameStyle {
    None,
    Solid,
    Gradient,
    Neon,
    Glass,
    Polaroid,
}
impl FrameStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Không khung",
            Self::Solid => "Khung màu",
            Self::Gradient => "Gradient",
            Self::Neon => "Neon phát sáng",
            Self::Glass => "Kính / bóng đổ",
            Self::Polaroid => "Polaroid",
        }
    }
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Solid,
        Self::Gradient,
        Self::Neon,
        Self::Glass,
        Self::Polaroid,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WebcamPosition {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}
impl WebcamPosition {
    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Trên trái",
            Self::TopRight => "Trên phải",
            Self::BottomLeft => "Dưới trái",
            Self::BottomRight => "Dưới phải",
        }
    }
    pub fn overlay_expr(self) -> &'static str {
        match self {
            Self::TopLeft => "24:24",
            Self::TopRight => "W-w-24:24",
            Self::BottomLeft => "24:H-h-24",
            Self::BottomRight => "W-w-24:H-h-24",
        }
    }
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];
}

fn default_output_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|d| d.picture_dir().map(|p| p.join("PhuDong Capture")))
        .unwrap_or_else(|| PathBuf::from("PhuDong Capture"))
}

fn default_video_output_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|d| d.video_dir().map(|p| p.join("PhuDong Capture")))
        .unwrap_or_else(default_output_dir)
}

fn default_hotkey_region() -> String {
    "PrintScreen".into()
}

fn default_hotkey_full() -> String {
    "Ctrl+PrintScreen".into()
}

fn default_hotkey_window() -> String {
    "Alt+PrintScreen".into()
}

fn default_hotkey_record() -> String {
    "Shift+PrintScreen".into()
}

fn default_hotkey_pause() -> String {
    "Ctrl+Shift+P".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(default)]
    pub settings_version: u32,
    pub output_dir: PathBuf,
    #[serde(default = "default_video_output_dir")]
    pub video_output_dir: PathBuf,
    pub image_format: ImageFormat,
    pub jpeg_quality: u8,
    pub filename_pattern: String,
    pub delay_seconds: u32,
    pub hide_app_before_capture: bool,
    pub copy_after_capture: bool,
    pub save_after_capture: bool,
    pub open_editor_after_capture: bool,
    pub dark_mode: bool,
    pub accent: [u8; 3],
    pub frame_style: FrameStyle,
    pub frame_color: [u8; 3],
    pub frame_color_2: [u8; 3],
    pub frame_width: u32,
    pub frame_padding: u32,
    pub corner_radius: u32,
    pub watermark: String,
    pub video_format: VideoFormat,
    pub video_quality: VideoQuality,
    pub video_fps: u32,
    pub video_bitrate_kbps: u32,
    pub use_hw_encoder: bool,
    pub countdown_seconds: u32,
    pub cursor_highlight: bool,
    pub click_ripple: bool,
    pub keystroke_hud: bool,
    pub auto_zoom: bool,
    pub video_frame_enabled: bool,
    pub audio_enabled: bool,
    pub audio_device: String,
    pub audio_2_enabled: bool,
    pub audio_device_2: String,
    pub webcam_enabled: bool,
    pub webcam_device: String,
    pub webcam_width: u32,
    pub webcam_position: WebcamPosition,
    pub webcam_round: bool,
    pub webcam_mirror: bool,
    pub webcam_border: bool,
    pub ffmpeg_path: String,
    pub autostart: bool,
    pub minimize_to_tray: bool,
    pub last_region: Option<[u32; 4]>,
    #[serde(default = "default_hotkey_region")]
    pub hotkey_region: String,
    #[serde(default = "default_hotkey_full")]
    pub hotkey_full: String,
    #[serde(default = "default_hotkey_window")]
    pub hotkey_window: String,
    #[serde(default = "default_hotkey_record")]
    pub hotkey_record: String,
    #[serde(default = "default_hotkey_pause")]
    pub hotkey_pause: String,
}

impl Default for Settings {
    fn default() -> Self {
        let output_dir = default_output_dir();
        let video_output_dir = default_video_output_dir();
        Self {
            settings_version: 2,
            output_dir,
            video_output_dir,
            image_format: ImageFormat::Png,
            jpeg_quality: 96,
            filename_pattern: "PhuDong_{date}_{time}".into(),
            delay_seconds: 0,
            hide_app_before_capture: true,
            copy_after_capture: true,
            save_after_capture: false,
            open_editor_after_capture: true,
            dark_mode: false,
            accent: [22, 119, 255],
            frame_style: FrameStyle::None,
            frame_color: [255, 122, 26],
            frame_color_2: [124, 58, 237],
            frame_width: 0,
            frame_padding: 36,
            corner_radius: 18,
            watermark: "PhuDong AI".into(),
            video_format: VideoFormat::Mp4,
            video_quality: VideoQuality::Sharp,
            video_fps: 30,
            video_bitrate_kbps: 12000,
            use_hw_encoder: false,
            countdown_seconds: 3,
            cursor_highlight: true,
            click_ripple: true,
            keystroke_hud: false,
            auto_zoom: false,
            video_frame_enabled: false,
            audio_enabled: false,
            audio_device: String::new(),
            audio_2_enabled: false,
            audio_device_2: String::new(),
            webcam_enabled: false,
            webcam_device: String::new(),
            webcam_width: 320,
            webcam_position: WebcamPosition::BottomRight,
            webcam_round: true,
            webcam_mirror: true,
            webcam_border: true,
            ffmpeg_path: String::new(),
            autostart: false,
            minimize_to_tray: true,
            last_region: None,
            hotkey_region: default_hotkey_region(),
            hotkey_full: default_hotkey_full(),
            hotkey_window: default_hotkey_window(),
            hotkey_record: default_hotkey_record(),
            hotkey_pause: default_hotkey_pause(),
        }
    }
}

impl Settings {
    pub fn config_path() -> PathBuf {
        directories::ProjectDirs::from("vn", "PhuDong", "CaptureStudio")
            .map(|d| d.config_dir().join("settings.json"))
            .unwrap_or_else(|| PathBuf::from("settings.json"))
    }
    pub fn load() -> Self {
        let mut settings: Self = std::fs::read_to_string(Self::config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if settings.migrate() {
            let _ = settings.save();
        }
        settings.normalize();
        settings
    }

    /// One-time migration for v1.0 settings. The old release enabled a
    /// gradient frame by default; v1.1 deliberately starts borderless so a
    /// capture is pixel-identical until the user explicitly adds a frame.
    pub fn migrate(&mut self) -> bool {
        if self.settings_version >= 2 {
            return false;
        }
        self.frame_style = FrameStyle::None;
        self.frame_width = 0;
        self.jpeg_quality = self.jpeg_quality.max(96);
        self.video_quality = VideoQuality::Sharp;
        self.video_bitrate_kbps = self.video_bitrate_kbps.max(12_000);
        self.settings_version = 2;
        true
    }

    pub fn normalize(&mut self) {
        self.jpeg_quality = self.jpeg_quality.clamp(40, 100);
        self.frame_width = self.frame_width.min(64);
        self.frame_padding = self.frame_padding.min(200);
        self.corner_radius = self.corner_radius.min(120);
        self.video_fps = self.video_fps.clamp(1, 120);
        self.video_bitrate_kbps = self.video_bitrate_kbps.clamp(500, 80_000);
        self.webcam_width = self.webcam_width.clamp(160, 1280);
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
    fn build_output_path(&self, dir: &Path, kind: &str, extension: &str) -> PathBuf {
        let now = chrono::Local::now();
        let mut name = self
            .filename_pattern
            .replace("{date}", &now.format("%Y-%m-%d").to_string())
            .replace("{time}", &now.format("%H-%M-%S").to_string())
            .replace("{kind}", kind);
        if name.trim().is_empty() {
            name = format!("PhuDong_{}", now.format("%Y%m%d_%H%M%S"));
        }
        let safe: String = name
            .chars()
            .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
            .collect();
        let mut path = dir.join(format!("{safe}.{extension}"));
        let mut i = 2;
        while path.exists() {
            path = dir.join(format!("{safe}_{i}.{extension}"));
            i += 1;
        }
        path
    }
    pub fn output_path(&self, kind: &str, extension: &str) -> PathBuf {
        self.build_output_path(&self.output_dir, kind, extension)
    }
    pub fn video_output_path(&self, kind: &str, extension: &str) -> PathBuf {
        let dir = if self.video_output_dir.as_os_str().is_empty() {
            &self.output_dir
        } else {
            &self.video_output_dir
        };
        self.build_output_path(dir, kind, extension)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_borderless_and_sharp() {
        let s = Settings::default();
        assert_eq!(s.frame_style, FrameStyle::None);
        assert_eq!(s.frame_width, 0);
        assert_eq!(s.image_format, ImageFormat::Png);
        assert!(s.jpeg_quality >= 96);
        assert_eq!(s.video_quality, VideoQuality::Sharp);
    }

    #[test]
    fn v1_settings_migrate_to_borderless() {
        let mut s: Settings = serde_json::from_str(
            r#"{"frame_style":"Gradient","frame_width":6,"jpeg_quality":92,"video_bitrate_kbps":8000}"#,
        )
        .unwrap();
        assert!(s.migrate());
        assert_eq!(s.frame_style, FrameStyle::None);
        assert_eq!(s.frame_width, 0);
        assert_eq!(s.jpeg_quality, 96);
        assert_eq!(s.video_quality, VideoQuality::Sharp);
        assert!(!s.migrate());
    }

    #[test]
    fn video_output_dir_defaults_and_falls_back_when_empty() {
        let s: Settings = serde_json::from_str(r#"{"output_dir":"C:\\Pics"}"#).unwrap();
        assert!(!s.video_output_dir.as_os_str().is_empty());
        let vp = s.video_output_path("video", "mp4");
        assert_eq!(vp.parent(), Some(s.video_output_dir.as_path()));

        let mut s2 = s;
        s2.video_output_dir = PathBuf::new();
        let vp2 = s2.video_output_path("video", "mp4");
        assert_eq!(vp2.parent(), Some(s2.output_dir.as_path()));
    }

    #[test]
    fn hotkey_defaults_deserialize_from_legacy_json() {
        let s: Settings = serde_json::from_str(r#"{"dark_mode":true}"#).unwrap();
        assert_eq!(s.hotkey_region, "PrintScreen");
        assert_eq!(s.hotkey_full, "Ctrl+PrintScreen");
        assert_eq!(s.hotkey_window, "Alt+PrintScreen");
        assert_eq!(s.hotkey_record, "Shift+PrintScreen");
        assert_eq!(s.hotkey_pause, "Ctrl+Shift+P");
    }
}
