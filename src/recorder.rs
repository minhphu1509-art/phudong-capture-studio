use crate::geometry::Rect;
use crate::settings::{VideoFormat, VideoQuality, WebcamPosition};
use anyhow::{Context, Result, bail};
use image::RgbaImage;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RecordConfig {
    pub monitor_index: usize,
    pub monitor_origin: (i32, i32),
    pub region: Option<Rect>,
    pub fps: u32,
    pub format: VideoFormat,
    pub quality: VideoQuality,
    pub bitrate_kbps: u32,
    pub use_hw_encoder: bool,
    pub output: PathBuf,
    pub ffmpeg_path: String,
    pub audio_device: Option<String>,
    pub audio_device_2: Option<String>,
    pub webcam_device: Option<String>,
    pub webcam_width: u32,
    pub webcam_position: WebcamPosition,
    pub webcam_round: bool,
    pub webcam_mirror: bool,
    pub webcam_border: bool,
    pub webcam_only: bool,
    pub cursor_highlight: bool,
    pub click_ripple: bool,
    pub keystroke_hud: bool,
    pub auto_zoom: bool,
    pub video_frame_color: Option<[u8; 3]>,
}

#[derive(Debug, Default, Clone)]
pub struct RecordStats {
    pub frames: u64,
    pub width: u32,
    pub height: u32,
    pub dropped: u64,
}

pub struct RecorderHandle {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    supports_pause: bool,
    pub stats: Arc<Mutex<RecordStats>>,
    pub live_webcam: Arc<Mutex<Option<RgbaImage>>>,
    pub has_webcam: bool,
    laser_enabled: Arc<AtomicBool>,
    pub output: PathBuf,
    started: Instant,
    paused_total: Arc<Mutex<Duration>>,
    pause_started: Option<Instant>,
    thread: Option<std::thread::JoinHandle<Result<PathBuf>>>,
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl RecorderHandle {
    pub fn elapsed(&self) -> Duration {
        let paused = *lock_or_recover(&self.paused_total)
            + self.pause_started.map(|t| t.elapsed()).unwrap_or_default();
        self.started.elapsed().saturating_sub(paused)
    }
    pub fn supports_pause(&self) -> bool {
        self.supports_pause
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| t.is_finished())
    }
    pub fn is_laser_enabled(&self) -> bool {
        self.laser_enabled.load(Ordering::Relaxed)
    }
    pub fn toggle_laser(&self) {
        self.laser_enabled.fetch_xor(true, Ordering::Relaxed);
    }
    pub fn toggle_pause(&mut self) {
        if !self.supports_pause() {
            return;
        }
        if self.is_paused() {
            if let Some(t) = self.pause_started.take() {
                *lock_or_recover(&self.paused_total) += t.elapsed();
            }
            self.paused.store(false, Ordering::Relaxed);
        } else {
            self.pause_started = Some(Instant::now());
            self.paused.store(true, Ordering::Relaxed);
        }
    }
    pub fn stop(mut self) -> Result<PathBuf> {
        self.stop.store(true, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
        match self.thread.take() {
            Some(t) => t
                .join()
                .map_err(|_| anyhow::anyhow!("Luồng quay video bị lỗi"))?,
            None => Ok(self.output.clone()),
        }
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
    }
}

fn wait_child_with_timeout(child: &mut Child, timeout: Duration) -> Result<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().context("Không kiểm tra được trạng thái FFmpeg")? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return child.wait().context("FFmpeg không kết thúc được sau khi buộc dừng");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(target_os = "windows")]
struct TimerResolutionGuard;

#[cfg(target_os = "windows")]
impl TimerResolutionGuard {
    fn new() -> Self {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(uPeriod: u32) -> u32;
        }
        unsafe {
            let _ = timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(target_os = "windows")]
impl Drop for TimerResolutionGuard {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeEndPeriod(uPeriod: u32) -> u32;
        }
        unsafe {
            let _ = timeEndPeriod(1);
        }
    }
}

fn sleep_until_precise(deadline: Instant) {
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem = deadline - now;
        if rem > Duration::from_millis(2) {
            std::thread::sleep(rem - Duration::from_millis(1));
        } else {
            std::thread::yield_now();
        }
    }
}

pub fn find_ffmpeg(configured: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if !configured.trim().is_empty() {
        candidates.push(PathBuf::from(configured.trim()));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("ffmpeg.exe"));
        candidates.push(dir.join("ffmpeg"));
        candidates.push(dir.join("tools").join("ffmpeg.exe"));
    }
    candidates.push(PathBuf::from("ffmpeg"));
    candidates.into_iter().find(|p| {
        hidden_command(p)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

pub fn ffmpeg_version(configured: &str) -> Option<String> {
    let path = find_ffmpeg(configured)?;
    let out = hidden_command(path).arg("-version").output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(|s| s.to_string())
}

fn parse_dshow_devices(text: &str) -> (Vec<String>, Vec<String>) {
    let mut video = Vec::new();
    let mut audio = Vec::new();
    let mut section = "";
    for line in text.lines() {
        let lower = line.to_lowercase();
        if lower.contains("directshow video devices") {
            section = "video";
            continue;
        }
        if lower.contains("directshow audio devices") {
            section = "audio";
            continue;
        }
        if lower.contains("alternative name") {
            continue;
        }
        if let Some(start) = line.find('"')
            && let Some(end) = line[start + 1..].find('"')
        {
            let name = line[start + 1..start + 1 + end].to_string();
            let after = line[start + 1 + end + 1..].to_lowercase();
            if after.contains("(video)") {
                video.push(name);
            } else if after.contains("(audio)") {
                audio.push(name);
            } else {
                match section {
                    "video" => video.push(name),
                    "audio" => audio.push(name),
                    _ => {}
                }
            }
        }
    }
    (video, audio)
}

/// Parse `ffmpeg -list_devices` (Windows DirectShow) output.
pub fn list_dshow_devices(configured: &str) -> Result<(Vec<String>, Vec<String>)> {
    let ffmpeg = find_ffmpeg(configured).context("Chưa tìm thấy FFmpeg")?;
    let out = hidden_command(ffmpeg)
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .output()
        .context("Không chạy được FFmpeg để liệt kê thiết bị")?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(parse_dshow_devices(&text))
}

fn draw_cursor_highlight(raw: &mut [u8], width: u32, height: u32, cx: i32, cy: i32) {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if width == 0 || height == 0 || raw.len() < expected {
        return;
    }
    let r = 26i32;
    let pad = r + 4;
    let x0 = (cx - pad).max(0);
    let y0 = (cy - pad).max(0);
    let x1 = (cx + pad).min(width as i32 - 1);
    let y1 = (cy + pad).min(height as i32 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let outer_sq = (r + 4) * (r + 4);
    let inner_ring_sq = (r - 4) * (r - 4);
    let dot_sq = 5 * 5;
    for y in y0..=y1 {
        let dy = y - cy;
        let dy2 = dy * dy;
        let row = (y as u32 * width) as usize;
        for x in x0..=x1 {
            let dx = x - cx;
            let d2 = dx * dx + dy2;
            if d2 > outer_sq || (d2 < inner_ring_sq && d2 > dot_sq) {
                continue;
            }
            let d = (d2 as f32).sqrt();
            let ring = (3.5 - (d - r as f32).abs()).clamp(0.0, 1.0);
            let dot = (4.5 - d).clamp(0.0, 1.0);
            let (color, coverage) = if ring >= dot {
                ([255, 122, 26], ring)
            } else {
                ([255, 255, 255], dot)
            };
            if coverage > 0.0 {
                let idx = (row + x as usize) * 4;
                let inv = 1.0 - coverage;
                raw[idx] = (color[0] as f32 * coverage + raw[idx] as f32 * inv).round() as u8;
                raw[idx + 1] =
                    (color[1] as f32 * coverage + raw[idx + 1] as f32 * inv).round() as u8;
                raw[idx + 2] =
                    (color[2] as f32 * coverage + raw[idx + 2] as f32 * inv).round() as u8;
                raw[idx + 3] = 255;
            }
        }
    }
}

fn draw_click_ripple(
    raw: &mut [u8],
    width: u32,
    height: u32,
    cx: i32,
    cy: i32,
    progress: f32,
    color: [u8; 3],
) {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if width == 0 || height == 0 || raw.len() < expected {
        return;
    }
    let radius = 10.0 + progress * 36.0;
    let fade = (1.0 - progress).clamp(0.0, 1.0);
    let r_i = radius.ceil() as i32 + 4;
    let x0 = (cx - r_i).max(0);
    let y0 = (cy - r_i).max(0);
    let x1 = (cx + r_i).min(width as i32 - 1);
    let y1 = (cy + r_i).min(height as i32 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let min_r = (radius - 3.0).max(0.0);
    let max_r = radius + 3.0;
    let min_sq = (min_r * min_r) as i32;
    let max_sq = (max_r * max_r).ceil() as i32;
    let fade_scale = fade * 0.85;
    for y in y0..=y1 {
        let dy = y - cy;
        let dy2 = dy * dy;
        let row = (y as u32 * width) as usize;
        for x in x0..=x1 {
            let dx = x - cx;
            let d2 = dx * dx + dy2;
            if d2 < min_sq || d2 > max_sq {
                continue;
            }
            let d = (d2 as f32).sqrt();
            let ring = (2.6 - (d - radius).abs()).clamp(0.0, 1.0) * fade_scale;
            if ring > 0.01 {
                let idx = (row + x as usize) * 4;
                let inv = 1.0 - ring;
                raw[idx] = (color[0] as f32 * ring + raw[idx] as f32 * inv).round() as u8;
                raw[idx + 1] = (color[1] as f32 * ring + raw[idx + 1] as f32 * inv).round() as u8;
                raw[idx + 2] = (color[2] as f32 * ring + raw[idx + 2] as f32 * inv).round() as u8;
                raw[idx + 3] = 255;
            }
        }
    }
}

fn draw_laser_trail(raw: &mut [u8], width: u32, height: u32, points: &[(f32, f32, f32)]) {
    if width == 0 || height == 0 || points.is_empty() || raw.len() < (width as usize * height as usize * 4) {
        return;
    }
    let w_max = width as i32 - 1;
    let h_max = height as i32 - 1;
    let blend_px = |raw: &mut [u8], idx: usize, col: [f32; 3], alpha: f32| {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.005 {
            return;
        }
        let inv = 1.0 - a;
        raw[idx] = (col[0] * a + raw[idx] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        raw[idx + 1] = (col[1] * a + raw[idx + 1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        raw[idx + 2] = (col[2] * a + raw[idx + 2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        raw[idx + 3] = 255;
    };

    for seg in points.windows(2) {
        let (x0, y0, l0) = seg[0];
        let (x1, y1, l1) = seg[1];
        let max_life = l0.max(l1);
        if max_life <= 0.01 {
            continue;
        }
        let outer_pad = (4.0 + 9.0 * max_life).ceil() as i32;
        let bx0 = (x0.min(x1).floor() as i32 - outer_pad).max(0);
        let by0 = (y0.min(y1).floor() as i32 - outer_pad).max(0);
        let bx1 = (x0.max(x1).ceil() as i32 + outer_pad).min(w_max);
        let by1 = (y0.max(y1).ceil() as i32 + outer_pad).min(h_max);
        if bx0 > bx1 || by0 > by1 {
            continue;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = dx * dx + dy * dy;
        for y in by0..=by1 {
            let py = y as f32;
            let row = (y as u32 * width) as usize;
            for x in bx0..=bx1 {
                let px = x as f32;
                let t = if len_sq > 1e-4 {
                    (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = x0 + dx * t;
                let cy = y0 + dy * t;
                let dist = ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt();
                let life = (l0 + (l1 - l0) * t).clamp(0.0, 1.0);
                let core_r = 2.0 + 2.8 * life;
                let outer_r = core_r + 7.0 * life;
                if dist >= outer_r {
                    continue;
                }
                let idx = (row + x as usize) * 4;
                if dist < core_r {
                    let core_cov = (1.0 - dist / core_r).clamp(0.0, 1.0);
                    let r = 255.0;
                    let g = 75.0 + 160.0 * core_cov;
                    let b = 25.0 + 145.0 * core_cov;
                    blend_px(raw, idx, [r, g, b], life * 0.92);
                } else {
                    let g_t = ((outer_r - dist) / (outer_r - core_r)).clamp(0.0, 1.0);
                    let alpha = g_t * g_t * life * 0.65;
                    blend_px(raw, idx, [255.0, 48.0, 24.0], alpha);
                }
            }
        }
    }

    if let Some(&(hx, hy, hlife)) = points.last()
        && hlife > 0.01
    {
        let outer_r = 4.5 + 8.5 * hlife;
        let core_r = 2.8 + 2.6 * hlife;
        let pad = outer_r.ceil() as i32 + 1;
        let bx0 = (hx.floor() as i32 - pad).max(0);
        let by0 = (hy.floor() as i32 - pad).max(0);
        let bx1 = (hx.ceil() as i32 + pad).min(w_max);
        let by1 = (hy.ceil() as i32 + pad).min(h_max);
        for y in by0..=by1 {
            let dy = y as f32 - hy;
            let row = (y as u32 * width) as usize;
            for x in bx0..=bx1 {
                let dx = x as f32 - hx;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist >= outer_r {
                    continue;
                }
                let idx = (row + x as usize) * 4;
                if dist < core_r {
                    let core_cov = (1.0 - dist / core_r).clamp(0.0, 1.0);
                    blend_px(
                        raw,
                        idx,
                        [255.0, 110.0 + 145.0 * core_cov, 45.0 + 195.0 * core_cov],
                        hlife * 0.95,
                    );
                } else {
                    let g_t = ((outer_r - dist) / (outer_r - core_r)).clamp(0.0, 1.0);
                    blend_px(raw, idx, [255.0, 42.0, 20.0], g_t * g_t * hlife * 0.72);
                }
            }
        }
    }
}

fn composite_webcam(
    raw: &mut [u8],
    width: u32,
    height: u32,
    cam: &RgbaImage,
    position: WebcamPosition,
) {
    if width == 0 || height == 0 || raw.len() < (width as usize * height as usize * 4) {
        return;
    }
    let cw = cam.width() as i32;
    let ch = cam.height() as i32;
    if cw == 0 || ch == 0 {
        return;
    }
    let margin = 24i32;
    let (ox, oy) = match position {
        WebcamPosition::TopLeft => (margin, margin),
        WebcamPosition::TopRight => (width as i32 - cw - margin, margin),
        WebcamPosition::BottomLeft => (margin, height as i32 - ch - margin),
        WebcamPosition::BottomRight => (width as i32 - cw - margin, height as i32 - ch - margin),
    };
    let sx0 = (-ox).max(0);
    let sy0 = (-oy).max(0);
    let sx1 = (width as i32 - ox).min(cw);
    let sy1 = (height as i32 - oy).min(ch);
    if sx0 >= sx1 || sy0 >= sy1 {
        return;
    }
    let cam_raw = cam.as_raw();
    let cam_stride = cam.width() as usize * 4;
    let dst_stride = width as usize * 4;
    for sy in sy0..sy1 {
        let dy = (oy + sy) as usize;
        let src_row = (sy as usize) * cam_stride;
        let dst_row = dy * dst_stride;
        for sx in sx0..sx1 {
            let si = src_row + (sx as usize) * 4;
            let a = cam_raw[si + 3] as u32;
            if a == 0 {
                continue;
            }
            let dx = (ox + sx) as usize;
            let di = dst_row + dx * 4;
            if a == 255 {
                raw[di] = cam_raw[si];
                raw[di + 1] = cam_raw[si + 1];
                raw[di + 2] = cam_raw[si + 2];
                raw[di + 3] = 255;
            } else {
                let inv = 255 - a;
                raw[di] = ((cam_raw[si] as u32 * a + raw[di] as u32 * inv + 127) / 255) as u8;
                raw[di + 1] =
                    ((cam_raw[si + 1] as u32 * a + raw[di + 1] as u32 * inv + 127) / 255) as u8;
                raw[di + 2] =
                    ((cam_raw[si + 2] as u32 * a + raw[di + 2] as u32 * inv + 127) / 255) as u8;
                raw[di + 3] = 255;
            }
        }
    }
}

#[derive(Default)]
struct KeystrokeHudCache {
    label: String,
    frame_width: u32,
    pill: Option<RgbaImage>,
}

impl KeystrokeHudCache {
    fn render(&mut self, label: &str, frame_width: u32) -> Option<&RgbaImage> {
        if label.is_empty() || frame_width < 120 {
            return None;
        }
        if self.pill.is_none() || self.label != label || self.frame_width != frame_width {
            let font_size = 24.0f32;
            let tw = crate::effects::text_width(label, font_size, true);
            let pill_w = (tw + 36.0).min(frame_width as f32 - 32.0).max(1.0);
            let pill_h = 44.0f32;
            let bw = pill_w.ceil() as u32;
            let bh = pill_h.ceil() as u32;
            let radius = 12.0f32;
            let cx = pill_w * 0.5;
            let cy = pill_h * 0.5;

            let mut pill = RgbaImage::new(bw, bh);
            for y in 0..bh {
                for x in 0..bw {
                    let qx = (x as f32 + 0.5 - cx).abs() - (pill_w * 0.5 - radius);
                    let qy = (y as f32 + 0.5 - cy).abs() - (pill_h * 0.5 - radius);
                    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.01 {
                        let a = (cov * 0.82 * 255.0).round().clamp(0.0, 255.0) as u8;
                        pill.put_pixel(x, y, image::Rgba([20, 24, 32, a]));
                    }
                }
            }
            crate::effects::draw_text(
                &mut pill,
                (bw as f32 - tw) * 0.5,
                (bh as f32 - font_size) * 0.42,
                label,
                font_size,
                image::Rgba([255, 255, 255, 255]),
                true,
            );
            self.label.clear();
            self.label.push_str(label);
            self.frame_width = frame_width;
            self.pill = Some(pill);
        }
        self.pill.as_ref()
    }
}

fn composite_keystroke_hud(
    raw: &mut [u8],
    width: u32,
    height: u32,
    cache: &mut KeystrokeHudCache,
    label: &str,
) {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if label.is_empty() || width < 120 || height < 80 || raw.len() < expected {
        return;
    }
    let Some(pill) = cache.render(label, width) else {
        return;
    };
    let pw = pill.width();
    let ph = pill.height();
    let ix0 = ((width.saturating_sub(pw)) / 2).max(8);
    let iy0 = height.saturating_sub(ph + 32).max(8);
    let max_x = width.saturating_sub(ix0).min(pw);
    let max_y = height.saturating_sub(iy0).min(ph);
    let pill_raw = pill.as_raw();
    let pill_stride = pw as usize * 4;
    let dst_stride = width as usize * 4;
    for y in 0..max_y as usize {
        let src_row = y * pill_stride;
        let dst_row = (iy0 as usize + y) * dst_stride;
        for x in 0..max_x as usize {
            let si = src_row + x * 4;
            let a = pill_raw[si + 3] as u32;
            if a == 0 {
                continue;
            }
            let di = dst_row + (ix0 as usize + x) * 4;
            if a == 255 {
                raw[di] = pill_raw[si];
                raw[di + 1] = pill_raw[si + 1];
                raw[di + 2] = pill_raw[si + 2];
                raw[di + 3] = 255;
            } else {
                let inv = 255 - a;
                raw[di] = ((pill_raw[si] as u32 * a + raw[di] as u32 * inv + 127) / 255) as u8;
                raw[di + 1] =
                    ((pill_raw[si + 1] as u32 * a + raw[di + 1] as u32 * inv + 127) / 255) as u8;
                raw[di + 2] =
                    ((pill_raw[si + 2] as u32 * a + raw[di + 2] as u32 * inv + 127) / 255) as u8;
                raw[di + 3] = 255;
            }
        }
    }
}

const AUTO_ZOOM_TARGET: f32 = 1.38;
const AUTO_ZOOM_IN_SMOOTH_TIME: f32 = 0.45;
const AUTO_ZOOM_OUT_SMOOTH_TIME: f32 = 0.65;
const AUTO_ZOOM_MAX_ZOOM_SPEED: f32 = 1.2;
const AUTO_ZOOM_PAN_SMOOTH_TIME: f32 = 0.38;
const AUTO_ZOOM_HOLD_SECS: f32 = 3.0;
const AUTO_ZOOM_MOVE_EXTEND_SECS: f32 = 1.5;
const AUTO_ZOOM_DEADZONE_RATIO: f32 = 0.22;
const AUTO_ZOOM_BYPASS_EPSILON: f32 = 1.001;

/// Frame-rate-independent critically-damped spring (C1 smooth S-curve, zero overshoot,
/// explicit max speed cap) to avoid harsh 1st-order snap impulses and eye strain.
fn smooth_damp(
    current: f32,
    target: f32,
    velocity: &mut f32,
    smooth_time: f32,
    max_speed: f32,
    dt: f32,
) -> f32 {
    if dt <= 0.0 || !dt.is_finite() {
        return current;
    }
    let smooth_time = smooth_time.max(0.0001);
    let omega = 2.0 / smooth_time;
    let x = omega * dt;
    let exp = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);

    let mut change = current - target;
    let original_to = target;

    let max_change = max_speed * smooth_time;
    change = change.clamp(-max_change, max_change);
    let clamped_target = current - change;

    let temp = (*velocity + omega * change) * dt;
    *velocity = (*velocity - omega * temp) * exp;
    let mut output = clamped_target + (change + temp) * exp;

    if (original_to - current > 0.0) == (output > original_to) {
        output = original_to;
        *velocity = (output - original_to) / dt;
    }
    output
}

struct AutoZoomController {
    width: f32,
    height: f32,
    zoom: f32,
    zoom_vel: f32,
    cx: f32,
    cy: f32,
    vx: f32,
    vy: f32,
    target_cx: f32,
    target_cy: f32,
    hold_remaining: f32,
}

impl AutoZoomController {
    fn new(width: u32, height: u32) -> Self {
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        Self {
            width: w,
            height: h,
            zoom: 1.0,
            zoom_vel: 0.0,
            cx: w * 0.5,
            cy: h * 0.5,
            vx: 0.0,
            vy: 0.0,
            target_cx: w * 0.5,
            target_cy: h * 0.5,
            hold_remaining: 0.0,
        }
    }

    fn clamp_target_center(&self, x: f32, y: f32) -> (f32, f32) {
        let vw = (self.width / AUTO_ZOOM_TARGET).min(self.width);
        let vh = (self.height / AUTO_ZOOM_TARGET).min(self.height);
        let half_w = vw * 0.5;
        let half_h = vh * 0.5;
        (
            x.clamp(half_w, (self.width - half_w).max(half_w)),
            y.clamp(half_h, (self.height - half_h).max(half_h)),
        )
    }

    fn deadzone_extents(&self) -> (f32, f32) {
        let vw = self.width / AUTO_ZOOM_TARGET;
        let vh = self.height / AUTO_ZOOM_TARGET;
        (vw * AUTO_ZOOM_DEADZONE_RATIO, vh * AUTO_ZOOM_DEADZONE_RATIO)
    }

    fn on_click(&mut self, x: f32, y: f32) {
        let px = x.clamp(0.0, self.width);
        let py = y.clamp(0.0, self.height);
        let already_engaged = self.hold_remaining > 0.0 || self.zoom > AUTO_ZOOM_BYPASS_EPSILON;
        if already_engaged {
            let (dz_x, dz_y) = self.deadzone_extents();
            if (px - self.target_cx).abs() > dz_x || (py - self.target_cy).abs() > dz_y {
                let (nx, ny) = self.clamp_target_center(px, py);
                self.target_cx = nx;
                self.target_cy = ny;
            }
        } else {
            let (nx, ny) = self.clamp_target_center(px, py);
            self.target_cx = nx;
            self.target_cy = ny;
        }
        self.hold_remaining = AUTO_ZOOM_HOLD_SECS;
    }

    fn on_cursor_move(&mut self, x: f32, y: f32) {
        if self.hold_remaining <= 0.0 {
            return;
        }
        let px = x.clamp(0.0, self.width);
        let py = y.clamp(0.0, self.height);
        let (dz_x, dz_y) = self.deadzone_extents();
        let dx = px - self.target_cx;
        let dy = py - self.target_cy;
        let mut moved = false;
        let mut nx = self.target_cx;
        let mut ny = self.target_cy;
        if dx > dz_x {
            nx += dx - dz_x;
            moved = true;
        } else if dx < -dz_x {
            nx += dx + dz_x;
            moved = true;
        }
        if dy > dz_y {
            ny += dy - dz_y;
            moved = true;
        } else if dy < -dz_y {
            ny += dy + dz_y;
            moved = true;
        }
        if moved {
            let (cx, cy) = self.clamp_target_center(nx, ny);
            self.target_cx = cx;
            self.target_cy = cy;
            self.hold_remaining = self.hold_remaining.max(AUTO_ZOOM_MOVE_EXTEND_SECS);
        }
    }

    fn step(&mut self, dt: f32) -> (f32, f32, f32) {
        let dt = dt.clamp(0.0, 0.1);
        if self.hold_remaining > 0.0 {
            self.hold_remaining = (self.hold_remaining - dt).max(0.0);
        }
        let (tz, tx, ty, z_smooth) = if self.hold_remaining > 0.0 {
            (
                AUTO_ZOOM_TARGET,
                self.target_cx,
                self.target_cy,
                AUTO_ZOOM_IN_SMOOTH_TIME,
            )
        } else {
            (
                1.0,
                self.width * 0.5,
                self.height * 0.5,
                AUTO_ZOOM_OUT_SMOOTH_TIME,
            )
        };
        let max_pan_speed = 0.85 * self.width.max(self.height).max(1.0);
        self.zoom = smooth_damp(
            self.zoom,
            tz,
            &mut self.zoom_vel,
            z_smooth,
            AUTO_ZOOM_MAX_ZOOM_SPEED,
            dt,
        )
        .clamp(1.0, AUTO_ZOOM_TARGET);
        self.cx = smooth_damp(
            self.cx,
            tx,
            &mut self.vx,
            AUTO_ZOOM_PAN_SMOOTH_TIME,
            max_pan_speed,
            dt,
        );
        self.cy = smooth_damp(
            self.cy,
            ty,
            &mut self.vy,
            AUTO_ZOOM_PAN_SMOOTH_TIME,
            max_pan_speed,
            dt,
        );
        if tz <= 1.0 && self.zoom <= AUTO_ZOOM_BYPASS_EPSILON {
            self.zoom = 1.0;
            self.zoom_vel = 0.0;
        }
        (self.zoom, self.cx, self.cy)
    }

    fn is_active(&self) -> bool {
        self.zoom > AUTO_ZOOM_BYPASS_EPSILON
    }

    fn map_point(&self, px: i32, py: i32) -> (i32, i32) {
        if !self.is_active() {
            return (px, py);
        }
        let vw = (self.width / self.zoom).max(2.0);
        let vh = (self.height / self.zoom).max(2.0);
        let left = (self.cx - vw * 0.5).clamp(0.0, (self.width - vw).max(0.0));
        let top = (self.cy - vh * 0.5).clamp(0.0, (self.height - vh).max(0.0));
        (
            ((px as f32 - left) * self.zoom).round() as i32,
            ((py as f32 - top) * self.zoom).round() as i32,
        )
    }
}

fn apply_smooth_zoom_with_lut(
    src: &[u8],
    dst: &mut Vec<u8>,
    x_lut: &mut Vec<(usize, usize, u32)>,
    width: u32,
    height: u32,
    zoom: f32,
    cx: f32,
    cy: f32,
) {
    let w = width as usize;
    let h = height as usize;
    let expected = w.saturating_mul(h).saturating_mul(4);
    if w == 0 || h == 0 || src.len() < expected {
        return;
    }
    dst.resize(expected, 255);
    let zoom = zoom.max(1.0);
    let vw = (width as f32 / zoom).max(2.0);
    let vh = (height as f32 / zoom).max(2.0);
    let left = (cx - vw * 0.5).clamp(0.0, (width as f32 - vw).max(0.0));
    let top = (cy - vh * 0.5).clamp(0.0, (height as f32 - vh).max(0.0));
    let sx = vw / width as f32;
    let sy = vh / height as f32;
    let max_x = width - 1;
    let max_y = height - 1;
    let max_xf = max_x as f32;
    let max_yf = max_y as f32;

    // Precompute horizontal sample offsets and 8-bit fixed-point weights, reusing x_lut across frames.
    x_lut.clear();
    if x_lut.capacity() < w {
        x_lut.reserve(w - x_lut.capacity());
    }
    for x in 0..width {
        let fx = (left + (x as f32 + 0.5) * sx - 0.5).clamp(0.0, max_xf);
        let x0 = (fx as u32).min(max_x);
        let x1 = (x0 + 1).min(max_x);
        let wx = ((fx - x0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
        x_lut.push(((x0 as usize) * 4, (x1 as usize) * 4, wx));
    }

    let stride = w * 4;
    for y in 0..height {
        let fy = (top + (y as f32 + 0.5) * sy - 0.5).clamp(0.0, max_yf);
        let y0 = (fy as u32).min(max_y);
        let y1 = (y0 + 1).min(max_y);
        let wy = ((fy - y0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
        let iwy = 256 - wy;
        let row0 = &src[(y0 as usize) * stride..(y0 as usize + 1) * stride];
        let row1 = &src[(y1 as usize) * stride..(y1 as usize + 1) * stride];
        let drow = &mut dst[(y as usize) * stride..(y as usize + 1) * stride];
        for (x, &(o0, o1, wx)) in x_lut.iter().enumerate() {
            let iwx = 256 - wx;
            let di = x * 4;
            let t0 = row0[o0] as u32 * iwx + row0[o1] as u32 * wx;
            let b0 = row1[o0] as u32 * iwx + row1[o1] as u32 * wx;
            drow[di] = ((t0 * iwy + b0 * wy + 32_768) >> 16) as u8;

            let t1 = row0[o0 + 1] as u32 * iwx + row0[o1 + 1] as u32 * wx;
            let b1 = row1[o0 + 1] as u32 * iwx + row1[o1 + 1] as u32 * wx;
            drow[di + 1] = ((t1 * iwy + b1 * wy + 32_768) >> 16) as u8;

            let t2 = row0[o0 + 2] as u32 * iwx + row0[o1 + 2] as u32 * wx;
            let b2 = row1[o0 + 2] as u32 * iwx + row1[o1 + 2] as u32 * wx;
            drow[di + 2] = ((t2 * iwy + b2 * wy + 32_768) >> 16) as u8;

            drow[di + 3] = 255;
        }
    }
}

#[cfg(test)]
fn apply_smooth_zoom(
    src: &[u8],
    dst: &mut Vec<u8>,
    width: u32,
    height: u32,
    zoom: f32,
    cx: f32,
    cy: f32,
) {
    let mut x_lut = Vec::new();
    apply_smooth_zoom_with_lut(src, dst, &mut x_lut, width, height, zoom, cx, cy);
}

#[cfg(target_os = "windows")]
fn poll_cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()? };
    Some((pt.x, pt.y))
}

#[cfg(target_os = "windows")]
fn poll_mouse_buttons() -> (bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    unsafe {
        let l = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
        let r = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
        (l, r)
    }
}

#[cfg(not(target_os = "windows"))]
fn poll_mouse_buttons() -> (bool, bool) {
    (false, false)
}

#[cfg(target_os = "windows")]
fn poll_pressed_key_label() -> Option<String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
    };
    let down = |vk: i32| unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
    let ctrl = down(VK_CONTROL.0 as i32);
    let alt = down(VK_MENU.0 as i32);
    let shift = down(VK_SHIFT.0 as i32);
    let mut main_key: Option<String> = None;
    for vk in 0x41..=0x5Ai32 {
        if down(vk) {
            main_key = Some((vk as u8 as char).to_string());
            break;
        }
    }
    if main_key.is_none() {
        for vk in 0x30..=0x39i32 {
            if down(vk) {
                main_key = Some((vk as u8 as char).to_string());
                break;
            }
        }
    }
    if main_key.is_none() {
        for (vk, name) in [
            (VK_RETURN.0 as i32, "Enter"),
            (VK_ESCAPE.0 as i32, "Esc"),
            (VK_TAB.0 as i32, "Tab"),
            (VK_SPACE.0 as i32, "Space"),
        ] {
            if down(vk) {
                main_key = Some(name.to_string());
                break;
            }
        }
    }
    let key = main_key?;
    if !ctrl && !alt && key.len() == 1 {
        // Avoid spamming HUD on normal typing; show shortcuts or special keys.
        return None;
    }
    let mut parts = Vec::new();
    if ctrl {
        parts.push("Ctrl".to_string());
    }
    if alt {
        parts.push("Alt".to_string());
    }
    if shift {
        parts.push("Shift".to_string());
    }
    parts.push(key);
    Some(parts.join(" + "))
}

#[cfg(not(target_os = "windows"))]
fn poll_pressed_key_label() -> Option<String> {
    None
}

fn probe_hw_h264_encoder(ffmpeg: &Path, encoder: &str) -> bool {
    hidden_command(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=256x256:r=1:d=0.1",
            "-frames:v",
            "1",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn detect_hw_h264_encoder(ffmpeg: &Path) -> Option<&'static str> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<&'static str>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(&cached) = guard.get(ffmpeg)
    {
        return cached;
    }
    let detected = (|| {
        let out = hidden_command(ffmpeg)
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        ["h264_nvenc", "h264_qsv", "h264_amf"]
            .into_iter()
            .find(|&enc| text.contains(enc) && probe_hw_h264_encoder(ffmpeg, enc))
    })();
    if let Ok(mut guard) = cache.lock() {
        guard.insert(ffmpeg.to_path_buf(), detected);
    }
    detected
}

fn encoder_args(cfg: &RecordConfig, hw_encoder: Option<&str>) -> Vec<String> {
    let bitrate = format!("{}k", cfg.bitrate_kbps);
    let gop = cfg.fps.max(1).saturating_mul(2).to_string();
    match cfg.format {
        VideoFormat::Mp4 => {
            if let Some(enc) = hw_encoder {
                return vec![
                    "-c:v".into(),
                    enc.into(),
                    "-b:v".into(),
                    bitrate.clone(),
                    "-maxrate".into(),
                    bitrate,
                    "-bufsize".into(),
                    format!("{}k", cfg.bitrate_kbps.saturating_mul(2)),
                    "-g".into(),
                    gop,
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                    "-movflags".into(),
                    "+faststart".into(),
                ];
            }
            let (preset, crf) = match cfg.quality {
                VideoQuality::Sharp => ("veryfast", "16"),
                VideoQuality::Balanced => ("superfast", "20"),
                VideoQuality::Compact => ("ultrafast", "24"),
            };
            vec![
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                preset.into(),
                "-tune".into(),
                "zerolatency".into(),
                "-profile:v".into(),
                "high".into(),
                "-crf".into(),
                crf.into(),
                "-g".into(),
                gop,
                "-maxrate".into(),
                bitrate.clone(),
                "-bufsize".into(),
                format!("{}k", cfg.bitrate_kbps.saturating_mul(2)),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "bt709".into(),
                "-colorspace".into(),
                "bt709".into(),
                "-movflags".into(),
                "+faststart".into(),
            ]
        }
        VideoFormat::WebM => {
            let (deadline, cpu_used, crf) = match cfg.quality {
                VideoQuality::Sharp => ("realtime", "5", "20"),
                VideoQuality::Balanced => ("realtime", "6", "24"),
                VideoQuality::Compact => ("realtime", "8", "30"),
            };
            vec![
                "-c:v".into(),
                "libvpx-vp9".into(),
                "-deadline".into(),
                deadline.into(),
                "-cpu-used".into(),
                cpu_used.into(),
                "-row-mt".into(),
                "1".into(),
                "-tile-columns".into(),
                "2".into(),
                "-crf".into(),
                crf.into(),
                "-b:v".into(),
                bitrate,
                "-g".into(),
                gop,
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "bt709".into(),
                "-colorspace".into(),
                "bt709".into(),
            ]
        }
        VideoFormat::Gif => Vec::new(),
    }
}

fn spawn_ffmpeg(ffmpeg: &Path, cfg: &RecordConfig, width: u32, height: u32) -> Result<Child> {
    if let Some(parent) = cfg.output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut cmd = hidden_command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-fflags", "+nobuffer"])
        .args(["-f", "rawvideo", "-pixel_format", "rgba"])
        .arg("-video_size")
        .arg(format!("{width}x{height}"))
        .arg("-framerate")
        .arg(cfg.fps.to_string())
        .args(["-i", "pipe:0"]);
    let mut input_index = 1usize;
    let mut audio_indices: Vec<usize> = Vec::new();
    let mut webcam_index = None;
    if let Some(device) = cfg.webcam_device.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        #[cfg(target_os = "windows")]
        cmd.args(["-f", "dshow", "-rtbufsize", "100M", "-i", &format!("video={device}")]);
        #[cfg(not(target_os = "windows"))]
        cmd.args(["-f", "v4l2", "-i", device]);
        webcam_index = Some(input_index);
        input_index += 1;
    }
    for dev in [&cfg.audio_device, &cfg.audio_device_2] {
        if let Some(device) = dev.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            #[cfg(target_os = "windows")]
            cmd.args(["-f", "dshow", "-rtbufsize", "100M", "-i", &format!("audio={device}")]);
            #[cfg(not(target_os = "windows"))]
            cmd.args(["-f", "pulse", "-i", device]);
            audio_indices.push(input_index);
            input_index += 1;
        }
    }
    let frame_pad = if let Some([r, g, b]) = cfg.video_frame_color {
        format!("pad=iw+56:ih+56:28:28:color=#{r:02X}{g:02X}{b:02X},")
    } else {
        String::new()
    };
    let even = format!("{frame_pad}pad=ceil(iw/2)*2:ceil(ih/2)*2,setsar=1,format=yuv420p");
    let mut filter_parts: Vec<String> = Vec::new();
    let video_map: String;
    if let Some(wi) = webcam_index {
        let w = cfg.webcam_width.max(160);
        let pos = cfg.webcam_position.overlay_expr();
        let flip = if cfg.webcam_mirror { "hflip," } else { "" };
        // Build circular mask (and optional border ring) as 1-frame static images so `geq`
        // evaluates once at startup instead of per-pixel on every video frame.
        let cam_chain = if cfg.webcam_round {
            let mask = format!(
                "color=c=white:s={w}x{w}:r=1,trim=end_frame=1,format=gray,geq=lum='if(lte((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2)*(min(W,H)/2)),255,0)'[mask]"
            );
            if cfg.webcam_border {
                let ring = format!(
                    "color=c=black@0:s={w}x{w}:r=1,trim=end_frame=1,format=rgba,geq=r=255:g=255:b=255:a='if(gt((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2-4)*(min(W,H)/2-4))*lte((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2)*(min(W,H)/2)),255,0)'[ring]"
                );
                format!(
                    "{mask};{ring};[{wi}:v]{flip}scale={w}:{w}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{w},fps={},format=rgba[cam0];[cam0][mask]alphamerge[cam1];[cam1][ring]overlay=0:0:shortest=0[cam]",
                    cfg.fps
                )
            } else {
                format!(
                    "{mask};[{wi}:v]{flip}scale={w}:{w}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{w},fps={},format=rgba[cam0];[cam0][mask]alphamerge[cam]",
                    cfg.fps
                )
            }
        } else {
            format!(
                "[{wi}:v]{flip}scale={w}:-2:flags=lanczos,fps={}[cam]",
                cfg.fps
            )
        };
        if cfg.format == VideoFormat::Gif {
            filter_parts.push(format!(
                "[0:v]{even}[base];{cam_chain};[base][cam]overlay={pos}:format=auto:shortest=1:eof_action=endall,fps={},scale=min(1280\\,iw):-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle[v]",
                cfg.fps.min(20)
            ));
        } else {
            filter_parts.push(format!(
                "[0:v]{even}[base];{cam_chain};[base][cam]overlay={pos}:format=auto:shortest=1:eof_action=endall[v]"
            ));
        }
        video_map = "[v]".into();
    } else if cfg.format == VideoFormat::Gif {
        filter_parts.push(format!(
            "[0:v]fps={},scale=min(1280\\,iw):-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle[v]",
            cfg.fps.min(20)
        ));
        video_map = "[v]".into();
    } else {
        filter_parts.push(format!("[0:v]{even}[v]"));
        video_map = "[v]".into();
    }
    let audio_map: Option<String> = if cfg.format == VideoFormat::Gif {
        None
    } else if audio_indices.len() >= 2 {
        let a0 = audio_indices[0];
        let a1 = audio_indices[1];
        filter_parts.push(format!(
            "[{a0}:a][{a1}:a]amix=inputs=2:duration=shortest:dropout_transition=2[aout]"
        ));
        Some("[aout]".into())
    } else {
        audio_indices.first().map(|ai| format!("{ai}:a"))
    };
    cmd.args(["-filter_complex", &filter_parts.join(";"), "-map", &video_map]);
    if let Some(amap) = &audio_map {
        cmd.arg("-map").arg(amap);
    }
    let hw_encoder = if cfg.use_hw_encoder && cfg.format == VideoFormat::Mp4 {
        detect_hw_h264_encoder(ffmpeg)
    } else {
        None
    };
    cmd.args(encoder_args(cfg, hw_encoder));
    if audio_map.is_some() {
        match cfg.format {
            VideoFormat::Mp4 => {
                cmd.args(["-c:a", "aac", "-b:a", "160k"]);
            }
            VideoFormat::WebM => {
                cmd.args(["-c:a", "libopus", "-b:a", "128k"]);
            }
            VideoFormat::Gif => {}
        }
    }
    if audio_map.is_some() || webcam_index.is_some() {
        cmd.args(["-shortest"]);
    }
    cmd.arg(&cfg.output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd.spawn().context("Không khởi động được FFmpeg")
}

pub fn start_recording(cfg: RecordConfig) -> Result<RecorderHandle> {
    let ffmpeg = find_ffmpeg(&cfg.ffmpeg_path).context(
        "Chưa tìm thấy FFmpeg. Hãy đặt ffmpeg.exe cạnh PhuDongCaptureStudio.exe, thêm vào PATH, hoặc chọn đường dẫn trong Cài đặt.",
    )?;
    let stop = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(Mutex::new(RecordStats::default()));
    let paused_total = Arc::new(Mutex::new(Duration::ZERO));
    let live_webcam: Arc<Mutex<Option<RgbaImage>>> = Arc::new(Mutex::new(None));
    let laser_enabled = Arc::new(AtomicBool::new(false));
    let has_webcam = !cfg.webcam_only
        && cfg
            .webcam_device
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
    let (stop2, paused2, stats2, live_webcam2, laser_enabled2) = (
        stop.clone(),
        paused.clone(),
        stats.clone(),
        live_webcam.clone(),
        laser_enabled.clone(),
    );
    let output = cfg.output.clone();
    let supports_pause = config_supports_pause(&cfg);
    let thread = std::thread::spawn(move || -> Result<PathBuf> {
        if cfg.webcam_only {
            record_webcam_only_loop(cfg, ffmpeg, stop2, stats2)
        } else {
            record_loop(
                cfg,
                ffmpeg,
                stop2,
                paused2,
                stats2,
                live_webcam2,
                laser_enabled2,
            )
        }
    });
    Ok(RecorderHandle {
        stop,
        paused,
        supports_pause,
        stats,
        live_webcam,
        has_webcam,
        laser_enabled,
        output,
        started: Instant::now(),
        paused_total,
        pause_started: None,
        thread: Some(thread),
    })
}

fn config_supports_pause(cfg: &RecordConfig) -> bool {
    !cfg.webcam_only
        && cfg.audio_device.is_none()
        && cfg.audio_device_2.is_none()
        && cfg.webcam_device.is_none()
}

#[allow(clippy::too_many_arguments)]
fn record_loop(
    cfg: RecordConfig,
    ffmpeg: PathBuf,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    stats: Arc<Mutex<RecordStats>>,
    live_webcam: Arc<Mutex<Option<RgbaImage>>>,
    laser_enabled: Arc<AtomicBool>,
) -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let _timer_guard = TimerResolutionGuard::new();

    let monitor = crate::capture::monitor_by_index(cfg.monitor_index)?;
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let (recorder, frames) = {
        let mut options = xcap::VideoRecorderOptions::default()
            .fps(cfg.fps)
            .channel_capacity(4)
            .buffer_pool(xcap::FrameBufferPool::new(8));
        if let Some(r) = cfg.region {
            options = options.region(xcap::CaptureRegion {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
            });
        }
        monitor
            .video_recorder_with_options(options)
            .context("Không tạo được bộ quay màn hình")?
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let (recorder, frames) = monitor
        .video_recorder()
        .context("Không tạo được bộ quay màn hình")?;
    recorder.start().context("Không bắt đầu quay được")?;
    let mut webcam_handle: Option<WebcamPreviewHandle> = None;

    let result = (|| -> Result<PathBuf> {
        // Wait briefly for the first xcap frame; if the desktop is completely static,
        // fall back to a snapshot of the monitor so recording starts immediately.
        let wait_deadline = Instant::now() + Duration::from_millis(1500);
        #[allow(unused_mut)]
        let (mut width, mut height, mut latest) = loop {
            if stop.load(Ordering::Relaxed) {
                bail!("Đã hủy quay trước khung hình đầu tiên");
            }
            match frames.recv_timeout(Duration::from_millis(150)) {
                Ok(f) if !f.raw.is_empty() => break (f.width, f.height, f.raw),
                Ok(_) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if Instant::now() >= wait_deadline {
                        let snap = crate::capture::normalize_capture_alpha(
                            monitor
                                .capture_image()
                                .context("Không chụp được khung hình đầu tiên của màn hình")?,
                        );
                        let img = if let Some(r) = cfg.region {
                            crate::capture::crop_image(&snap, r)?
                        } else {
                            snap
                        };
                        break (img.width(), img.height(), img.into_raw());
                    }
                }
                Err(e) => bail!(
                    "Không nhận được khung hình màn hình: {e}. Hãy di chuyển một cửa sổ hoặc thử lại."
                ),
            }
        };
        // On non-Windows/macOS the recorder returns the full monitor; crop here.
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        if let Some(r) = cfg.region {
            if width != r.width || height != r.height {
                let img = image::RgbaImage::from_raw(width, height, latest.clone())
                    .context("Khung hình không hợp lệ")?;
                let cropped = crate::capture::crop_image(&img, r)?;
                width = cropped.width();
                height = cropped.height();
                latest = cropped.into_raw();
            }
        }
        {
            let mut s = lock_or_recover(&stats);
            s.width = width;
            s.height = height;
        }
        if let Some(dev) = cfg
            .webcam_device
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ffmpeg_str = ffmpeg.to_string_lossy();
            let cam_size = cfg.webcam_width.clamp(160, 480);
            webcam_handle = Some(WebcamPreviewHandle::start_with_size(
                &ffmpeg_str,
                dev.to_string(),
                cfg.webcam_mirror,
                cfg.webcam_round,
                cfg.webcam_border,
                cam_size,
                Some(live_webcam.clone()),
            )?);
        }
        let mut ffmpeg_cfg = cfg.clone();
        ffmpeg_cfg.webcam_device = None;
        let mut child = spawn_ffmpeg(&ffmpeg, &ffmpeg_cfg, width, height)?;
        let mut stdin = child.stdin.take().context("FFmpeg stdin không khả dụng")?;
        // Drain stderr concurrently so FFmpeg can never deadlock on a full stderr pipe.
        let stderr_handle = child.stderr.take().map(|mut stderr| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.read_to_end(&mut buf);
                String::from_utf8_lossy(&buf).into_owned()
            })
        });
        // Dedicated pipe-writer thread with buffer recycling so stdin.write_all never stalls frame pacing.
        let (tx_write, rx_write) = std::sync::mpsc::sync_channel::<Vec<u8>>(3);
        let (tx_recycle, rx_recycle) = std::sync::mpsc::channel::<Vec<u8>>();
        let writer_failed = Arc::new(AtomicBool::new(false));
        let writer_failed_bg = writer_failed.clone();
        let writer_thread = std::thread::spawn(move || {
            while let Ok(buf) = rx_write.recv() {
                if stdin.write_all(&buf).is_err() {
                    writer_failed_bg.store(true, Ordering::Relaxed);
                    break;
                }
                let _ = tx_recycle.send(buf);
            }
            drop(stdin);
        });

        let frame_duration = Duration::from_secs_f64(1.0 / cfg.fps.max(1) as f64);
        let frame_dt = frame_duration.as_secs_f32();
        #[cfg(not(target_os = "windows"))]
        let mut enigo = enigo::Enigo::new(&enigo::Settings::default()).ok();
        let region_offset = cfg
            .region
            .map(|r| (r.x as i32, r.y as i32))
            .unwrap_or((0, 0));
        let mut slot_start = Instant::now();
        let mut was_paused = false;
        let mut prev_buttons = (false, false);
        let mut ripples: Vec<(i32, i32, Instant, [u8; 3])> = Vec::new();
        let mut laser_points: Vec<(i32, i32, Instant)> = Vec::new();
        let mut laser_mapped: Vec<(f32, f32, f32)> = Vec::with_capacity(64);
        let mut hud_key: Option<(String, Instant)> = None;
        let mut hud_cache = KeystrokeHudCache::default();
        let mut auto_zoom = AutoZoomController::new(width, height);
        let mut zoom_x_lut: Vec<(usize, usize, u32)> = Vec::with_capacity(width as usize);
        let mut write_failed = false;
        while !stop.load(Ordering::Relaxed) {
            if paused.load(Ordering::Relaxed) {
                was_paused = true;
                // Drain frames so the queue stays fresh.
                while frames.try_recv().is_ok() {}
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            if was_paused {
                was_paused = false;
                slot_start = Instant::now();
            }
            if writer_failed.load(Ordering::Relaxed) {
                write_failed = true;
                break;
            }
            // Collect the newest available frame.
            loop {
                match frames.try_recv() {
                    Ok(f) if f.width == width && f.height == height && !f.raw.is_empty() => {
                        latest = f.raw;
                    }
                    Ok(f) => {
                        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                        if let Some(r) = cfg.region
                            && let Some(img) = image::RgbaImage::from_raw(f.width, f.height, f.raw)
                            && let Ok(cropped) = crate::capture::crop_image(&img, r)
                            && cropped.width() == width
                            && cropped.height() == height
                        {
                            latest = cropped.into_raw();
                        }
                        #[cfg(any(target_os = "windows", target_os = "macos"))]
                        {
                            let _ = f;
                            lock_or_recover(&stats).dropped += 1;
                        }
                    }
                    Err(_) => break,
                }
            }
            let laser_on = laser_enabled.load(Ordering::Relaxed);
            let needs_overlay = cfg.cursor_highlight
                || cfg.click_ripple
                || cfg.keystroke_hud
                || cfg.auto_zoom
                || laser_on
                || !laser_points.is_empty()
                || webcam_handle.is_some();
            let mut out_buf = rx_recycle
                .try_recv()
                .unwrap_or_else(|_| Vec::with_capacity(latest.len()));
            if needs_overlay {
                let raw_cursor = {
                    #[cfg(target_os = "windows")]
                    {
                        poll_cursor_pos()
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        use enigo::Mouse;
                        enigo.as_mut().and_then(|e| e.location().ok())
                    }
                };
                let cursor_pos = raw_cursor.map(|(mx, my)| {
                    (
                        mx - cfg.monitor_origin.0 - region_offset.0,
                        my - cfg.monitor_origin.1 - region_offset.1,
                    )
                });
                if cfg.click_ripple || cfg.auto_zoom {
                    let buttons = poll_mouse_buttons();
                    if let Some((cx, cy)) = cursor_pos {
                        if buttons.0 && !prev_buttons.0 {
                            if cfg.click_ripple {
                                ripples.push((cx, cy, Instant::now(), [22, 119, 255]));
                            }
                            if cfg.auto_zoom {
                                auto_zoom.on_click(cx as f32, cy as f32);
                            }
                        } else if cfg.auto_zoom {
                            auto_zoom.on_cursor_move(cx as f32, cy as f32);
                        }
                        if buttons.1 && !prev_buttons.1 && cfg.click_ripple {
                            ripples.push((cx, cy, Instant::now(), [255, 77, 79]));
                        }
                    }
                    prev_buttons = buttons;
                }
                if cfg.keystroke_hud
                    && let Some(label) = poll_pressed_key_label()
                {
                    hud_key = Some((label, Instant::now() + Duration::from_millis(1200)));
                }
                let (cur_zoom, zoom_cx, zoom_cy) = if cfg.auto_zoom {
                    auto_zoom.step(frame_dt)
                } else {
                    (1.0, width as f32 * 0.5, height as f32 * 0.5)
                };
                if cfg.auto_zoom && auto_zoom.is_active() {
                    apply_smooth_zoom_with_lut(
                        &latest,
                        &mut out_buf,
                        &mut zoom_x_lut,
                        width,
                        height,
                        cur_zoom,
                        zoom_cx,
                        zoom_cy,
                    );
                } else {
                    out_buf.clear();
                    out_buf.extend_from_slice(&latest);
                }
                let map_pt = |px: i32, py: i32| -> (i32, i32) {
                    if cfg.auto_zoom {
                        auto_zoom.map_point(px, py)
                    } else {
                        (px, py)
                    }
                };
                if cfg.cursor_highlight
                    && let Some((cx, cy)) = cursor_pos
                {
                    let (mx, my) = map_pt(cx, cy);
                    draw_cursor_highlight(&mut out_buf, width, height, mx, my);
                }
                if cfg.click_ripple {
                    let now = Instant::now();
                    ripples.retain(|(_, _, t, _)| now.duration_since(*t).as_secs_f32() < 0.38);
                    for &(rx, ry, t, col) in &ripples {
                        let p = now.duration_since(t).as_secs_f32() / 0.38;
                        let (mx, my) = map_pt(rx, ry);
                        draw_click_ripple(&mut out_buf, width, height, mx, my, p, col);
                    }
                }
                if cfg.keystroke_hud
                    && let Some((ref label, until)) = hud_key
                {
                    if Instant::now() < until {
                        composite_keystroke_hud(&mut out_buf, width, height, &mut hud_cache, label);
                    } else {
                        hud_key = None;
                    }
                }
                {
                    let now = Instant::now();
                    laser_points.retain(|(_, _, t)| now.duration_since(*t).as_secs_f32() < 0.45);
                    if laser_on
                        && let Some((cx, cy)) = cursor_pos
                    {
                        laser_points.push((cx, cy, now));
                    }
                    if !laser_points.is_empty() {
                        laser_mapped.clear();
                        for &(px, py, t) in &laser_points {
                            let (mx, my) = map_pt(px, py);
                            let age = now.duration_since(t).as_secs_f32();
                            let life = (1.0 - age / 0.45).clamp(0.0, 1.0);
                            laser_mapped.push((mx as f32, my as f32, life));
                        }
                        draw_laser_trail(&mut out_buf, width, height, &laser_mapped);
                    }
                }
                if webcam_handle.is_some()
                    && let Ok(guard) = live_webcam.lock()
                    && let Some(ref cam_img) = *guard
                {
                    composite_webcam(&mut out_buf, width, height, cam_img, cfg.webcam_position);
                }
            } else {
                out_buf.clear();
                out_buf.extend_from_slice(&latest);
            }
            if tx_write.send(out_buf).is_err() {
                write_failed = true;
                break;
            }
            lock_or_recover(&stats).frames += 1;
            slot_start += frame_duration;
            let now = Instant::now();
            if slot_start > now {
                sleep_until_precise(slot_start);
            } else if now - slot_start > frame_duration * 4 {
                // Fell badly behind; resync instead of bursting duplicate frames.
                lock_or_recover(&stats).dropped +=
                    ((now - slot_start).as_secs_f64() / frame_duration.as_secs_f64()) as u64;
                slot_start = now;
            }
        }
        drop(tx_write);
        let _ = writer_thread.join();
        let status = wait_child_with_timeout(&mut child, Duration::from_secs(12))?;
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        if write_failed {
            let last = stderr_text.lines().last().unwrap_or("");
            if last.is_empty() {
                bail!("FFmpeg đã dừng bất ngờ khi đang ghi video");
            }
            bail!("FFmpeg đã dừng bất ngờ khi đang ghi video: {last}");
        }
        if !status.success() {
            bail!(
                "FFmpeg ghi video thất bại: {}",
                stderr_text.lines().last().unwrap_or("")
            );
        }
        let size = std::fs::metadata(&cfg.output).map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            bail!("File video rỗng, quay chưa thành công");
        }
        Ok(cfg.output.clone())
    })();
    if let Some(wh) = webcam_handle.take() {
        wh.stop();
    }
    let _ = recorder.stop();
    result
}

fn record_webcam_only_loop(
    cfg: RecordConfig,
    ffmpeg: PathBuf,
    stop: Arc<AtomicBool>,
    stats: Arc<Mutex<RecordStats>>,
) -> Result<PathBuf> {
    let device = cfg
        .webcam_device
        .as_ref()
        .filter(|d| !d.trim().is_empty())
        .context("Chưa chọn thiết bị Webcam để quay")?
        .clone();
    if let Some(parent) = cfg.output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut cmd = hidden_command(&ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    #[cfg(target_os = "windows")]
    cmd.args(["-f", "dshow", "-rtbufsize", "100M", "-i", &format!("video={device}")]);
    #[cfg(not(target_os = "windows"))]
    cmd.args(["-f", "v4l2", "-i", &device]);

    let mut input_index = 1usize;
    let mut audio_indices: Vec<usize> = Vec::new();
    if cfg.format != VideoFormat::Gif {
        for dev in [&cfg.audio_device, &cfg.audio_device_2] {
            if let Some(aud) = dev.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                #[cfg(target_os = "windows")]
                cmd.args(["-f", "dshow", "-rtbufsize", "100M", "-i", &format!("audio={aud}")]);
                #[cfg(not(target_os = "windows"))]
                cmd.args(["-f", "pulse", "-i", aud]);
                audio_indices.push(input_index);
                input_index += 1;
            }
        }
    }
    let has_audio = !audio_indices.is_empty();

    let flip = if cfg.webcam_mirror { "hflip," } else { "" };
    if cfg.format == VideoFormat::Gif {
        let vf = format!(
            "{flip}fps={},scale=min(960\\,iw):-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a",
            cfg.fps.min(20)
        );
        cmd.args(["-vf", &vf]);
    } else {
        let vf = format!("{flip}pad=ceil(iw/2)*2:ceil(ih/2)*2,setsar=1,format=yuv420p");
        if audio_indices.len() >= 2 {
            let a0 = audio_indices[0];
            let a1 = audio_indices[1];
            let fc = format!(
                "[0:v]{vf}[v];[{a0}:a][{a1}:a]amix=inputs=2:duration=shortest:dropout_transition=2[aout]"
            );
            cmd.args(["-filter_complex", &fc, "-map", "[v]", "-map", "[aout]"]);
        } else {
            cmd.args(["-vf", &vf, "-map", "0:v"]);
            if let Some(ai) = audio_indices.first() {
                cmd.args(["-map", &format!("{ai}:a")]);
            }
        }
    }

    let hw_encoder = if cfg.use_hw_encoder && cfg.format == VideoFormat::Mp4 {
        detect_hw_h264_encoder(&ffmpeg)
    } else {
        None
    };
    cmd.args(encoder_args(&cfg, hw_encoder));
    if has_audio {
        match cfg.format {
            VideoFormat::Mp4 => {
                cmd.args(["-c:a", "aac", "-b:a", "160k"]);
            }
            VideoFormat::WebM => {
                cmd.args(["-c:a", "libopus", "-b:a", "128k"]);
            }
            VideoFormat::Gif => {}
        }
    }
    cmd.arg(&cfg.output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().context("Không khởi động được FFmpeg quay Webcam")?;
    let mut stdin = child.stdin.take();
    let stderr_handle = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });
    {
        let mut s = lock_or_recover(&stats);
        s.width = 1280;
        s.height = 720;
    }
    let mut ticks = 0u64;
    while !stop.load(Ordering::Relaxed) {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        ticks += 1;
        lock_or_recover(&stats).frames = ticks * cfg.fps.max(1) as u64 / 10;
    }
    // Gracefully signal FFmpeg to finalize the file (`q` on stdin).
    if let Some(mut s) = stdin.take() {
        let _ = s.write_all(b"q\n");
        let _ = s.flush();
    }
    let status = wait_child_with_timeout(&mut child, Duration::from_secs(10))?;
    let err = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if !status.success() {
        if !cfg.output.exists() || std::fs::metadata(&cfg.output).map(|m| m.len()).unwrap_or(0) == 0
        {
            bail!("Quay Webcam thất bại: {}", err.lines().last().unwrap_or(""));
        }
    }
    let size = std::fs::metadata(&cfg.output).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        bail!("File video Webcam rỗng, quay chưa thành công");
    }
    Ok(cfg.output)
}

/// Live webcam preview powered by FFmpeg rawvideo RGBA pipe.
pub struct WebcamPreviewHandle {
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    pub latest: Arc<Mutex<Option<RgbaImage>>>,
    pub error: Arc<Mutex<Option<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl WebcamPreviewHandle {
    pub fn start(
        ffmpeg_configured: &str,
        device: String,
        mirror: bool,
        round: bool,
        border: bool,
    ) -> Result<Self> {
        Self::start_with_size(ffmpeg_configured, device, mirror, round, border, 260, None)
    }

    pub fn start_with_size(
        ffmpeg_configured: &str,
        device: String,
        mirror: bool,
        round: bool,
        border: bool,
        size: u32,
        shared_latest: Option<Arc<Mutex<Option<RgbaImage>>>>,
    ) -> Result<Self> {
        let ffmpeg = find_ffmpeg(ffmpeg_configured).context("Chưa tìm thấy FFmpeg để xem trước Webcam")?;
        let device = device.trim().to_string();
        if device.is_empty() {
            bail!("Chưa chọn thiết bị Webcam");
        }
        let size = size.clamp(160, 480);
        let stop = Arc::new(AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let latest = shared_latest.unwrap_or_else(|| Arc::new(Mutex::new(None)));
        let error = Arc::new(Mutex::new(None));
        let (stop2, child2, latest2, error2) = (
            stop.clone(),
            child_slot.clone(),
            latest.clone(),
            error.clone(),
        );
        let thread = std::thread::spawn(move || {
            let flip = if mirror { "hflip," } else { "" };
            let vf = format!(
                "{flip}scale={size}:{size}:force_original_aspect_ratio=increase:flags=bilinear,crop={size}:{size}"
            );
            let mut cmd = hidden_command(&ffmpeg);
            cmd.args(["-hide_banner", "-loglevel", "error"]);
            #[cfg(target_os = "windows")]
            cmd.args(["-f", "dshow", "-rtbufsize", "50M", "-i", &format!("video={device}")]);
            #[cfg(not(target_os = "windows"))]
            cmd.args(["-f", "v4l2", "-i", &device]);
            cmd.args([
                "-vf",
                &vf,
                "-r",
                "20",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
            let Ok(mut child) = cmd.spawn() else {
                *lock_or_recover(&error2) = Some("Không khởi động được luồng xem trước Webcam".into());
                return;
            };
            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                return;
            };
            let stderr_handle = child.stderr.take().map(|mut stderr| {
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let _ = stderr.read_to_end(&mut buf);
                    String::from_utf8_lossy(&buf).into_owned()
                })
            });
            if stop2.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            *lock_or_recover(&child2) = Some(child);
            let frame_bytes = (size * size * 4) as usize;
            let mask: Option<Vec<u8>> = if round {
                let half = size as f32 * 0.5;
                let r_outer = half - 1.0;
                let r_inner = r_outer - 3.5;
                let mut m = Vec::with_capacity((size * size) as usize);
                for y in 0..size {
                    let dy = y as f32 + 0.5 - half;
                    let dy2 = dy * dy;
                    for x in 0..size {
                        let dx = x as f32 + 0.5 - half;
                        let d = (dx * dx + dy2).sqrt();
                        if d > r_outer {
                            m.push(0);
                        } else if border && d >= r_inner {
                            m.push(2);
                        } else {
                            m.push(1);
                        }
                    }
                }
                Some(m)
            } else {
                None
            };
            let mut next_buf = vec![0u8; frame_bytes];
            let mut read_failed = false;
            while !stop2.load(Ordering::Relaxed) {
                if stdout.read_exact(&mut next_buf).is_err() {
                    read_failed = true;
                    break;
                }
                if let Some(ref m) = mask {
                    for (px, &kind) in next_buf.chunks_exact_mut(4).zip(m.iter()) {
                        if kind == 0 {
                            px[3] = 0;
                        } else if kind == 2 {
                            px[0] = 22;
                            px[1] = 119;
                            px[2] = 255;
                            px[3] = 255;
                        }
                    }
                }
                if let Some(img) = RgbaImage::from_raw(size, size, next_buf) {
                    let prev = lock_or_recover(&latest2).replace(img);
                    next_buf = prev
                        .map(RgbaImage::into_raw)
                        .filter(|v| v.len() == frame_bytes)
                        .unwrap_or_else(|| vec![0u8; frame_bytes]);
                } else {
                    next_buf = vec![0u8; frame_bytes];
                }
            }
            if let Some(mut c) = lock_or_recover(&child2).take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let stderr_text = stderr_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            if read_failed && !stop2.load(Ordering::Relaxed) {
                let lower = stderr_text.to_lowercase();
                let msg = if lower.contains("could not run graph") || lower.contains("already in use") {
                    format!(
                        "Không mở được Webcam '{device}': thiết bị đang được ứng dụng khác sử dụng."
                    )
                } else if let Some(last) = stderr_text.lines().rev().find(|l| !l.trim().is_empty()) {
                    format!("Không mở được Webcam '{device}': {}", last.trim())
                } else {
                    format!("Không mở được Webcam '{device}'")
                };
                *lock_or_recover(&error2) = Some(msg);
            }
        });
        Ok(Self {
            stop,
            child: child_slot,
            latest,
            error,
            thread: Some(thread),
        })
    }

    fn kill_child(&self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut c) = guard.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.kill_child();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for WebcamPreviewHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.kill_child();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Download FFmpeg essentials automatically on Windows and extract `ffmpeg.exe`.
pub fn download_ffmpeg(dest_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)?;
    let target = dest_dir.join("ffmpeg.exe");
    #[cfg(target_os = "windows")]
    {
        let escaped_target = target.display().to_string().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference='Stop'; \
             $zip = Join-Path $env:TEMP 'phudong-ffmpeg.zip'; \
             $tmp = Join-Path $env:TEMP 'phudong-ffmpeg-extract'; \
             if (Test-Path $tmp) {{ Remove-Item $tmp -Recurse -Force }}; \
             Invoke-WebRequest -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $zip -UseBasicParsing; \
             Expand-Archive -Path $zip -DestinationPath $tmp -Force; \
             $exe = Get-ChildItem $tmp -Filter 'ffmpeg.exe' -Recurse | Select-Object -First 1; \
             if (-not $exe) {{ throw 'Khong tim thay ffmpeg.exe trong goi tai ve' }}; \
             Copy-Item $exe.FullName '{}' -Force; \
             Remove-Item $zip -Force -ErrorAction SilentlyContinue; \
             Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue",
            escaped_target
        );
        let mut cmd = hidden_command("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
        let out = cmd.output().context("Không chạy được PowerShell để tải FFmpeg")?;
        if !out.status.success() {
            bail!(
                "Tải FFmpeg thất bại: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        if !target.exists() {
            bail!("Không tìm thấy ffmpeg.exe sau khi giải nén");
        }
        Ok(target)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = target;
        bail!("Tự động tải FFmpeg chỉ hỗ trợ trên Windows. Hãy cài ffmpeg qua trình quản lý gói.");
    }
}

/// Lossless quick trim using FFmpeg stream copy (`-c copy`).
pub fn trim_video(
    ffmpeg_configured: &str,
    input: &Path,
    output: &Path,
    start_sec: f32,
    end_sec: f32,
) -> Result<PathBuf> {
    let ffmpeg = find_ffmpeg(ffmpeg_configured).context("Chưa tìm thấy FFmpeg")?;
    if end_sec <= start_sec {
        bail!("Thời điểm kết thúc phải lớn hơn thời điểm bắt đầu");
    }
    let mut cmd = hidden_command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .arg("-ss")
        .arg(format!("{start_sec:.2}"))
        .arg("-to")
        .arg(format!("{end_sec:.2}"))
        .arg("-i")
        .arg(input)
        .args(["-c", "copy", "-avoid_negative_ts", "1"])
        .arg(output);
    let out = cmd.output().context("Không chạy được FFmpeg để cắt video")?;
    if !out.status.success() {
        bail!(
            "Cắt video thất bại: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(output.to_path_buf())
}

/// Convert a video (or trimmed segment) into a high-quality palette GIF.
pub fn convert_video_to_gif(
    ffmpeg_configured: &str,
    input: &Path,
    output: &Path,
    start_sec: Option<f32>,
    end_sec: Option<f32>,
    fps: u32,
) -> Result<PathBuf> {
    let ffmpeg = find_ffmpeg(ffmpeg_configured).context("Chưa tìm thấy FFmpeg")?;
    let mut cmd = hidden_command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    if let Some(s) = start_sec
        && s > 0.0
    {
        cmd.arg("-ss").arg(format!("{s:.2}"));
    }
    if let Some(e) = end_sec
        && e > start_sec.unwrap_or(0.0)
    {
        cmd.arg("-to").arg(format!("{e:.2}"));
    }
    let filter = format!(
        "fps={},scale=min(960\\,iw):-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=sierra2_4a",
        fps.clamp(5, 24)
    );
    cmd.arg("-i")
        .arg(input)
        .args(["-vf", &filter])
        .arg(output);
    let out = cmd
        .output()
        .context("Không chạy được FFmpeg để xuất GIF")?;
    if !out.status.success() {
        bail!(
            "Xuất GIF thất bại: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(output.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(format: VideoFormat, quality: VideoQuality) -> RecordConfig {
        RecordConfig {
            monitor_index: 0,
            monitor_origin: (0, 0),
            region: None,
            fps: 30,
            format,
            quality,
            bitrate_kbps: 12_000,
            use_hw_encoder: false,
            output: PathBuf::from("out.mp4"),
            ffmpeg_path: String::new(),
            audio_device: None,
            audio_device_2: None,
            webcam_device: None,
            webcam_width: 320,
            webcam_position: WebcamPosition::BottomRight,
            webcam_round: true,
            webcam_mirror: true,
            webcam_border: true,
            webcam_only: false,
            cursor_highlight: true,
            click_ripple: false,
            keystroke_hud: false,
            auto_zoom: false,
            video_frame_color: None,
        }
    }

    #[test]
    fn mp4_without_hw_encoder_falls_back_to_libx264() {
        let mut cfg = config(VideoFormat::Mp4, VideoQuality::Balanced);
        cfg.use_hw_encoder = true;
        let args = encoder_args(&cfg, None);
        assert!(args.windows(2).any(|w| w == ["-c:v", "libx264"]));
    }

    #[test]
    fn pause_support_requires_screen_only_recording() {
        let screen_only = config(VideoFormat::Mp4, VideoQuality::Balanced);
        assert!(config_supports_pause(&screen_only));

        let mut with_audio = screen_only.clone();
        with_audio.audio_device = Some("Mic".into());
        assert!(!config_supports_pause(&with_audio));

        let mut with_audio2 = screen_only.clone();
        with_audio2.audio_device_2 = Some("System".into());
        assert!(!config_supports_pause(&with_audio2));

        let mut with_webcam = screen_only.clone();
        with_webcam.webcam_device = Some("USB Camera".into());
        assert!(!config_supports_pause(&with_webcam));

        let mut webcam_only = screen_only.clone();
        webcam_only.webcam_only = true;
        assert!(!config_supports_pause(&webcam_only));

        let mut handle = RecorderHandle {
            stop: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            supports_pause: false,
            stats: Arc::new(Mutex::new(RecordStats::default())),
            live_webcam: Arc::new(Mutex::new(None)),
            has_webcam: false,
            laser_enabled: Arc::new(AtomicBool::new(false)),
            output: PathBuf::from("out.mp4"),
            started: Instant::now(),
            paused_total: Arc::new(Mutex::new(Duration::ZERO)),
            pause_started: None,
            thread: None,
        };
        assert!(!handle.supports_pause());
        handle.toggle_pause();
        assert!(!handle.is_paused());

        assert!(!handle.is_laser_enabled());
        handle.toggle_laser();
        assert!(handle.is_laser_enabled());
        handle.toggle_laser();
        assert!(!handle.is_laser_enabled());

        handle.supports_pause = true;
        handle.toggle_pause();
        assert!(handle.is_paused());
        handle.toggle_pause();
        assert!(!handle.is_paused());
    }

    #[test]
    fn sharp_mp4_uses_high_quality_screen_settings() {
        let args = encoder_args(&config(VideoFormat::Mp4, VideoQuality::Sharp), None);
        assert!(args.windows(2).any(|w| w == ["-crf", "16"]));
        assert!(args.windows(2).any(|w| w == ["-preset", "veryfast"]));
        assert!(args.windows(2).any(|w| w == ["-tune", "zerolatency"]));
    }

    #[test]
    fn mp4_presets_are_realtime_friendly() {
        let balanced = encoder_args(&config(VideoFormat::Mp4, VideoQuality::Balanced), None);
        assert!(balanced.windows(2).any(|w| w == ["-preset", "superfast"]));
        let compact = encoder_args(&config(VideoFormat::Mp4, VideoQuality::Compact), None);
        assert!(compact.windows(2).any(|w| w == ["-preset", "ultrafast"]));
    }

    #[test]
    fn webm_args_have_single_deadline() {
        for q in VideoQuality::ALL {
            let args = encoder_args(&config(VideoFormat::WebM, q), None);
            assert_eq!(args.iter().filter(|a| *a == "-deadline").count(), 1);
            assert!(args.windows(2).any(|w| w == ["-deadline", "realtime"]));
        }
    }

    #[test]
    fn composite_webcam_blends_into_corner() {
        let width = 120u32;
        let height = 100u32;
        let mut frame = vec![0u8; (width * height * 4) as usize];
        for px in frame.chunks_exact_mut(4) {
            px.copy_from_slice(&[20, 40, 60, 255]);
        }
        let mut cam = RgbaImage::from_pixel(30, 30, image::Rgba([200, 100, 50, 128]));
        cam.put_pixel(0, 0, image::Rgba([255, 0, 0, 0]));
        cam.put_pixel(1, 0, image::Rgba([255, 255, 255, 255]));

        // BottomRight: ox = 120 - 30 - 24 = 66, oy = 100 - 30 - 24 = 46
        composite_webcam(&mut frame, width, height, &cam, WebcamPosition::BottomRight);

        // Transparent cam pixel (0,0) -> (66,46) leaves background untouched.
        let idx_trans = ((46 * width + 66) * 4) as usize;
        assert_eq!(&frame[idx_trans..idx_trans + 4], &[20, 40, 60, 255]);

        // Opaque cam pixel (1,0) -> (67,46) overwrites background.
        let idx_opaque = ((46 * width + 67) * 4) as usize;
        assert_eq!(&frame[idx_opaque..idx_opaque + 4], &[255, 255, 255, 255]);

        // Semi-transparent cam pixel (5,5) -> (71,51) alpha-blends cleanly.
        let idx_blend = ((51 * width + 71) * 4) as usize;
        assert!(frame[idx_blend] > 100 && frame[idx_blend] < 130);
        assert_eq!(frame[idx_blend + 3], 255);

        // Oversized cam on tiny frame must clip cleanly without out-of-bounds panics.
        let mut tiny = vec![10u8; (16 * 16 * 4) as usize];
        for pos in [
            WebcamPosition::TopLeft,
            WebcamPosition::TopRight,
            WebcamPosition::BottomLeft,
            WebcamPosition::BottomRight,
        ] {
            composite_webcam(&mut tiny, 16, 16, &cam, pos);
        }
    }

    #[test]
    fn draw_laser_trail_renders_glow_safely() {
        let w = 80u32;
        let h = 60u32;
        let mut frame = vec![0u8; (w * h * 4) as usize];
        let pts = vec![(-10.0, 10.0, 0.2), (20.0, 20.0, 0.6), (40.0, 30.0, 1.0), (100.0, 70.0, 0.9)];
        draw_laser_trail(&mut frame, w, h, &pts);
        let idx = ((30 * w + 40) * 4) as usize;
        assert!(frame[idx] > 180, "expected bright red/orange laser core");
        assert_eq!(frame[idx + 3], 255);
    }

    #[test]
    fn apply_smooth_zoom_preserves_size_and_opaque_alpha() {
        let w = 16u32;
        let h = 12u32;
        let src = vec![120u8; (w * h * 4) as usize];
        let mut dst = Vec::new();
        apply_smooth_zoom(&src, &mut dst, w, h, 1.5, 8.0, 6.0);
        assert_eq!(dst.len(), src.len());
        assert!(dst.chunks_exact(4).all(|px| px[3] == 255 && px[0] == 120));
    }

    #[test]
    fn apply_smooth_zoom_handles_empty_or_short_src_safely() {
        let mut dst = Vec::new();
        apply_smooth_zoom(&[], &mut dst, 16, 12, 1.4, 8.0, 6.0);
        assert!(dst.is_empty());
        apply_smooth_zoom(&[0u8; 16], &mut dst, 0, 0, 1.4, 0.0, 0.0);
        assert!(dst.is_empty());
    }

    #[test]
    fn auto_zoom_transitions_smoothly_without_overshoot_or_abrupt_jump() {
        let mut ctrl = AutoZoomController::new(1920, 1080);
        ctrl.on_click(300.0, 200.0);
        let dt = 1.0 / 60.0;
        let max_pan_step = 0.85 * 1920.0 * dt + 1.0;

        let mut prev_z = 1.0f32;
        let mut prev_cx = 960.0f32;
        let mut prev_cy = 540.0f32;
        let mut first_dz = 0.0f32;
        let mut peak_dz = 0.0f32;

        for i in 0..90 {
            let (z, cx, cy) = ctrl.step(dt);
            let dz = z - prev_z;
            if i == 0 {
                first_dz = dz;
            }
            peak_dz = peak_dz.max(dz);
            assert!(
                z >= prev_z - 1e-4 && z <= AUTO_ZOOM_TARGET + 1e-4,
                "zoom should rise monotonically without overshoot: prev={prev_z}, z={z}"
            );
            assert!(
                (cx - prev_cx).abs() <= max_pan_step && (cy - prev_cy).abs() <= max_pan_step,
                "pan step exceeded velocity cap"
            );
            prev_z = z;
            prev_cx = cx;
            prev_cy = cy;
        }
        assert!(
            first_dz < peak_dz,
            "expected gentle ease-in on frame 1 (first_dz={first_dz}, peak_dz={peak_dz})"
        );
        assert!(
            (prev_z - AUTO_ZOOM_TARGET).abs() < 0.02,
            "expected zoom near target after 1.5s, got {prev_z}"
        );

        // Hold for remaining 1.5s then let zoom ease smoothly back to 1.0.
        for _ in 0..300 {
            let (z, _, _) = ctrl.step(dt);
            assert!(
                (1.0..=AUTO_ZOOM_TARGET + 1e-4).contains(&z),
                "zoom out of bounds: {z}"
            );
        }
        assert!(!ctrl.is_active(), "expected zoom to settle back to 1.0");
        assert!((ctrl.zoom - 1.0).abs() < 1e-4);
    }

    #[test]
    fn auto_zoom_is_frame_rate_independent() {
        let mut ctrl30 = AutoZoomController::new(1920, 1080);
        let mut ctrl60 = AutoZoomController::new(1920, 1080);
        ctrl30.on_click(400.0, 250.0);
        ctrl60.on_click(400.0, 250.0);

        let mut s30 = (1.0, 0.0, 0.0);
        for _ in 0..18 {
            s30 = ctrl30.step(1.0 / 30.0);
        }
        let mut s60 = (1.0, 0.0, 0.0);
        for _ in 0..36 {
            s60 = ctrl60.step(1.0 / 60.0);
        }
        assert!(
            (s30.0 - s60.0).abs() < 0.02,
            "zoom diverged between 30fps ({}) and 60fps ({})",
            s30.0,
            s60.0
        );
        assert!(
            (s30.1 - s60.1).abs() < 20.0 && (s30.2 - s60.2).abs() < 20.0,
            "pan diverged between 30fps ({:?}) and 60fps ({:?})",
            (s30.1, s30.2),
            (s60.1, s60.2)
        );
    }

    #[test]
    fn auto_zoom_deadzone_ignores_micro_jitter_and_tracks_outside_edge() {
        let mut ctrl = AutoZoomController::new(1920, 1080);
        ctrl.on_click(960.0, 540.0);
        for _ in 0..90 {
            ctrl.step(1.0 / 60.0);
        }
        let (_, base_cx, base_cy) = ctrl.step(1.0 / 60.0);

        // Micro-movements within ±40px are well inside the 22% deadzone (~306x172px).
        for &(dx, dy) in &[(15.0, -10.0), (-35.0, 25.0), (40.0, 40.0), (-20.0, -30.0)] {
            ctrl.on_cursor_move(960.0 + dx, 540.0 + dy);
            let (_, cx, cy) = ctrl.step(1.0 / 60.0);
            assert!(
                (cx - base_cx).abs() < 0.5 && (cy - base_cy).abs() < 0.5,
                "camera moved during deadzone micro-jitter: ({cx}, {cy}) vs ({base_cx}, {base_cy})"
            );
        }

        // Moving well past the right deadzone edge should smoothly pull the camera right.
        ctrl.on_cursor_move(1450.0, 540.0);
        for _ in 0..30 {
            ctrl.step(1.0 / 60.0);
        }
        let (_, new_cx, _) = ctrl.step(1.0 / 60.0);
        assert!(
            new_cx > base_cx + 30.0,
            "expected camera to smoothly follow cursor past deadzone edge: {new_cx} vs {base_cx}"
        );
    }

    #[test]
    fn parse_dshow_devices_supports_ffmpeg8_and_legacy() {
        let ff8 = r#"
[in#0 @ 000001] "USB Camera" (video)
[in#0 @ 000001]   Alternative name "@device_pnp_..."
[in#0 @ 000001] "Microphone (USB Audio)" (audio)
[in#0 @ 000001] "Stereo Mix (Realtek)" (audio)
"#;
        let (v, a) = parse_dshow_devices(ff8);
        assert_eq!(v, vec!["USB Camera"]);
        assert_eq!(a, vec!["Microphone (USB Audio)", "Stereo Mix (Realtek)"]);

        let legacy = r#"
[dshow @ 000001] DirectShow video devices
[dshow @ 000001]  "Integrated Webcam"
[dshow @ 000001] DirectShow audio devices
[dshow @ 000001]  "Internal Mic"
"#;
        let (v2, a2) = parse_dshow_devices(legacy);
        assert_eq!(v2, vec!["Integrated Webcam"]);
        assert_eq!(a2, vec!["Internal Mic"]);
    }

    #[test]
    fn handles_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<WebcamPreviewHandle>();
        assert_send::<RecorderHandle>();
    }

    #[test]
    fn recorder_handle_pause_elapsed_and_is_finished() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let paused = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn(move || -> Result<PathBuf> {
            while !stop_bg.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(PathBuf::from("dummy.mp4"))
        });
        let mut handle = RecorderHandle {
            stop: stop.clone(),
            paused,
            supports_pause: true,
            stats: Arc::new(Mutex::new(RecordStats::default())),
            live_webcam: Arc::new(Mutex::new(None)),
            has_webcam: false,
            laser_enabled: Arc::new(AtomicBool::new(false)),
            output: PathBuf::from("dummy.mp4"),
            started: Instant::now(),
            paused_total: Arc::new(Mutex::new(Duration::ZERO)),
            pause_started: None,
            thread: Some(thread),
        };
        assert!(!handle.is_finished());

        std::thread::sleep(Duration::from_millis(40));
        handle.toggle_pause();
        assert!(handle.is_paused());
        let elapsed_at_pause = handle.elapsed();
        std::thread::sleep(Duration::from_millis(80));
        handle.toggle_pause();
        assert!(!handle.is_paused());

        let paused_total = *lock_or_recover(&handle.paused_total);
        assert!(
            paused_total >= Duration::from_millis(60) && paused_total < Duration::from_millis(200),
            "unexpected paused_total: {paused_total:?}"
        );
        let elapsed_after_resume = handle.elapsed();
        assert!(
            elapsed_after_resume >= elapsed_at_pause.saturating_sub(Duration::from_millis(10))
                && elapsed_after_resume <= elapsed_at_pause + Duration::from_millis(50),
            "elapsed drifted across pause/resume: before={elapsed_at_pause:?}, after={elapsed_after_resume:?}"
        );

        stop.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(1);
        while !handle.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(handle.is_finished());
        let _ = handle.stop();
    }

    #[test]
    #[ignore = "requires live desktop, webcam, mic, and FFmpeg on Windows"]
    fn live_recording_and_webcam_preview_smoke() {
        let ffmpeg = r"C:\Users\minhp\AppData\Local\Programs\PhuDong Capture Studio\tools\ffmpeg.exe";
        let (vdevs, adevs) = list_dshow_devices(ffmpeg).expect("list_dshow_devices");
        assert!(!vdevs.is_empty(), "expected at least one webcam");
        let cam = vdevs[0].clone();
        let mic = adevs.first().cloned();

        // 1. Live webcam preview start -> receive frame -> clean stop releasing device.
        let preview = WebcamPreviewHandle::start(ffmpeg, cam.clone(), true, true, true)
            .expect("WebcamPreviewHandle::start");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(err) = preview.error.lock().unwrap().clone() {
                panic!("WebcamPreviewHandle error: {err}");
            }
            if preview.latest.lock().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            preview.latest.lock().unwrap().is_some(),
            "WebcamPreviewHandle produced no frames"
        );
        preview.stop();

        let tmp = std::env::temp_dir().join("phudong-live-test");
        let _ = std::fs::create_dir_all(&tmp);

        // 2. Screen + Webcam (round + border) + Audio.
        let out_screen = tmp.join("live_screen_cam_audio.mp4");
        let _ = std::fs::remove_file(&out_screen);
        let mut cfg = config(VideoFormat::Mp4, VideoQuality::Compact);
        cfg.ffmpeg_path = ffmpeg.to_string();
        cfg.output = out_screen.clone();
        cfg.webcam_device = Some(cam.clone());
        cfg.audio_device = mic.clone();
        cfg.webcam_width = 280;
        let handle = start_recording(cfg).expect("start_recording screen+cam+audio");
        std::thread::sleep(Duration::from_secs(2));
        let saved = handle.stop().expect("stop screen+cam+audio");
        let sz = std::fs::metadata(&saved).map(|m| m.len()).unwrap_or(0);
        assert!(sz > 10_000, "screen+cam+audio mp4 too small: {sz} bytes");
        let _ = std::fs::remove_file(&saved);

        // 3. Webcam-only + Audio.
        let out_cam = tmp.join("live_webcam_only.mp4");
        let _ = std::fs::remove_file(&out_cam);
        let mut cfg2 = config(VideoFormat::Mp4, VideoQuality::Compact);
        cfg2.ffmpeg_path = ffmpeg.to_string();
        cfg2.output = out_cam.clone();
        cfg2.webcam_device = Some(cam);
        cfg2.audio_device = mic;
        cfg2.webcam_only = true;
        let handle2 = start_recording(cfg2).expect("start_recording webcam_only");
        std::thread::sleep(Duration::from_secs(2));
        let saved2 = handle2.stop().expect("stop webcam_only");
        let sz2 = std::fs::metadata(&saved2).map(|m| m.len()).unwrap_or(0);
        assert!(sz2 > 10_000, "webcam_only mp4 too small: {sz2} bytes");
        let _ = std::fs::remove_file(&saved2);
    }
}
