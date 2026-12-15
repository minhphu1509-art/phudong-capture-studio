use crate::geometry::Rect;
use anyhow::{Context, Result, bail};
use image::{RgbaImage, imageops};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// Monitor/region screenshots from physical displays are always opaque.
/// Some Windows capture paths (GDI/DWM/mixed surfaces) leave `alpha = 0` on
/// parts of the frame while other pixels have `alpha = 255`; forcing `255`
/// prevents egui's premultiplied alpha pipeline from turning those areas black.
pub fn force_opaque(mut img: RgbaImage) -> RgbaImage {
    for p in img.pixels_mut() {
        p[3] = 255;
    }
    img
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

/// Detect an all-black WGC window capture (common when capturing hardware-
/// accelerated/occluded Chrome, Edge, or Electron windows via CreateForWindow).
pub fn is_all_black(img: &RgbaImage) -> bool {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return true;
    }
    let step_x = (w / 32).max(1);
    let step_y = (h / 32).max(1);
    for y in (0..h).step_by(step_y as usize) {
        for x in (0..w).step_by(step_x as usize) {
            let p = img.get_pixel(x, y);
            if p[0] > 2 || p[1] > 2 || p[2] > 2 {
                return false;
            }
        }
    }
    true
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
    Ok(force_opaque(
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
    Ok(force_opaque(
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

fn is_ignored_system_window(app_name: &str, title: &str) -> bool {
    let title_l = title.trim().to_lowercase();
    let app_l = app_name.trim().to_lowercase();
    matches!(
        title_l.as_str(),
        "program manager"
            | "windows input experience"
            | "default ime"
            | "msctfime ui"
            | "nvidia geforce overlay"
    ) || app_l == "textinputhost.exe"
}

/// Enumerate visible application windows in native OS Z-order (topmost first),
/// excluding PhuDong Capture Studio's own windows and system shell overlays.
pub fn windows_z_order() -> Result<Vec<WindowInfo>> {
    let list = xcap::Window::all().context("Không liệt kê được cửa sổ")?;
    let self_pid = std::process::id();
    let mut out = Vec::new();
    for (index, w) in list.iter().enumerate() {
        let pid = w.pid().unwrap_or(0);
        if pid == self_pid {
            continue;
        }
        let title = w.title().unwrap_or_default();
        let app_name = w.app_name().unwrap_or_default();
        let width = w.width().unwrap_or(0);
        let height = w.height().unwrap_or(0);
        if width < 80
            || height < 60
            || title.trim().is_empty()
            || is_ignored_system_window(&app_name, &title)
        {
            continue;
        }
        out.push(WindowInfo {
            index,
            id: w.id().unwrap_or(index as u32),
            pid,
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
    Ok(out)
}

pub fn windows() -> Result<Vec<WindowInfo>> {
    let mut out = windows_z_order()?;
    out.sort_by_key(|w| (!w.is_browser, !w.focused, w.title.to_lowercase()));
    Ok(out)
}

fn capture_window_from_monitor_bounds(x: i32, y: i32, width: u32, height: u32) -> Result<RgbaImage> {
    let infos = monitors()?;
    let cx = x + width as i32 / 2;
    let cy = y + height as i32 / 2;
    let mon = infos
        .iter()
        .find(|m| {
            cx >= m.x && cx < m.x + m.width as i32 && cy >= m.y && cy < m.y + m.height as i32
        })
        .or_else(|| infos.iter().find(|m| m.primary))
        .or_else(|| infos.first())
        .context("Không xác định được màn hình chứa cửa sổ")?;
    let full = capture_monitor(mon.index)?;
    let rx = x - mon.x;
    let ry = y - mon.y;
    let x0 = rx.max(0) as u32;
    let y0 = ry.max(0) as u32;
    let x1 = (rx + width as i32).min(full.width() as i32).max(0) as u32;
    let y1 = (ry + height as i32).min(full.height() as i32).max(0) as u32;
    let rect = Rect {
        x: x0,
        y: y0,
        width: x1.saturating_sub(x0),
        height: y1.saturating_sub(y0),
    };
    crop_image(&full, rect)
}

fn capture_xcap_window(window: &xcap::Window) -> Result<RgbaImage> {
    if window.is_minimized().unwrap_or(false) {
        bail!("Cửa sổ đang thu nhỏ, hãy mở lại cửa sổ trước khi chụp");
    }
    let bounds = (
        window.x().unwrap_or(0),
        window.y().unwrap_or(0),
        window.width().unwrap_or(0),
        window.height().unwrap_or(0),
    );
    match window.capture_image() {
        Ok(raw) => {
            let cleaned = trim_transparent_border(normalize_capture_alpha(raw));
            if cleaned.width() > 0 && cleaned.height() > 0 && !is_all_black(&cleaned) {
                return Ok(cleaned);
            }
            // Fallback to monitor crop if WGC returned an empty or all-black frame
            // (e.g. hardware-accelerated Chrome/Edge/Electron window).
            match capture_window_from_monitor_bounds(bounds.0, bounds.1, bounds.2, bounds.3) {
                Ok(img) if img.width() > 0 && img.height() > 0 => Ok(img),
                Ok(_) | Err(_) if cleaned.width() > 0 && cleaned.height() > 0 => Ok(cleaned),
                Ok(_) => bail!("Chụp cửa sổ thất bại: ảnh chụp rỗng (0x0)"),
                Err(err) => Err(err).context("Chụp cửa sổ thất bại: ảnh chụp rỗng (0x0)"),
            }
        }
        Err(err) => capture_window_from_monitor_bounds(bounds.0, bounds.1, bounds.2, bounds.3)
            .with_context(|| format!("Chụp cửa sổ thất bại: {err}")),
    }
}

pub fn capture_window(index: usize) -> Result<RgbaImage> {
    let mut list = xcap::Window::all().context("Không liệt kê được cửa sổ")?;
    if index >= list.len() {
        bail!("Cửa sổ không còn tồn tại, hãy làm mới danh sách");
    }
    let window = list.swap_remove(index);
    capture_xcap_window(&window)
}

pub fn capture_window_by_id(id: u32) -> Result<RgbaImage> {
    let list = xcap::Window::all().context("Không liệt kê được cửa sổ")?;
    let window = list
        .into_iter()
        .find(|w| w.id().ok() == Some(id))
        .context("Cửa sổ không còn tồn tại, hãy làm mới danh sách")?;
    capture_xcap_window(&window)
}

pub fn capture_focused_window() -> Result<RgbaImage> {
    let list = windows_z_order()?;
    let info = list
        .iter()
        .find(|w| w.focused && !w.minimized)
        .or_else(|| list.iter().find(|w| !w.minimized))
        .context("Không tìm thấy cửa sổ đang hoạt động")?;
    capture_window_by_id(info.id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScrollMatch {
    sticky_top: usize,
    sticky_bottom: usize,
    /// Number of new content rows in `next` (excluding `sticky_top` and `sticky_bottom`).
    new_rows: usize,
}

fn sample_cols(width: usize) -> Vec<usize> {
    (0..width).step_by((width / 64).max(1)).collect()
}

fn row_diff_cols(a: &RgbaImage, ay: usize, b: &RgbaImage, by: usize, cols: &[usize]) -> u32 {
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
}

/// Detect static top rows (sticky header, up to 30% of frame height) and static
/// bottom rows (sticky footer, up to 20% of frame height) that are near-identical
/// (`row_diff <= 8`) at the same Y coordinates between `prev` and `next`.
fn detect_sticky_bands(prev: &RgbaImage, next: &RgbaImage, cols: &[usize]) -> (usize, usize) {
    let prev_h = prev.height() as usize;
    let next_h = next.height() as usize;
    let h = prev_h.min(next_h);
    let max_top = h * 30 / 100;
    let max_bottom = h * 20 / 100;

    let mut sticky_top = 0;
    while sticky_top < max_top && row_diff_cols(prev, sticky_top, next, sticky_top, cols) <= 8 {
        sticky_top += 1;
    }

    let mut sticky_bottom = 0;
    while sticky_bottom < max_bottom
        && sticky_top + sticky_bottom < h
        && row_diff_cols(
            prev,
            prev_h - 1 - sticky_bottom,
            next,
            next_h - 1 - sticky_bottom,
            cols,
        ) <= 8
    {
        sticky_bottom += 1;
    }

    (sticky_top, sticky_bottom)
}

fn scroll_new_rows_in_band(
    prev: &RgbaImage,
    next: &RgbaImage,
    sticky_top: usize,
    sticky_bottom: usize,
    cols: &[usize],
) -> usize {
    let prev_h = prev.height() as usize;
    let next_h = next.height() as usize;
    if prev.width() != next.width() || prev_h == 0 || next_h == 0 {
        return next_h;
    }
    let prev_content_h = prev_h.saturating_sub(sticky_top + sticky_bottom);
    let next_content_h = next_h.saturating_sub(sticky_top + sticky_bottom);
    let content_h = prev_content_h.min(next_content_h);
    if content_h == 0 {
        return 0;
    }

    let prev_content_end = prev_h - sticky_bottom;
    let min_overlap = (content_h / 5).max(8).min(content_h);
    // Score every plausible overlap strictly within the content band
    // `[sticky_top .. height - sticky_bottom]` and keep the best match.
    let mut best: Option<(u32, usize)> = None;
    for overlap in (min_overlap..=content_h).rev() {
        let samples = overlap.min(32).max(1);
        let mut total = 0u32;
        for k in 0..samples {
            let offset = k * overlap / samples;
            let ay = prev_content_end - overlap + offset;
            let by = sticky_top + offset;
            total += row_diff_cols(prev, ay.min(prev_h - 1), next, by.min(next_h - 1), cols);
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
        return next_content_h.saturating_sub(overlap);
    }
    next_content_h
}

fn match_scroll(prev: &RgbaImage, next: &RgbaImage) -> ScrollMatch {
    if prev.width() != next.width() || prev.height() == 0 || next.height() == 0 {
        return ScrollMatch {
            sticky_top: 0,
            sticky_bottom: 0,
            new_rows: next.height() as usize,
        };
    }
    let cols = sample_cols(prev.width() as usize);
    let (sticky_top, sticky_bottom) = detect_sticky_bands(prev, next, &cols);
    let new_rows = scroll_new_rows_in_band(prev, next, sticky_top, sticky_bottom, &cols);
    ScrollMatch {
        sticky_top,
        sticky_bottom,
        new_rows,
    }
}

/// Find the vertical overlap between the bottom of `prev` and top of `next`,
/// excluding any static sticky header/footer bands.
/// Returns how many new content rows `next` contributes.
pub fn scroll_new_rows(prev: &RgbaImage, next: &RgbaImage) -> usize {
    match_scroll(prev, next).new_rows
}

pub fn stitch_scroll(frames: &[RgbaImage]) -> Result<RgbaImage> {
    let first = frames.first().context("Chưa có khung hình cuộn")?;
    if frames.len() == 1 {
        return Ok(first.clone());
    }

    let matches: Vec<ScrollMatch> = frames
        .windows(2)
        .map(|pair| match_scroll(&pair[0], &pair[1]))
        .collect();
    let moving: Vec<&ScrollMatch> = matches.iter().filter(|m| m.new_rows > 0).collect();
    if moving.is_empty() {
        return Ok(first.clone());
    }

    // Use the narrowest static top/bottom band observed across moving pairs so
    // transient static rows never clip real scrolling content.
    let sticky_top = moving.iter().map(|m| m.sticky_top).min().unwrap_or(0);
    let sticky_bottom = moving.iter().map(|m| m.sticky_bottom).min().unwrap_or(0);
    let cols = sample_cols(first.width() as usize);

    let first_h = first.height() as usize;
    let first_keep = first_h.saturating_sub(sticky_bottom);
    let first_strip = if first_keep == first_h {
        first.clone()
    } else {
        imageops::crop_imm(first, 0, 0, first.width(), first_keep as u32).to_image()
    };

    let mut parts: Vec<(usize, RgbaImage)> = vec![(0, first_strip)];
    let mut total_h = first_keep;
    let mut last_frame = first;

    for (pair, m) in frames.windows(2).zip(matches.iter()) {
        let new_rows = if m.sticky_top == sticky_top && m.sticky_bottom == sticky_bottom {
            m.new_rows
        } else {
            scroll_new_rows_in_band(&pair[0], &pair[1], sticky_top, sticky_bottom, &cols)
        };
        if new_rows == 0 {
            continue;
        }
        let next_h = pair[1].height() as usize;
        let content_end = next_h.saturating_sub(sticky_bottom);
        let start = content_end.saturating_sub(new_rows);
        let strip_h = content_end.saturating_sub(start);
        if strip_h == 0 {
            continue;
        }
        let strip =
            imageops::crop_imm(&pair[1], 0, start as u32, pair[1].width(), strip_h as u32)
                .to_image();
        parts.push((total_h, strip));
        total_h += strip_h;
        last_frame = &pair[1];
        if total_h + sticky_bottom > 60_000 {
            break;
        }
    }

    if sticky_bottom > 0 {
        let last_h = last_frame.height() as usize;
        let footer_h = sticky_bottom.min(last_h);
        if footer_h > 0 {
            let footer_y = last_h - footer_h;
            let footer = imageops::crop_imm(
                last_frame,
                0,
                footer_y as u32,
                last_frame.width(),
                footer_h as u32,
            )
            .to_image();
            parts.push((total_h, footer));
            total_h += footer_h;
        }
    }

    let mut out = RgbaImage::new(first.width(), total_h as u32);
    for (y, strip) in parts {
        imageops::overlay(&mut out, &strip, 0, y as i64);
    }
    Ok(out)
}

/// Guided scrolling capture with cancellation support: scrolls at the region
/// centre and stitches frames. The caller hides the app window first. Stops
/// when content stops moving or `cancel` is set.
pub fn scrolling_capture_cancellable(
    monitor_index: usize,
    rect: Rect,
    max_frames: usize,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize),
) -> Result<RgbaImage> {
    use enigo::{Axis, Coordinate, Enigo, Mouse, Settings as EnigoSettings};
    if cancel.load(Ordering::Relaxed) {
        bail!("Đã hủy chụp cuộn");
    }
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
    if cancel.load(Ordering::Relaxed) {
        bail!("Đã hủy chụp cuộn");
    }
    let mut frames = vec![capture_region(monitor_index, rect)?];
    progress(1);
    for i in 0..max_frames {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        enigo
            .scroll(-6, Axis::Vertical)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        std::thread::sleep(Duration::from_millis(650));
        if cancel.load(Ordering::Relaxed) {
            break;
        }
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

/// Guided scrolling capture: scrolls at the region centre and stitches frames.
/// The caller hides the app window first. Stops when content stops moving.
pub fn scrolling_capture(
    monitor_index: usize,
    rect: Rect,
    max_frames: usize,
    progress: &dyn Fn(usize),
) -> Result<RgbaImage> {
    let cancel = AtomicBool::new(false);
    scrolling_capture_cancellable(monitor_index, rect, max_frames, &cancel, progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    #[test]
    fn force_opaque_fixes_mixed_zero_alpha_pixels() {
        let mut img = RgbaImage::from_pixel(4, 4, Rgba([120, 180, 240, 0]));
        img.put_pixel(0, 0, Rgba([10, 20, 30, 255]));
        let out = force_opaque(img);
        assert!(out.pixels().all(|p| p[3] == 255));
        assert_eq!(*out.get_pixel(2, 2), Rgba([120, 180, 240, 255]));
    }

    #[test]
    fn is_all_black_detects_blank_frames() {
        let black = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 255]));
        assert!(is_all_black(&black));
        let mut non_black = black.clone();
        non_black.put_pixel(16, 16, Rgba([40, 50, 60, 255]));
        assert!(!is_all_black(&non_black));
    }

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

    #[test]
    fn stitch_excludes_sticky_header_and_footer() {
        let header_color = Rgba([15, 23, 42, 255]);
        let footer_color = Rgba([30, 41, 59, 255]);
        let content_color = |row: u32| -> Rgba<u8> {
            Rgba([
                (100 + row) as u8,
                (120 + row / 2) as u8,
                (230 - row) as u8,
                255,
            ])
        };

        let make_frame = |scroll_offset: u32| -> RgbaImage {
            let mut img = RgbaImage::new(40, 100);
            for y in 0..100 {
                let px = if y < 20 {
                    header_color
                } else if y >= 88 {
                    footer_color
                } else {
                    content_color(scroll_offset + (y - 20))
                };
                for x in 0..40 {
                    img.put_pixel(x, y, px);
                }
            }
            img
        };

        let f0 = make_frame(0);
        let f1 = make_frame(30);
        let f2 = make_frame(60);

        assert_eq!(scroll_new_rows(&f0, &f1), 30);
        assert_eq!(scroll_new_rows(&f1, &f2), 30);

        let out = stitch_scroll(&[f0, f1, f2]).unwrap();
        // 20px sticky header + 68px (f0 content) + 30px (f1 new) + 30px (f2 new) + 12px sticky footer = 160px
        assert_eq!(out.height(), 160);

        // Header appears once at the top.
        for y in 0..20 {
            assert_eq!(*out.get_pixel(10, y), header_color, "header row {y}");
        }
        // Content rows 0..128 are contiguous with no duplicated header or footer.
        for r in 0..128 {
            assert_eq!(
                *out.get_pixel(10, 20 + r),
                content_color(r),
                "content row {r}"
            );
        }
        // Footer appears once at the very end.
        for y in 148..160 {
            assert_eq!(*out.get_pixel(10, y), footer_color, "footer row {y}");
        }
    }

    #[test]
    fn scrolling_capture_cancellable_bails_when_cancelled_before_start() {
        let cancel = AtomicBool::new(true);
        let err = scrolling_capture_cancellable(
            0,
            Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            5,
            &cancel,
            &|_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("Đã hủy chụp cuộn"));
    }
}
