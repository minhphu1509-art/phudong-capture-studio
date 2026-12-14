use crate::geometry::Rect;
use anyhow::{Context, Result, bail};
use image::{RgbaImage, imageops};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: usize,
    pub id: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub frequency: f32,
    pub primary: bool,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub index: usize,
    pub id: u32,
    pub pid: u32,
    pub app_name: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub minimized: bool,
    pub focused: bool,
    pub is_browser: bool,
}

/// Some capture backends return RGB data with a zero alpha channel. Treat a
/// completely transparent frame as opaque; partially transparent window
/// corners are preserved.
pub fn normalize_capture_alpha(mut img: RgbaImage) -> RgbaImage {
    if img.pixels().all(|p| p[3] == 0) {
        for p in img.pixels_mut() {
            p[3] = 255;
        }
    }
    img
}

/// Remove only fully/nearly transparent outer rows and columns, which are
/// commonly the invisible resize/shadow margin around a Windows window.
pub fn trim_transparent_border(img: RgbaImage) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return img;
    }
    let row_visible = |y: u32| (0..w).any(|x| img.get_pixel(x, y)[3] > 8);
    let col_visible = |x: u32| (0..h).any(|y| img.get_pixel(x, y)[3] > 8);
    let Some(top) = (0..h).find(|&y| row_visible(y)) else {
        return normalize_capture_alpha(img);
    };
    let bottom = (0..h).rev().find(|&y| row_visible(y)).unwrap_or(top);
    let left = (0..w).find(|&x| col_visible(x)).unwrap_or(0);
    let right = (0..w).rev().find(|&x| col_visible(x)).unwrap_or(left);
    if left == 0 && top == 0 && right == w - 1 && bottom == h - 1 {
        return img;
    }
    imageops::crop_imm(&img, left, top, right - left + 1, bottom - top + 1).to_image()
}

pub fn monitors() -> Result<Vec<MonitorInfo>> {
    let list = xcap::Monitor::all().context("Không liệt kê được màn hình")?;
    Ok(list
        .iter()
        .enumerate()
        .map(|(index, m)| MonitorInfo {
            index,
            id: m.id().unwrap_or(index as u32),
            name: m
                .friendly_name()
                .or_else(|_| m.name())
                .unwrap_or_else(|_| format!("Màn hình {}", index + 1)),
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            width: m.width().unwrap_or(0),
            height: m.height().unwrap_or(0),
            scale: m.scale_factor().unwrap_or(1.0),
            frequency: m.frequency().unwrap_or(0.0),
            primary: m.is_primary().unwrap_or(index == 0),
        })
        .collect())
}

pub fn monitor_by_index(index: usize) -> Result<xcap::Monitor> {
    let mut list = xcap::Monitor::all().context("Không liệt kê được màn hình")?;
    if list.is_empty() {
        bail!("Không tìm thấy màn hình");
    }
    if index >= list.len() {
        // Fall back to primary rather than failing a hotkey capture.
        let primary = list
            .iter()
            .position(|m| m.is_primary().unwrap_or(false))
            .unwrap_or(0);
        return Ok(list.swap_remove(primary));
    }
    Ok(list.swap_remove(index))
}

pub fn primary_monitor_index() -> usize {
    monitors()
        .ok()
        .and_then(|list| list.iter().position(|m| m.primary))
        .unwrap_or(0)
}

pub fn capture_monitor(index: usize) -> Result<RgbaImage> {
    Ok(normalize_capture_alpha(
        monitor_by_index(index)?
            .capture_image()
            .context("Chụp màn hình thất bại")?,
    ))
}

pub fn capture_all_monitors() -> Result<RgbaImage> {
    let infos = monitors()?;
    if infos.is_empty() {
        bail!("Không tìm thấy màn hình");
    }
    let min_x = infos.iter().map(|m| m.x).min().unwrap_or(0);
    let min_y = infos.iter().map(|m| m.y).min().unwrap_or(0);
    let max_x = infos
        .iter()
        .map(|m| m.x + m.width as i32)
        .max()
        .unwrap_or(0);
    let max_y = infos
        .iter()
        .map(|m| m.y + m.height as i32)
        .max()
        .unwrap_or(0);
    let mut canvas = RgbaImage::new((max_x - min_x) as u32, (max_y - min_y) as u32);
    for info in infos {
        let img = capture_monitor(info.index)?;
        imageops::overlay(
            &mut canvas,
            &img,
            (info.x - min_x) as i64,
            (info.y - min_y) as i64,
        );
    }
    Ok(canvas)
}

pub fn capture_region(monitor_index: usize, rect: Rect) -> Result<RgbaImage> {
    let monitor = monitor_by_index(monitor_index)?;
    let rect = rect
        .clamp_to(monitor.width().unwrap_or(0), monitor.height().unwrap_or(0))
        .context("Vùng chụp không hợp lệ")?;
    Ok(normalize_capture_alpha(
        monitor
            .capture_region(rect.x, rect.y, rect.width, rect.height)
            .context("Chụp vùng thất bại")?,
    ))
}

pub fn crop_image(img: &RgbaImage, rect: Rect) -> Result<RgbaImage> {
    let rect = rect
        .clamp_to(img.width(), img.height())
        .context("Vùng cắt không hợp lệ")?;
    Ok(imageops::crop_imm(img, rect.x, rect.y, rect.width, rect.height).to_image())
}

fn is_browser(app: &str, title: &str) -> bool {
    let hay = format!("{} {}", app, title).to_lowercase();
    [
        "chrome",
        "chromium",
        "edge",
        "msedge",
        "firefox",
        "brave",
        "opera",
        "vivaldi",
        "arc",
        "safari",
        "coccoc",
        "cốc cốc",
    ]
    .iter()
    .any(|b| hay.contains(b))
}

pub fn windows() -> Result<Vec<WindowInfo>> {
    let list = xcap::Window::all().context("Không liệt kê được cửa sổ")?;
    let mut out = Vec::new();
    for (index, w) in list.iter().enumerate() {
        let title = w.title().unwrap_or_default();
        let app_name = w.app_name().unwrap_or_default();
        let width = w.width().unwrap_or(0);
        let height = w.height().unwrap_or(0);
        if width < 80 || height < 60 || title.trim().is_empty() {
            continue;
        }
        out.push(WindowInfo {
            index,
            id: w.id().unwrap_or(index as u32),
            pid: w.pid().unwrap_or(0),
            is_browser: is_browser(&app_name, &title),
            app_name,
            title,
            x: w.x().unwrap_or(0),
            y: w.y().unwrap_or(0),
            width,
            height,
            minimized: w.is_minimized().unwrap_or(false),
            focused: w.is_focused().unwrap_or(false),
        });
    }
    out.sort_by_key(|w| (!w.is_browser, !w.focused, w.title.to_lowercase()));
    Ok(out)
}

pub fn capture_window(index: usize) -> Result<RgbaImage> {
    let mut list = xcap::Window::all().context("Không liệt kê được cửa sổ")?;
    if index >= list.len() {
        bail!("Cửa sổ không còn tồn tại, hãy làm mới danh sách");
    }
    let window = list.swap_remove(index);
    if window.is_minimized().unwrap_or(false) {
        bail!("Cửa sổ đang thu nhỏ, hãy mở lại cửa sổ trước khi chụp");
    }
    Ok(trim_transparent_border(normalize_capture_alpha(
        window.capture_image().context("Chụp cửa sổ thất bại")?,
    )))
}

pub fn capture_window_by_id(id: u32) -> Result<RgbaImage> {
    let list = xcap::Window::all().context("Không liệt kê được cửa sổ")?;
    let window = list
        .into_iter()
        .find(|w| w.id().ok() == Some(id))
        .context("Cửa sổ không còn tồn tại, hãy làm mới danh sách")?;
    if window.is_minimized().unwrap_or(false) {
        bail!("Cửa sổ đang thu nhỏ, hãy mở lại cửa sổ trước khi chụp");
    }
    Ok(trim_transparent_border(normalize_capture_alpha(
        window.capture_image().context("Chụp cửa sổ thất bại")?,
    )))
}

pub fn capture_focused_window() -> Result<RgbaImage> {
    let info = windows()?
        .into_iter()
        .find(|w| w.focused && !w.minimized)
        .context("Không tìm thấy cửa sổ đang hoạt động")?;
    capture_window_by_id(info.id)
}

/// Find the vertical overlap between the bottom of `prev` and top of `next`.
/// Returns how many new rows `next` contributes.
pub fn scroll_new_rows(prev: &RgbaImage, next: &RgbaImage) -> usize {
    if prev.width() != next.width() || prev.height() == 0 || next.height() == 0 {
        return next.height() as usize;
    }
    let h = prev.height().min(next.height()) as usize;
    let w = prev.width() as usize;
    // Sample columns for speed; compare rows with a small tolerance for
    // compression/animation noise.
    let cols: Vec<usize> = (0..w).step_by((w / 64).max(1)).collect();
    let row_diff = |a: &RgbaImage, ay: usize, b: &RgbaImage, by: usize| -> u32 {
        cols.iter()
            .map(|&x| {
                let pa = a.get_pixel(x as u32, ay as u32);
                let pb = b.get_pixel(x as u32, by as u32);
                (0..3)
                    .map(|i| (pa[i] as i32 - pb[i] as i32).unsigned_abs())
                    .sum::<u32>()
            })
            .sum::<u32>()
            / cols.len().max(1) as u32
    };
    // Score every plausible overlap and keep the best match; a correct
    // overlap is near-identical, wrong ones differ across sampled rows.
    let mut best: Option<(u32, usize)> = None;
    for overlap in (h / 5).max(8)..h {
        let samples = overlap.min(32);
        let mut total = 0u32;
        for k in 0..samples {
            let ay = prev.height() as usize - overlap + k * overlap / samples;
            let by = k * overlap / samples;
            total += row_diff(
                prev,
                ay.min(prev.height() as usize - 1),
                next,
                by.min(next.height() as usize - 1),
            );
        }
        let score = total / samples as u32;
        if best.map(|(s, _)| score < s).unwrap_or(true) {
            best = Some((score, overlap));
        }
        if score == 0 {
            break;
        }
    }
    if let Some((score, overlap)) = best
        && score <= 12
    {
        return next.height() as usize - overlap;
    }
    next.height() as usize
}

pub fn stitch_scroll(frames: &[RgbaImage]) -> Result<RgbaImage> {
    let first = frames.first().context("Chưa có khung hình cuộn")?;
    let mut parts: Vec<(usize, RgbaImage)> = vec![(0, first.clone())];
    let mut total_h = first.height() as usize;
    for pair in frames.windows(2) {
        let new_rows = scroll_new_rows(&pair[0], &pair[1]);
        if new_rows == 0 {
            continue;
        }
        let start = pair[1].height() as usize - new_rows;
        let strip = imageops::crop_imm(&pair[1], 0, start as u32, pair[1].width(), new_rows as u32)
            .to_image();
        parts.push((total_h, strip));
        total_h += new_rows;
        if total_h > 60_000 {
            break;
        }
    }
    let mut out = RgbaImage::new(first.width(), total_h as u32);
    for (y, strip) in parts {
        imageops::overlay(&mut out, &strip, 0, y as i64);
    }
    Ok(out)
}

/// Guided scrolling capture: scrolls at the region centre and stitches frames.
/// The caller hides the app window first. Stops when content stops moving.
pub fn scrolling_capture(
    monitor_index: usize,
    rect: Rect,
    max_frames: usize,
    progress: &dyn Fn(usize),
) -> Result<RgbaImage> {
    use enigo::{Axis, Coordinate, Enigo, Mouse, Settings as EnigoSettings};
    let infos = monitors()?;
    let info = infos
        .get(monitor_index)
        .context("Màn hình không hợp lệ")?
        .clone();
    let mut enigo = Enigo::new(&EnigoSettings::default())
        .map_err(|e| anyhow::anyhow!("Không điều khiển được chuột để cuộn: {e}"))?;
    let cx = info.x + (rect.x + rect.width / 2) as i32;
    let cy = info.y + (rect.y + rect.height / 2) as i32;
    enigo
        .move_mouse(cx, cy, Coordinate::Abs)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    std::thread::sleep(Duration::from_millis(350));
    let mut frames = vec![capture_region(monitor_index, rect)?];
    progress(1);
    for i in 0..max_frames {
        enigo
            .scroll(-6, Axis::Vertical)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        std::thread::sleep(Duration::from_millis(650));
        let frame = capture_region(monitor_index, rect)?;
        let new_rows = scroll_new_rows(frames.last().unwrap(), &frame);
        frames.push(frame);
        progress(i + 2);
        if new_rows <= 2 {
            break;
        }
    }
    stitch_scroll(&frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    #[test]
    fn transparent_window_margin_is_trimmed() {
        let mut img = RgbaImage::from_pixel(20, 16, Rgba([0, 0, 0, 0]));
        for y in 3..13 {
            for x in 4..17 {
                img.put_pixel(x, y, Rgba([255, 122, 26, 255]));
            }
        }
        let out = trim_transparent_border(img);
        assert_eq!(out.dimensions(), (13, 10));
    }

    #[test]
    fn stitch_detects_overlap() {
        let mut a = RgbaImage::new(40, 100);
        let mut b = RgbaImage::new(40, 100);
        for y in 0..100 {
            for x in 0..40 {
                a.put_pixel(x, y, Rgba([y as u8, 0, 0, 255]));
                b.put_pixel(x, y, Rgba([(y + 40) as u8, 0, 0, 255]));
            }
        }
        assert_eq!(scroll_new_rows(&a, &b), 40);
        let out = stitch_scroll(&[a, b]).unwrap();
        assert_eq!(out.height(), 140);
    }
}
