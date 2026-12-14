use crate::geometry::Rect;
use crate::settings::{VideoFormat, VideoQuality, WebcamPosition};
use anyhow::{Context, Result, bail};
use image::RgbaImage;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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
    pub stats: Arc<Mutex<RecordStats>>,
    pub output: PathBuf,
    started: Instant,
    paused_total: Arc<Mutex<Duration>>,
    pause_started: Option<Instant>,
    thread: Option<std::thread::JoinHandle<Result<PathBuf>>>,
}

impl RecorderHandle {
    pub fn elapsed(&self) -> Duration {
        let paused = *self.paused_total.lock().unwrap()
            + self.pause_started.map(|t| t.elapsed()).unwrap_or_default();
        self.started.elapsed().saturating_sub(paused)
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
    pub fn toggle_pause(&mut self) {
        if self.is_paused() {
            if let Some(t) = self.pause_started.take() {
                *self.paused_total.lock().unwrap() += t.elapsed();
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
        Command::new(p)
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
    let out = Command::new(path).arg("-version").output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(|s| s.to_string())
}

/// Parse `ffmpeg -list_devices` (Windows DirectShow) output.
pub fn list_dshow_devices(configured: &str) -> Result<(Vec<String>, Vec<String>)> {
    let ffmpeg = find_ffmpeg(configured).context("Chưa tìm thấy FFmpeg")?;
    let out = Command::new(ffmpeg)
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
            match section {
                "video" => video.push(name),
                "audio" => audio.push(name),
                _ => {}
            }
        }
    }
    Ok((video, audio))
}

fn draw_cursor_highlight(raw: &mut [u8], width: u32, height: u32, cx: i32, cy: i32) {
    let r = 26i32;
    for y in (cy - r - 3)..=(cy + r + 3) {
        for x in (cx - r - 3)..=(cx + r + 3) {
            if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
                continue;
            }
            let d = (((x - cx) as f32).powi(2) + ((y - cy) as f32).powi(2)).sqrt();
            let idx = ((y as u32 * width + x as u32) * 4) as usize;
            let ring = (3.5 - (d - r as f32).abs()).clamp(0.0, 1.0);
            let dot = (4.5 - d).clamp(0.0, 1.0);
            let (color, coverage) = if ring >= dot {
                ([255, 122, 26], ring)
            } else {
                ([255, 255, 255], dot)
            };
            if coverage > 0.0 {
                for i in 0..3 {
                    raw[idx + i] = (color[i] as f32 * coverage
                        + raw[idx + i] as f32 * (1.0 - coverage))
                        .round() as u8;
                }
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
    let radius = 10.0 + progress * 36.0;
    let fade = (1.0 - progress).clamp(0.0, 1.0);
    let r_i = radius.ceil() as i32 + 4;
    for y in (cy - r_i)..=(cy + r_i) {
        for x in (cx - r_i)..=(cx + r_i) {
            if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
                continue;
            }
            let d = (((x - cx) as f32).powi(2) + ((y - cy) as f32).powi(2)).sqrt();
            let ring = (2.6 - (d - radius).abs()).clamp(0.0, 1.0) * fade * 0.85;
            if ring > 0.01 {
                let idx = ((y as u32 * width + x as u32) * 4) as usize;
                for i in 0..3 {
                    raw[idx + i] =
                        (color[i] as f32 * ring + raw[idx + i] as f32 * (1.0 - ring)).round() as u8;
                }
                raw[idx + 3] = 255;
            }
        }
    }
}

fn draw_keystroke_hud(raw: &mut [u8], width: u32, height: u32, label: &str) {
    if label.is_empty() || width < 120 || height < 80 {
        return;
    }
    let font_size = 24.0f32;
    let tw = crate::effects::text_width(label, font_size, true);
    let pill_w = (tw + 36.0).min(width as f32 - 32.0);
    let pill_h = 44.0f32;
    let x0 = ((width as f32 - pill_w) * 0.5).max(8.0);
    let y0 = (height as f32 - pill_h - 32.0).max(8.0);
    let radius = 12.0f32;
    let cx = x0 + pill_w * 0.5;
    let cy = y0 + pill_h * 0.5;

    let ix0 = x0.floor().max(0.0) as u32;
    let iy0 = y0.floor().max(0.0) as u32;
    let ix1 = (x0 + pill_w).ceil().min(width as f32) as u32;
    let iy1 = (y0 + pill_h).ceil().min(height as f32) as u32;
    for y in iy0..iy1 {
        for x in ix0..ix1 {
            let qx = (x as f32 + 0.5 - cx).abs() - (pill_w * 0.5 - radius);
            let qy = (y as f32 + 0.5 - cy).abs() - (pill_h * 0.5 - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.01 {
                let a = cov * 0.82;
                let idx = ((y * width + x) * 4) as usize;
                for i in 0..3 {
                    let bg = [20.0, 24.0, 32.0][i];
                    raw[idx + i] = (bg * a + raw[idx + i] as f32 * (1.0 - a)).round() as u8;
                }
                raw[idx + 3] = 255;
            }
        }
    }
    // Render crisp white text into a small RgbaImage strip and composite.
    let bw = ix1.saturating_sub(ix0).max(1);
    let bh = iy1.saturating_sub(iy0).max(1);
    let mut patch = RgbaImage::new(bw, bh);
    for y in 0..bh {
        for x in 0..bw {
            let idx = (((iy0 + y) * width + (ix0 + x)) * 4) as usize;
            patch.put_pixel(
                x,
                y,
                image::Rgba([raw[idx], raw[idx + 1], raw[idx + 2], 255]),
            );
        }
    }
    crate::effects::draw_text(
        &mut patch,
        (bw as f32 - tw) * 0.5,
        (bh as f32 - font_size) * 0.42,
        label,
        font_size,
        image::Rgba([255, 255, 255, 255]),
        true,
    );
    for y in 0..bh {
        for x in 0..bw {
            let p = patch.get_pixel(x, y);
            let idx = (((iy0 + y) * width + (ix0 + x)) * 4) as usize;
            raw[idx] = p[0];
            raw[idx + 1] = p[1];
            raw[idx + 2] = p[2];
            raw[idx + 3] = 255;
        }
    }
}

fn apply_smooth_zoom(
    src: &[u8],
    dst: &mut Vec<u8>,
    width: u32,
    height: u32,
    zoom: f32,
    cx: f32,
    cy: f32,
) {
    dst.resize((width * height * 4) as usize, 255);
    let vw = (width as f32 / zoom).max(2.0);
    let vh = (height as f32 / zoom).max(2.0);
    let left = (cx - vw * 0.5).clamp(0.0, (width as f32 - vw).max(0.0));
    let top = (cy - vh * 0.5).clamp(0.0, (height as f32 - vh).max(0.0));
    let sx = vw / width as f32;
    let sy = vh / height as f32;
    let max_x = width - 1;
    let max_y = height - 1;
    for y in 0..height {
        let fy = top + y as f32 * sy;
        let y0 = (fy as u32).min(max_y);
        let y1 = (y0 + 1).min(max_y);
        let wy = fy - y0 as f32;
        let row0 = (y0 * width * 4) as usize;
        let row1 = (y1 * width * 4) as usize;
        let drow = (y * width * 4) as usize;
        for x in 0..width {
            let fx = left + x as f32 * sx;
            let x0 = (fx as u32).min(max_x);
            let x1 = (x0 + 1).min(max_x);
            let wx = fx - x0 as f32;
            let i00 = row0 + (x0 * 4) as usize;
            let i10 = row0 + (x1 * 4) as usize;
            let i01 = row1 + (x0 * 4) as usize;
            let i11 = row1 + (x1 * 4) as usize;
            let di = drow + (x * 4) as usize;
            for c in 0..3 {
                let top_v = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot_v = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                dst[di + c] = (top_v * (1.0 - wy) + bot_v * wy).round() as u8;
            }
            dst[di + 3] = 255;
        }
    }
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

fn detect_hw_h264_encoder(ffmpeg: &Path) -> Option<&'static str> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    ["h264_nvenc", "h264_qsv", "h264_amf"]
        .into_iter()
        .find(|enc| text.contains(enc))
}

fn encoder_args(cfg: &RecordConfig, hw_encoder: Option<&str>) -> Vec<String> {
    let bitrate = format!("{}k", cfg.bitrate_kbps);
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
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                    "-movflags".into(),
                    "+faststart".into(),
                ];
            }
            let (preset, crf) = match cfg.quality {
                VideoQuality::Sharp => ("slow", "16"),
                VideoQuality::Balanced => ("medium", "20"),
                VideoQuality::Compact => ("veryfast", "24"),
            };
            vec![
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                preset.into(),
                "-tune".into(),
                "animation".into(),
                "-profile:v".into(),
                "high".into(),
                "-crf".into(),
                crf.into(),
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
                VideoQuality::Sharp => ("good", "2", "18"),
                VideoQuality::Balanced => ("good", "4", "24"),
                VideoQuality::Compact => ("realtime", "6", "30"),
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
    if let Some(parent) = cfg.output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "rawvideo", "-pixel_format", "rgba"])
        .arg("-video_size")
        .arg(format!("{width}x{height}"))
        .arg("-framerate")
        .arg(cfg.fps.to_string())
        .args(["-i", "pipe:0"]);
    let mut input_index = 1usize;
    let mut audio_indices: Vec<usize> = Vec::new();
    let mut webcam_index = None;
    if let Some(device) = &cfg.webcam_device {
        #[cfg(target_os = "windows")]
        cmd.args(["-f", "dshow", "-i", &format!("video={device}")]);
        #[cfg(not(target_os = "windows"))]
        cmd.args(["-f", "v4l2", "-i", device]);
        webcam_index = Some(input_index);
        input_index += 1;
    }
    for dev in [&cfg.audio_device, &cfg.audio_device_2] {
        if let Some(device) = dev {
            #[cfg(target_os = "windows")]
            cmd.args(["-f", "dshow", "-i", &format!("audio={device}")]);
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
        let cam_chain = if cfg.webcam_round {
            if cfg.webcam_border {
                format!(
                    "[{wi}:v]{flip}scale={w}:{w}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{w},fps={},format=rgba,geq=r='if(gt((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2-4)*(min(W,H)/2-4)),255,r(X,Y))':g='if(gt((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2-4)*(min(W,H)/2-4)),255,g(X,Y))':b='if(gt((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2-4)*(min(W,H)/2-4)),255,b(X,Y))':a='if(lte((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2)*(min(W,H)/2)),255,0)'[cam]",
                    cfg.fps
                )
            } else {
                format!(
                    "[{wi}:v]{flip}scale={w}:{w}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{w},fps={},format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='if(lte((X-W/2)*(X-W/2)+(Y-H/2)*(Y-H/2),(min(W,H)/2)*(min(W,H)/2)),255,0)'[cam]",
                    cfg.fps
                )
            }
        } else {
            format!(
                "[{wi}:v]{flip}scale={w}:-2:flags=lanczos,fps={}[cam]",
                cfg.fps
            )
        };
        filter_parts.push(format!("[0:v]{even}[base];{cam_chain};[base][cam]overlay={pos}:format=auto[v]"));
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
    let audio_map: Option<String> = if audio_indices.len() >= 2 {
        let a0 = audio_indices[0];
        let a1 = audio_indices[1];
        filter_parts.push(format!(
            "[{a0}:a][{a1}:a]amix=inputs=2:duration=longest:dropout_transition=2[aout]"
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
        cmd.args(["-shortest"]);
    }
    cmd.arg(&cfg.output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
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
    let (stop2, paused2, stats2, paused_total2) = (
        stop.clone(),
        paused.clone(),
        stats.clone(),
        paused_total.clone(),
    );
    let output = cfg.output.clone();
    let thread = std::thread::spawn(move || -> Result<PathBuf> {
        if cfg.webcam_only {
            record_webcam_only_loop(cfg, ffmpeg, stop2, stats2)
        } else {
            record_loop(cfg, ffmpeg, stop2, paused2, stats2, paused_total2)
        }
    });
    Ok(RecorderHandle {
        stop,
        paused,
        stats,
        output,
        started: Instant::now(),
        paused_total,
        pause_started: None,
        thread: Some(thread),
    })
}

fn record_loop(
    cfg: RecordConfig,
    ffmpeg: PathBuf,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    stats: Arc<Mutex<RecordStats>>,
    paused_total: Arc<Mutex<Duration>>,
) -> Result<PathBuf> {
    let monitor = crate::capture::monitor_by_index(cfg.monitor_index)?;
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let (recorder, frames) = {
        let mut options = xcap::VideoRecorderOptions::default()
            .fps(cfg.fps)
            .channel_capacity(2)
            .buffer_pool(xcap::FrameBufferPool::new(4));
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

    let result = (|| -> Result<PathBuf> {
        // Wait for the first frame to learn exact dimensions.
        let first = loop {
            if stop.load(Ordering::Relaxed) {
                bail!("Đã hủy quay trước khung hình đầu tiên");
            }
            match frames.recv_timeout(Duration::from_secs(5)) {
                Ok(f) if !f.raw.is_empty() => break f,
                Ok(_) => continue,
                Err(e) => bail!(
                    "Không nhận được khung hình màn hình: {e}. Hãy di chuyển một cửa sổ hoặc thử lại."
                ),
            }
        };
        #[allow(unused_mut)]
        let (mut width, mut height) = (first.width, first.height);
        let mut latest = first.raw;
        // On non-Windows/macOS the recorder returns the full monitor; crop here.
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        if let Some(r) = cfg.region {
            let img = image::RgbaImage::from_raw(width, height, latest.clone())
                .context("Khung hình không hợp lệ")?;
            let cropped = crate::capture::crop_image(&img, r)?;
            width = cropped.width();
            height = cropped.height();
            latest = cropped.into_raw();
        }
        {
            let mut s = stats.lock().unwrap();
            s.width = width;
            s.height = height;
        }
        let mut child = spawn_ffmpeg(&ffmpeg, &cfg, width, height)?;
        let mut stdin = child.stdin.take().context("FFmpeg stdin không khả dụng")?;
        let frame_duration = Duration::from_secs_f64(1.0 / cfg.fps.max(1) as f64);
        let need_pointer = cfg.cursor_highlight || cfg.click_ripple || cfg.auto_zoom;
        let mut enigo = if need_pointer {
            enigo::Enigo::new(&enigo::Settings::default()).ok()
        } else {
            None
        };
        let region_offset = cfg
            .region
            .map(|r| (r.x as i32, r.y as i32))
            .unwrap_or((0, 0));
        let mut slot_start = Instant::now();
        let mut pause_begin: Option<Instant> = None;
        let mut scratch_frame: Vec<u8> = Vec::new();
        let mut prev_buttons = (false, false);
        let mut ripples: Vec<(i32, i32, Instant, [u8; 3])> = Vec::new();
        let mut hud_key: Option<(String, Instant)> = None;
        let mut cur_zoom = 1.0f32;
        let mut zoom_cx = width as f32 * 0.5;
        let mut zoom_cy = height as f32 * 0.5;
        let mut zoom_target: Option<(f32, f32, Instant)> = None;
        while !stop.load(Ordering::Relaxed) {
            if paused.load(Ordering::Relaxed) {
                if pause_begin.is_none() {
                    pause_begin = Some(Instant::now());
                }
                // Drain frames so the queue stays fresh.
                while frames.try_recv().is_ok() {}
                std::thread::sleep(Duration::from_millis(60));
                continue;
            }
            if let Some(t) = pause_begin.take() {
                *paused_total.lock().unwrap() += t.elapsed();
                slot_start = Instant::now();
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
                            stats.lock().unwrap().dropped += 1;
                        }
                    }
                    Err(_) => break,
                }
            }
            let needs_overlay = cfg.cursor_highlight
                || cfg.click_ripple
                || cfg.keystroke_hud
                || cfg.auto_zoom;
            let write_result = if needs_overlay {
                let mut cursor_pos: Option<(i32, i32)> = None;
                if let Some(e) = enigo.as_mut() {
                    use enigo::Mouse;
                    if let Ok((mx, my)) = e.location() {
                        cursor_pos = Some((
                            mx - cfg.monitor_origin.0 - region_offset.0,
                            my - cfg.monitor_origin.1 - region_offset.1,
                        ));
                    }
                }
                if cfg.click_ripple || cfg.auto_zoom {
                    let buttons = poll_mouse_buttons();
                    if let Some((cx, cy)) = cursor_pos {
                        if buttons.0 && !prev_buttons.0 {
                            if cfg.click_ripple {
                                ripples.push((cx, cy, Instant::now(), [22, 119, 255]));
                            }
                            if cfg.auto_zoom {
                                zoom_target = Some((
                                    cx as f32,
                                    cy as f32,
                                    Instant::now() + Duration::from_millis(1800),
                                ));
                            }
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
                if cfg.auto_zoom {
                    let (tz, tx, ty) = match zoom_target {
                        Some((tx, ty, until)) if Instant::now() < until => (1.65f32, tx, ty),
                        _ => (1.0f32, width as f32 * 0.5, height as f32 * 0.5),
                    };
                    cur_zoom += (tz - cur_zoom) * 0.14;
                    zoom_cx += (tx - zoom_cx) * 0.16;
                    zoom_cy += (ty - zoom_cy) * 0.16;
                }
                if cfg.auto_zoom && cur_zoom > 1.01 {
                    apply_smooth_zoom(
                        &latest,
                        &mut scratch_frame,
                        width,
                        height,
                        cur_zoom,
                        zoom_cx,
                        zoom_cy,
                    );
                } else {
                    scratch_frame.clear();
                    scratch_frame.extend_from_slice(&latest);
                }
                let map_pt = |px: i32, py: i32| -> (i32, i32) {
                    if cfg.auto_zoom && cur_zoom > 1.01 {
                        let vw = width as f32 / cur_zoom;
                        let vh = height as f32 / cur_zoom;
                        let left = (zoom_cx - vw * 0.5).clamp(0.0, (width as f32 - vw).max(0.0));
                        let top = (zoom_cy - vh * 0.5).clamp(0.0, (height as f32 - vh).max(0.0));
                        (
                            ((px as f32 - left) * cur_zoom).round() as i32,
                            ((py as f32 - top) * cur_zoom).round() as i32,
                        )
                    } else {
                        (px, py)
                    }
                };
                if cfg.cursor_highlight
                    && let Some((cx, cy)) = cursor_pos
                {
                    let (mx, my) = map_pt(cx, cy);
                    draw_cursor_highlight(&mut scratch_frame, width, height, mx, my);
                }
                if cfg.click_ripple {
                    let now = Instant::now();
                    ripples.retain(|(_, _, t, _)| now.duration_since(*t).as_secs_f32() < 0.38);
                    for &(rx, ry, t, col) in &ripples {
                        let p = now.duration_since(t).as_secs_f32() / 0.38;
                        let (mx, my) = map_pt(rx, ry);
                        draw_click_ripple(&mut scratch_frame, width, height, mx, my, p, col);
                    }
                }
                if cfg.keystroke_hud
                    && let Some((ref label, until)) = hud_key
                {
                    if Instant::now() < until {
                        draw_keystroke_hud(&mut scratch_frame, width, height, label);
                    } else {
                        hud_key = None;
                    }
                }
                stdin.write_all(&scratch_frame)
            } else {
                stdin.write_all(&latest)
            };
            if write_result.is_err() {
                bail!("FFmpeg đã dừng bất ngờ khi đang ghi video");
            }
            stats.lock().unwrap().frames += 1;
            slot_start += frame_duration;
            let now = Instant::now();
            if slot_start > now {
                std::thread::sleep(slot_start - now);
            } else if now - slot_start > frame_duration * 4 {
                // Fell badly behind; resync instead of bursting duplicate frames.
                stats.lock().unwrap().dropped +=
                    ((now - slot_start).as_secs_f64() / frame_duration.as_secs_f64()) as u64;
                slot_start = now;
            }
        }
        drop(stdin);
        let out = child
            .wait_with_output()
            .context("FFmpeg không kết thúc được")?;
        if !out.status.success() {
            bail!(
                "FFmpeg ghi video thất bại: {}",
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .last()
                    .unwrap_or("")
            );
        }
        let size = std::fs::metadata(&cfg.output).map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            bail!("File video rỗng, quay chưa thành công");
        }
        Ok(cfg.output.clone())
    })();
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
    if let Some(parent) = cfg.output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut cmd = Command::new(&ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    #[cfg(target_os = "windows")]
    cmd.args(["-f", "dshow", "-i", &format!("video={device}")]);
    #[cfg(not(target_os = "windows"))]
    cmd.args(["-f", "v4l2", "-i", &device]);

    let has_audio = cfg.audio_device.is_some() && cfg.format != VideoFormat::Gif;
    if let Some(aud) = &cfg.audio_device
        && cfg.format != VideoFormat::Gif
    {
        #[cfg(target_os = "windows")]
        cmd.args(["-f", "dshow", "-i", &format!("audio={aud}")]);
        #[cfg(not(target_os = "windows"))]
        cmd.args(["-f", "pulse", "-i", aud]);
    }

    let flip = if cfg.webcam_mirror { "hflip," } else { "" };
    if cfg.format == VideoFormat::Gif {
        let vf = format!(
            "{flip}fps={},scale=min(960\\,iw):-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a",
            cfg.fps.min(20)
        );
        cmd.args(["-vf", &vf]);
    } else {
        let vf = format!("{flip}pad=ceil(iw/2)*2:ceil(ih/2)*2,setsar=1,format=yuv420p");
        cmd.args(["-vf", &vf]);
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
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().context("Không khởi động được FFmpeg quay Webcam")?;
    let mut stdin = child.stdin.take();
    {
        let mut s = stats.lock().unwrap();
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
        stats.lock().unwrap().frames = ticks * cfg.fps.max(1) as u64 / 10;
    }
    // Gracefully signal FFmpeg to finalize the file (`q` on stdin).
    if let Some(mut s) = stdin.take() {
        let _ = s.write_all(b"q\n");
        let _ = s.flush();
    }
    let out = child
        .wait_with_output()
        .context("FFmpeg không kết thúc được")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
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
        let ffmpeg = find_ffmpeg(ffmpeg_configured).context("Chưa tìm thấy FFmpeg để xem trước Webcam")?;
        if device.trim().is_empty() {
            bail!("Chưa chọn thiết bị Webcam");
        }
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let (stop2, latest2, error2) = (stop.clone(), latest.clone(), error.clone());
        let thread = std::thread::spawn(move || {
            let size = 260u32;
            let flip = if mirror { "hflip," } else { "" };
            let vf = format!(
                "{flip}scale={size}:{size}:force_original_aspect_ratio=increase:flags=bilinear,crop={size}:{size}"
            );
            let mut cmd = Command::new(&ffmpeg);
            cmd.args(["-hide_banner", "-loglevel", "error"]);
            #[cfg(target_os = "windows")]
            cmd.args(["-f", "dshow", "-i", &format!("video={device}")]);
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
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let Ok(mut child) = cmd.spawn() else {
                *error2.lock().unwrap() = Some("Không khởi động được luồng xem trước Webcam".into());
                return;
            };
            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                return;
            };
            let frame_bytes = (size * size * 4) as usize;
            let mut buf = vec![0u8; frame_bytes];
            let half = size as f32 / 2.0;
            let r_outer = half - 1.0;
            let r_inner = r_outer - 3.5;
            while !stop2.load(Ordering::Relaxed) {
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                let mut frame = buf.clone();
                if round {
                    for y in 0..size {
                        for x in 0..size {
                            let dx = x as f32 + 0.5 - half;
                            let dy = y as f32 + 0.5 - half;
                            let d = (dx * dx + dy * dy).sqrt();
                            let idx = ((y * size + x) * 4) as usize;
                            if d > r_outer {
                                frame[idx + 3] = 0;
                            } else if border && d >= r_inner {
                                frame[idx] = 22;
                                frame[idx + 1] = 119;
                                frame[idx + 2] = 255;
                                frame[idx + 3] = 255;
                            }
                        }
                    }
                }
                if let Some(img) = RgbaImage::from_raw(size, size, frame) {
                    *latest2.lock().unwrap() = Some(img);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        Ok(Self {
            stop,
            latest,
            error,
            thread: Some(thread),
        })
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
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
            target.display()
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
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
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .arg("-ss")
        .arg(format!("{start_sec:.2}"))
        .arg("-to")
        .arg(format!("{end_sec:.2}"))
        .arg("-i")
        .arg(input)
        .args(["-c", "copy", "-avoid_negative_ts", "1"])
        .arg(output);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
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
    let mut cmd = Command::new(ffmpeg);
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
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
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
    fn sharp_mp4_uses_high_quality_screen_settings() {
        let args = encoder_args(&config(VideoFormat::Mp4, VideoQuality::Sharp), None);
        assert!(args.windows(2).any(|w| w == ["-crf", "16"]));
        assert!(args.windows(2).any(|w| w == ["-preset", "slow"]));
        assert!(args.windows(2).any(|w| w == ["-tune", "animation"]));
    }

    #[test]
    fn webm_args_have_single_deadline() {
        let args = encoder_args(&config(VideoFormat::WebM, VideoQuality::Sharp), None);
        assert_eq!(args.iter().filter(|a| *a == "-deadline").count(), 1);
    }
}
