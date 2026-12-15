use crate::settings::ImageFormat;
use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat as ImgFmt, Rgba, RgbaImage, imageops};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

fn flatten_on_white(img: &RgbaImage) -> RgbaImage {
    if img.pixels().all(|p| p[3] == 255) {
        return img.clone();
    }
    let mut out = RgbaImage::from_pixel(img.width(), img.height(), Rgba([255, 255, 255, 255]));
    imageops::overlay(&mut out, img, 0, 0);
    out
}

fn temp_sibling_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_string());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(".{file_name}.tmp.{}.{nanos}", std::process::id());
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => parent.join(tmp_name),
        None => PathBuf::from(tmp_name),
    }
}

pub fn save_image(img: &RgbaImage, path: &Path, format: ImageFormat, quality: u8) -> Result<()> {
    if img.width() == 0 || img.height() == 0 {
        bail!("Ảnh chụp rỗng (0x0), không thể lưu tệp");
    }
    let mut buf = Vec::new();
    match format {
        ImageFormat::Jpeg => {
            // JPEG has no alpha. Flatten on white instead of dropping alpha,
            // which previously turned transparent rounded corners black.
            let rgb = DynamicImage::ImageRgba8(flatten_on_white(img)).to_rgb8();
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut buf,
                quality.clamp(40, 100),
            );
            rgb.write_with_encoder(encoder)?;
        }
        ImageFormat::Png => {
            // PNG is lossless at every compression level. Best compression
            // only trades a little save time for a smaller file; pixels and
            // text edges remain exact.
            let encoder = image::codecs::png::PngEncoder::new_with_quality(
                &mut buf,
                image::codecs::png::CompressionType::Best,
                image::codecs::png::FilterType::Adaptive,
            );
            img.write_with_encoder(encoder)?;
        }
        ImageFormat::WebP => {
            let encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut buf);
            img.write_with_encoder(encoder)?;
        }
        ImageFormat::Bmp => {
            let flat = flatten_on_white(img);
            let mut cursor = Cursor::new(&mut buf);
            flat.write_to(&mut cursor, ImgFmt::Bmp)?;
        }
    }
    if buf.is_empty() {
        bail!("Dữ liệu ảnh sau khi mã hóa bị rỗng");
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_sibling_path(path);
    let write_res = (|| -> Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(&buf)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err).with_context(|| format!("Không ghi được tệp ảnh {}", path.display()));
    }

    if let Err(rename_err) = std::fs::rename(&tmp_path, path) {
        let mut replaced = false;
        if path.exists() {
            for _ in 0..3 {
                if std::fs::remove_file(path).is_ok() && std::fs::rename(&tmp_path, path).is_ok() {
                    replaced = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        }
        if !replaced {
            let existed_before = path.exists();
            let direct_res = (|| -> Result<()> {
                let mut file = std::fs::File::create(path)?;
                file.write_all(&buf)?;
                file.flush()?;
                file.sync_all()?;
                Ok(())
            })();
            let _ = std::fs::remove_file(&tmp_path);
            if let Err(err) = direct_res {
                if !existed_before
                    && std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) == 0
                {
                    let _ = std::fs::remove_file(path);
                }
                return Err(err).with_context(|| {
                    format!("Không thể lưu tệp ảnh {} ({rename_err})", path.display())
                });
            }
        }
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

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(target_os = "windows")]
fn normalize_windows_path(path: &Path) -> String {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let s = abs.to_string_lossy().replace('/', "\\");
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

#[cfg(target_os = "windows")]
fn ocr_windows_winrt(png_path: &Path) -> Result<String> {
    use std::os::windows::process::CommandExt;

    let path_str = normalize_windows_path(png_path);
    let quoted_path = ps_single_quote(&path_str);
    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
}})[0]
function Await($WinRtTask, $ResultType) {{
    $asTask = $asTaskGeneric.MakeGenericMethod($ResultType)
    $netTask = $asTask.Invoke($null, @($WinRtTask))
    $netTask.Wait(-1) | Out-Null
    $netTask.Result
}}
[Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime] | Out-Null
[Windows.Storage.FileAccessMode, Windows.Storage, ContentType = WindowsRuntime] | Out-Null
[Windows.Storage.Streams.IRandomAccessStream, Windows.Storage.Streams, ContentType = WindowsRuntime] | Out-Null
[Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType = WindowsRuntime] | Out-Null
[Windows.Graphics.Imaging.SoftwareBitmap, Windows.Graphics.Imaging, ContentType = WindowsRuntime] | Out-Null
[Windows.Media.Ocr.OcrEngine, Windows.Media.Ocr, ContentType = WindowsRuntime] | Out-Null
[Windows.Media.Ocr.OcrResult, Windows.Media.Ocr, ContentType = WindowsRuntime] | Out-Null
$p = {quoted_path}
$file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($p)) ([Windows.Storage.StorageFile])
$stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
try {{
    $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
    $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
    if ($null -eq $engine) {{
        $langs = [Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages
        if ($langs -and $langs.Count -gt 0) {{
            $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($langs[0])
        }}
    }}
    if ($null -eq $engine) {{
        throw 'Windows OCR engine unavailable for current user languages'
    }}
    $result = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
    if ($result.Lines -and $result.Lines.Count -gt 0) {{
        ($result.Lines | ForEach-Object {{ $_.Text }}) -join "`n"
    }} else {{
        $result.Text
    }}
}} finally {{
    $stream.Dispose()
}}
"#
    );

    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("Không khởi chạy được PowerShell cho Windows OCR")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        bail!("Windows OCR thất bại: {detail}");
    }

    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_start_matches('\u{feff}')
        .trim()
        .to_string())
}

/// OCR via Tesseract when installed (vie+eng preferred). On Windows, if
/// Tesseract is not installed, falls back automatically to built-in Windows
/// 10/11 WinRT OCR (`Windows.Media.Ocr.OcrEngine`) without flashing a console.
pub fn ocr_image(img: &RgbaImage) -> Result<String> {
    let mut tmp = std::env::temp_dir();
    tmp.push(format!("phudong-ocr-{}.png", std::process::id()));
    // Tesseract and Windows OCR are markedly more accurate on small UI text
    // when the capture is enlarged with a high-quality filter before recognition.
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
        let mut cmd = std::process::Command::new("tesseract");
        cmd.arg(&tmp)
            .arg("stdout")
            .args(["-l", langs, "--psm", "6"]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.output()
    };
    let result = match run("vie+eng") {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(_) => match run("eng") {
            Ok(o) if o.status.success() => {
                Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
            }
            Ok(o) => Err(anyhow::anyhow!(
                "OCR thất bại: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => Err(anyhow::Error::new(e).context("OCR thất bại")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(target_os = "windows")]
            {
                ocr_windows_winrt(&tmp).map_err(|win_err| {
                    anyhow::anyhow!(
                        "Không tìm thấy Tesseract OCR và Windows OCR tích hợp cũng thất bại ({win_err}). Hãy cài Tesseract (kèm ngôn ngữ vie) hoặc bật gói ngôn ngữ OCR trong Windows Settings."
                    )
                })
            }
            #[cfg(not(target_os = "windows"))]
            {
                Err(anyhow::anyhow!(
                    "Chưa cài Tesseract OCR. Hãy cài Tesseract (kèm ngôn ngữ vie) hoặc đặt tesseract.exe vào PATH để dùng OCR ngoại tuyến."
                ))
            }
        }
        Err(e) => Err(e.into()),
    };
    let _ = std::fs::remove_file(&tmp);
    result
}

/// Safely delete a file by moving it to the Windows Recycle Bin on Windows,
/// falling back to `std::fs::remove_file` on non-Windows platforms.
pub fn move_to_trash(path: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        let path_str = normalize_windows_path(path);
        let quoted_path = ps_single_quote(&path_str);
        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
             Add-Type -AssemblyName Microsoft.VisualBasic; \
             $p = {quoted_path}; \
             [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin')"
        );
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("Không thể chuyển tệp vào Thùng rác")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            bail!("Không thể chuyển tệp vào Thùng rác: {stderr}");
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::remove_file(path).context("Không xóa được tệp")
    }
}

/// Reveal a file in the system file manager (selecting it in Windows Explorer
/// on Windows, or opening its parent directory on other platforms).
pub fn reveal_in_explorer(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        let path_str = normalize_windows_path(path);
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path_str.replace('"', "")))
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let target = path.parent().unwrap_or(path);
        let _ = open::that(target);
    }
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
    fn save_image_handles_bare_relative_filename() {
        let img = RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255]));
        let filename = format!("phudong-bare-rel-{}.png", std::process::id());
        let path = Path::new(&filename);
        assert_eq!(path.parent(), Some(Path::new("")));
        let res = save_image(&img, path, ImageFormat::Png, 95);
        let _ = std::fs::remove_file(path);
        assert!(res.is_ok(), "save_image failed for bare relative path: {:?}", res.err());
    }

    #[test]
    fn save_image_rejects_empty_image_without_creating_file() {
        let empty = RgbaImage::new(0, 0);
        let path = std::env::temp_dir().join(format!(
            "phudong-empty-image-{}.png",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let err = save_image(&empty, &path, ImageFormat::Png, 95);
        assert!(err.is_err(), "expected error for 0x0 image");
        assert!(
            !path.exists(),
            "0x0 image must not leave a file behind at {}",
            path.display()
        );
    }

    #[test]
    fn save_image_writes_all_formats_non_empty_and_overwrites() {
        let mut img = RgbaImage::new(16, 12);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = Rgba([(x * 15) as u8, (y * 20) as u8, 180, 255]);
        }
        let cases = [
            (ImageFormat::Png, "png"),
            (ImageFormat::Jpeg, "jpg"),
            (ImageFormat::WebP, "webp"),
            (ImageFormat::Bmp, "bmp"),
        ];
        for (fmt, ext) in cases {
            let path = std::env::temp_dir().join(format!(
                "phudong-fmt-test-{}.{ext}",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            save_image(&img, &path, fmt, 92).unwrap();
            let size1 = std::fs::metadata(&path).unwrap().len();
            assert!(size1 > 0, "first save for {ext} produced 0-byte file");
            let decoded1 = image::open(&path).unwrap();
            assert_eq!(decoded1.width(), 16);
            assert_eq!(decoded1.height(), 12);

            // Overwrite existing file cleanly.
            let img2 = RgbaImage::from_pixel(24, 18, Rgba([40, 120, 220, 255]));
            save_image(&img2, &path, fmt, 92).unwrap();
            let size2 = std::fs::metadata(&path).unwrap().len();
            assert!(size2 > 0, "overwrite save for {ext} produced 0-byte file");
            let decoded2 = image::open(&path).unwrap();
            assert_eq!(decoded2.width(), 24);
            assert_eq!(decoded2.height(), 18);

            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn transparent_pixels_flatten_to_white_not_black() {
        let img = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
        let flat = flatten_on_white(&img);
        assert_eq!(flat.get_pixel(0, 0), &Rgba([255, 255, 255, 255]));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn ps_single_quote_escapes_single_quotes() {
        assert_eq!(
            ps_single_quote(r"C:\Users\O'Brien\shot's.png"),
            r"'C:\Users\O''Brien\shot''s.png'"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn move_to_trash_deletes_temp_file_with_quote() {
        let path = std::env::temp_dir().join(format!(
            "phudong-trash-test-{}-it's.txt",
            std::process::id()
        ));
        std::fs::write(&path, b"trash-test").unwrap();
        assert!(path.exists());
        move_to_trash(&path).unwrap();
        assert!(!path.exists());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn winrt_ocr_runs_without_error_on_blank_png() {
        let img = RgbaImage::from_pixel(120, 40, Rgba([255, 255, 255, 255]));
        let path = std::env::temp_dir().join(format!(
            "phudong-winrt-ocr-test-{}.png",
            std::process::id()
        ));
        img.save(&path).unwrap();
        let res = ocr_windows_winrt(&path);
        let _ = std::fs::remove_file(&path);
        assert!(res.is_ok(), "WinRT OCR failed: {:?}", res.err());
    }
}
