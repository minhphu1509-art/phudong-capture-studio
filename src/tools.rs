use crate::settings::ImageFormat;
use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat as ImgFmt, Rgba, RgbaImage, imageops};
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn flatten_on_white(img: &RgbaImage) -> RgbaImage {
    if img.pixels().all(|p| p[3] == 255) {
        return img.clone();
    }
    let mut out = RgbaImage::from_pixel(img.width(), img.height(), Rgba([255, 255, 255, 255]));
    imageops::overlay(&mut out, img, 0, 0);
    out
}

pub fn save_image(img: &RgbaImage, path: &Path, format: ImageFormat, quality: u8) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match format {
        ImageFormat::Jpeg => {
            // JPEG has no alpha. Flatten on white instead of dropping alpha,
            // which previously turned transparent rounded corners black.
            let rgb = DynamicImage::ImageRgba8(flatten_on_white(img)).to_rgb8();
            let file = std::fs::File::create(path)?;
            let mut writer = std::io::BufWriter::new(file);
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut writer,
                quality.clamp(40, 100),
            );
            rgb.write_with_encoder(encoder)?;
        }
        ImageFormat::Png => {
            // PNG is lossless at every compression level. Best compression
            // only trades a little save time for a smaller file; pixels and
            // text edges remain exact.
            let file = std::fs::File::create(path)?;
            let writer = std::io::BufWriter::new(file);
            let encoder = image::codecs::png::PngEncoder::new_with_quality(
                writer,
                image::codecs::png::CompressionType::Best,
                image::codecs::png::FilterType::Adaptive,
            );
            img.write_with_encoder(encoder)?;
        }
        ImageFormat::WebP => {
            let file = std::fs::File::create(path)?;
            let writer = std::io::BufWriter::new(file);
            let encoder = image::codecs::webp::WebPEncoder::new_lossless(writer);
            img.write_with_encoder(encoder)?;
        }
        ImageFormat::Bmp => flatten_on_white(img).save_with_format(path, ImgFmt::Bmp)?,
    }
    Ok(())
}

pub fn copy_image_to_clipboard(img: &RgbaImage) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new().context("Không mở được clipboard")?;
    clipboard
        .set_image(arboard::ImageData {
            width: img.width() as usize,
            height: img.height() as usize,
            bytes: std::borrow::Cow::Borrowed(img.as_raw()),
        })
        .context("Không sao chép được ảnh vào clipboard")?;
    Ok(())
}

pub fn copy_text_to_clipboard(text: &str) -> Result<()> {
    arboard::Clipboard::new()
        .context("Không mở được clipboard")?
        .set_text(text)
        .context("Không sao chép được văn bản")?;
    Ok(())
}

pub fn decode_qr(img: &RgbaImage) -> Vec<String> {
    let gray = DynamicImage::ImageRgba8(img.clone()).to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare(gray);
    prepared
        .detect_grids()
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, content)| content))
        .collect()
}

/// OCR via Tesseract when installed (vie+eng preferred). On Windows the
/// installer can bundle Tesseract; without it we report clearly instead of
/// pretending OCR ran.
pub fn ocr_image(img: &RgbaImage) -> Result<String> {
    let mut tmp = std::env::temp_dir();
    tmp.push(format!("phudong-ocr-{}.png", std::process::id()));
    // Tesseract is markedly more accurate on small UI text when the capture
    // is enlarged with a high-quality filter before recognition.
    let prepared = if img.width() < 1800 || img.height() < 900 {
        imageops::resize(
            img,
            img.width().saturating_mul(2),
            img.height().saturating_mul(2),
            imageops::FilterType::Lanczos3,
        )
    } else {
        img.clone()
    };
    prepared.save(&tmp)?;
    let run = |langs: &str| {
        std::process::Command::new("tesseract")
            .arg(&tmp)
            .arg("stdout")
            .args(["-l", langs, "--psm", "6"])
            .output()
    };
    let output = match run("vie+eng") {
        Ok(o) if o.status.success() => o,
        Ok(_) => run("eng").context("OCR thất bại")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = std::fs::remove_file(&tmp);
            bail!(
                "Chưa cài Tesseract OCR. Hãy cài Tesseract (kèm ngôn ngữ vie) hoặc đặt tesseract.exe vào PATH để dùng OCR ngoại tuyến."
            );
        }
        Err(e) => return Err(e.into()),
    };
    let _ = std::fs::remove_file(&tmp);
    if !output.status.success() {
        bail!(
            "OCR thất bại: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[derive(Debug, Clone)]
pub struct HistoryItem {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: std::time::SystemTime,
    pub is_video: bool,
}

pub fn scan_history(dir: &Path, limit: usize) -> Vec<HistoryItem> {
    let mut items = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let is_image = ["png", "jpg", "jpeg", "webp", "bmp", "gif"].contains(&ext.as_str());
            let is_video = ["mp4", "webm", "mkv", "mov"].contains(&ext.as_str());
            if !is_image && !is_video {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                items.push(HistoryItem {
                    name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    size: meta.len(),
                    modified: meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                    is_video,
                    path,
                });
            }
        }
    }
    items.sort_by_key(|i| std::cmp::Reverse(i.modified));
    items.truncate(limit);
    items
}

pub fn load_thumbnail(path: &Path, max: u32) -> Option<RgbaImage> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    if w <= max && h <= max {
        return Some(img);
    }
    let scale = max as f32 / w.max(h) as f32;
    Some(imageops::resize(
        &img,
        ((w as f32 * scale).round() as u32).max(1),
        ((h as f32 * scale).round() as u32).max(1),
        imageops::FilterType::Lanczos3,
    ))
}

pub fn color_hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f32 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f32 / 1024.0 / 1024.0)
    }
}

pub fn png_bytes(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImgFmt::Png)?;
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_roundtrip_is_pixel_exact() {
        let mut img = RgbaImage::new(31, 19);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = Rgba([(x * 7) as u8, (y * 11) as u8, ((x + y) * 5) as u8, 255]);
        }
        let path =
            std::env::temp_dir().join(format!("phudong-png-exact-{}.png", std::process::id()));
        save_image(&img, &path, ImageFormat::Png, 96).unwrap();
        let loaded = image::open(&path).unwrap().to_rgba8();
        let _ = std::fs::remove_file(path);
        assert_eq!(loaded.as_raw(), img.as_raw());
    }

    #[test]
    fn transparent_pixels_flatten_to_white_not_black() {
        let img = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
        let flat = flatten_on_white(&img);
        assert_eq!(flat.get_pixel(0, 0), &Rgba([255, 255, 255, 255]));
    }
}
