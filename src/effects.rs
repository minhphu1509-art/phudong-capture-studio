use crate::settings::{FrameStyle, Settings};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgba, RgbaImage, imageops};

pub const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
pub const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");

#[derive(Debug, Clone, Copy)]
pub struct Adjustments {
    pub brightness: i16, // -100..100
    pub contrast: f32,   // 0.5..1.8
    pub saturation: f32, // 0..2
    pub grayscale: bool,
    pub sepia: bool,
    pub invert: bool,
    pub blur: f32,
    pub sharpen: bool,
}
impl Default for Adjustments {
    fn default() -> Self {
        Self {
            brightness: 0,
            contrast: 1.0,
            saturation: 1.0,
            grayscale: false,
            sepia: false,
            invert: false,
            blur: 0.0,
            sharpen: false,
        }
    }
}
impl Adjustments {
    fn is_identity(self) -> bool {
        self.brightness == 0
            && (self.contrast - 1.0).abs() < f32::EPSILON
            && (self.saturation - 1.0).abs() < f32::EPSILON
            && !self.grayscale
            && !self.sepia
            && !self.invert
            && self.blur <= 0.05
            && !self.sharpen
    }
}

pub fn apply_adjustments(src: &RgbaImage, adj: Adjustments) -> RgbaImage {
    if adj.is_identity() {
        return src.clone();
    }
    let mut img = src.clone();
    for p in img.pixels_mut() {
        let mut rgb = [p[0] as f32, p[1] as f32, p[2] as f32];
        if adj.invert {
            rgb = [255.0 - rgb[0], 255.0 - rgb[1], 255.0 - rgb[2]];
        }
        let gray = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        if adj.grayscale {
            rgb = [gray; 3];
        } else if (adj.saturation - 1.0).abs() > f32::EPSILON {
            for c in &mut rgb {
                *c = gray + (*c - gray) * adj.saturation;
            }
        }
        if adj.sepia {
            let [r, g, b] = rgb;
            rgb = [
                r * 0.393 + g * 0.769 + b * 0.189,
                r * 0.349 + g * 0.686 + b * 0.168,
                r * 0.272 + g * 0.534 + b * 0.131,
            ];
        }
        for c in &mut rgb {
            *c = ((*c - 128.0) * adj.contrast + 128.0 + adj.brightness as f32).clamp(0.0, 255.0);
        }
        *p = Rgba([
            rgb[0].round() as u8,
            rgb[1].round() as u8,
            rgb[2].round() as u8,
            p[3],
        ]);
    }
    if adj.blur > 0.05 {
        img = imageops::blur(&img, adj.blur);
    }
    if adj.sharpen {
        img = unsharp_mask(&img, 1.0, 0.65, 2.0);
    }
    img
}

/// Edge-aware unsharp mask. Unlike a fixed 3x3 kernel it does not create
/// strong halos around text or amplify flat-area noise.
fn unsharp_mask(src: &RgbaImage, sigma: f32, amount: f32, threshold: f32) -> RgbaImage {
    let blurred = imageops::blur(src, sigma);
    let mut out = src.clone();
    for (dst, (orig, blur)) in out.pixels_mut().zip(src.pixels().zip(blurred.pixels())) {
        for i in 0..3 {
            let delta = orig[i] as f32 - blur[i] as f32;
            let boosted = if delta.abs() <= threshold {
                orig[i] as f32
            } else {
                orig[i] as f32 + delta * amount
            };
            dst[i] = boosted.round().clamp(0.0, 255.0) as u8;
        }
        dst[3] = orig[3];
    }
    out
}

fn lerp_color(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

/// Correct source-over compositing for unpremultiplied RGBA pixels.
pub fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    if x < 0 || y < 0 || x as u32 >= img.width() || y as u32 >= img.height() || color[3] == 0 {
        return;
    }
    let dst = img.get_pixel_mut(x as u32, y as u32);
    let src_a = color[3] as f32 / 255.0;
    let dst_a = dst[3] as f32 / 255.0;
    let out_a = src_a + dst_a * (1.0 - src_a);
    if out_a <= f32::EPSILON {
        *dst = Rgba([0, 0, 0, 0]);
        return;
    }
    for i in 0..3 {
        let value = (color[i] as f32 * src_a + dst[i] as f32 * dst_a * (1.0 - src_a)) / out_a;
        dst[i] = value.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

/// Signed distance from a point to a rounded rectangle. Negative is inside.
/// Coordinates are in image pixels; callers pass pixel centres (+0.5).
fn rounded_rect_sdf(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, radius: f32) -> f32 {
    let r = radius.clamp(0.0, (w.min(h) / 2.0).max(0.0));
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    let qx = (px - cx).abs() - (w / 2.0 - r);
    let qy = (py - cy).abs() - (h / 2.0 - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn coverage_from_sdf(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn blend_with_coverage(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>, coverage: f32) {
    if coverage <= 0.0 {
        return;
    }
    let alpha = (color[3] as f32 * coverage.clamp(0.0, 1.0)).round() as u8;
    blend_pixel(img, x, y, Rgba([color[0], color[1], color[2], alpha]));
}

pub fn round_corners(src: &RgbaImage, radius: u32) -> RgbaImage {
    let mut out = src.clone();
    if radius == 0 {
        return out;
    }
    let (w, h) = (out.width() as f32, out.height() as f32);
    for y in 0..out.height() {
        for x in 0..out.width() {
            let distance = rounded_rect_sdf(
                x as f32 + 0.5,
                y as f32 + 0.5,
                0.0,
                0.0,
                w,
                h,
                radius as f32,
            );
            let coverage = coverage_from_sdf(distance);
            if coverage < 1.0 {
                let p = out.get_pixel_mut(x, y);
                // Preserve RGB. Zeroing it creates a dark fringe when the
                // transparent corner is later flattened or resized.
                p[3] = (p[3] as f32 * coverage).round() as u8;
            }
        }
    }
    out
}

fn composite_rounded_image(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    offset_x: u32,
    offset_y: u32,
    radius: u32,
) {
    if radius == 0 {
        imageops::overlay(dst, src, offset_x as i64, offset_y as i64);
        return;
    }
    for y in 0..src.height() {
        for x in 0..src.width() {
            let distance = rounded_rect_sdf(
                x as f32 + 0.5,
                y as f32 + 0.5,
                0.0,
                0.0,
                src.width() as f32,
                src.height() as f32,
                radius as f32,
            );
            let coverage = coverage_from_sdf(distance);
            if coverage > 0.0 {
                blend_with_coverage(
                    dst,
                    (offset_x + x) as i32,
                    (offset_y + y) as i32,
                    *src.get_pixel(x, y),
                    coverage,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded<F>(
    img: &mut RgbaImage,
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    radius: u32,
    width: u32,
    color_at: F,
) where
    F: Fn(f32, f32) -> Rgba<u8>,
{
    if width == 0 || w == 0 || h == 0 {
        return;
    }
    let width = width.min((w.min(h) / 2).max(1));
    let inner_w = w.saturating_sub(width * 2).max(1) as f32;
    let inner_h = h.saturating_sub(width * 2).max(1) as f32;
    let inner_radius = radius.saturating_sub(width) as f32;
    for y in y0..(y0 + h).min(img.height()) {
        for x in x0..(x0 + w).min(img.width()) {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let outer = rounded_rect_sdf(
                px,
                py,
                x0 as f32,
                y0 as f32,
                w as f32,
                h as f32,
                radius as f32,
            );
            let inner = rounded_rect_sdf(
                px,
                py,
                (x0 + width) as f32,
                (y0 + width) as f32,
                inner_w,
                inner_h,
                inner_radius,
            );
            // Distance to the ring between the outer and inner rounded rects.
            let coverage = coverage_from_sdf(outer.max(-inner));
            if coverage > 0.0 {
                let tx = (x - x0) as f32 / w.saturating_sub(1).max(1) as f32;
                let ty = (y - y0) as f32 / h.saturating_sub(1).max(1) as f32;
                blend_with_coverage(img, x as i32, y as i32, color_at(tx, ty), coverage);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)] // Geometry + shadow falloff parameters are explicit here.
fn draw_soft_shadow(
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    radius: u32,
    offset_y: i32,
    blur: f32,
    max_alpha: u8,
) {
    let expand = blur.ceil() as i32 + 2;
    let x_start = (x as i32 - expand).max(0);
    let y_start = (y as i32 + offset_y - expand).max(0);
    let x_end = (x as i32 + w as i32 + expand).min(img.width() as i32);
    let y_end = (y as i32 + offset_y + h as i32 + expand).min(img.height() as i32);
    for py in y_start..y_end {
        for px in x_start..x_end {
            let distance = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                x as f32,
                (y as i32 + offset_y) as f32,
                w as f32,
                h as f32,
                radius as f32,
            );
            let t = (1.0 - (distance + blur * 0.35) / blur).clamp(0.0, 1.0);
            let alpha = (max_alpha as f32 * t * t * (3.0 - 2.0 * t)).round() as u8;
            blend_pixel(img, px, py, Rgba([0, 0, 0, alpha]));
        }
    }
}

fn draw_neon_glow(
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    radius: u32,
    settings: &Settings,
) {
    let expand = 30i32;
    let x_start = (x as i32 - expand).max(0);
    let y_start = (y as i32 - expand).max(0);
    let x_end = (x as i32 + w as i32 + expand).min(img.width() as i32);
    let y_end = (y as i32 + h as i32 + expand).min(img.height() as i32);
    for py in y_start..y_end {
        for px in x_start..x_end {
            let distance = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                x as f32,
                y as f32,
                w as f32,
                h as f32,
                radius as f32,
            );
            if distance <= 0.0 || distance > 28.0 {
                continue;
            }
            let alpha = (105.0 * (-distance / 7.5).exp()).round() as u8;
            let tx = (px - x as i32) as f32 / w.saturating_sub(1).max(1) as f32;
            let ty = (py - y as i32) as f32 / h.saturating_sub(1).max(1) as f32;
            let c = lerp_color(
                settings.frame_color,
                settings.frame_color_2,
                tx * 0.65 + ty * 0.35,
            );
            blend_pixel(img, px, py, Rgba([c[0], c[1], c[2], alpha]));
        }
    }
}

/// Distance from the output edge to the original image. A border is drawn
/// outside the capture, so increasing thickness never covers screenshot
/// content. If the requested background padding is smaller than the border,
/// the canvas grows to make room for the full thickness.
pub fn frame_inset(settings: &Settings) -> u32 {
    if settings.frame_style == FrameStyle::None {
        0
    } else {
        settings.frame_padding.max(settings.frame_width)
    }
}

pub fn framed_dimensions(src_w: u32, src_h: u32, settings: &Settings) -> (u32, u32) {
    if settings.frame_style == FrameStyle::None {
        return (src_w, src_h);
    }
    let inset = frame_inset(settings);
    let extra_bottom = if settings.frame_style == FrameStyle::Polaroid {
        settings.frame_padding.saturating_mul(3)
    } else {
        0
    };
    (
        src_w.saturating_add(inset.saturating_mul(2)),
        src_h
            .saturating_add(inset.saturating_mul(2))
            .saturating_add(extra_bottom),
    )
}

pub fn apply_frame(src: &RgbaImage, settings: &Settings) -> RgbaImage {
    // Borderless is the default and must be an exact pixel-for-pixel no-op:
    // no padding, no corner mask, no resampling and no colour conversion.
    if settings.frame_style == FrameStyle::None {
        return src.clone();
    }

    let pad = frame_inset(settings);
    let border = settings.frame_width;
    let outer_x = pad - border;
    let outer_y = pad - border;
    let outer_w = src.width() + border * 2;
    let outer_h = src.height() + border * 2;
    let outer_radius = settings.corner_radius + border;
    let (out_w, out_h) = framed_dimensions(src.width(), src.height(), settings);
    let mut out = RgbaImage::new(out_w, out_h);
    for y in 0..out_h {
        for x in 0..out_w {
            let tx = x as f32 / out_w.saturating_sub(1).max(1) as f32;
            let ty = y as f32 / out_h.saturating_sub(1).max(1) as f32;
            let t = tx * 0.65 + ty * 0.35;
            let c = match settings.frame_style {
                FrameStyle::Polaroid => [248, 248, 246],
                FrameStyle::Glass => lerp_color([18, 21, 28], [42, 48, 64], t),
                FrameStyle::Solid => settings.frame_color,
                _ => lerp_color(settings.frame_color, settings.frame_color_2, t),
            };
            out.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
        }
    }

    if matches!(
        settings.frame_style,
        FrameStyle::Glass | FrameStyle::Gradient | FrameStyle::Neon
    ) {
        draw_soft_shadow(
            &mut out,
            outer_x,
            outer_y,
            outer_w,
            outer_h,
            outer_radius,
            8,
            22.0,
            88,
        );
    }
    if settings.frame_style == FrameStyle::Neon {
        draw_neon_glow(
            &mut out,
            outer_x,
            outer_y,
            outer_w,
            outer_h,
            outer_radius,
            settings,
        );
    }

    composite_rounded_image(&mut out, src, pad, pad, settings.corner_radius);

    // Thickness is explicit and measured in output pixels outside the
    // capture. 0 px means the selected background/padding remains, but no
    // border stroke is drawn and no screenshot pixel is covered.
    if settings.frame_width > 0 {
        let gradient = matches!(
            settings.frame_style,
            FrameStyle::Gradient | FrameStyle::Neon
        );
        stroke_rounded(
            &mut out,
            outer_x,
            outer_y,
            outer_w,
            outer_h,
            outer_radius,
            settings.frame_width,
            |tx, ty| {
                let c = if gradient {
                    lerp_color(
                        settings.frame_color,
                        settings.frame_color_2,
                        tx * 0.65 + ty * 0.35,
                    )
                } else {
                    settings.frame_color
                };
                Rgba([c[0], c[1], c[2], 255])
            },
        );
    }
    out
}

pub fn text_width(text: &str, size: f32, bold: bool) -> f32 {
    let font = FontRef::try_from_slice(if bold { FONT_BOLD } else { FONT_REGULAR })
        .expect("embedded font");
    let scaled = font.as_scaled(PxScale::from(size));
    text.split('\n')
        .map(|line| {
            line.chars()
                .filter(|&c| c != '\r')
                .map(|c| scaled.h_advance(font.glyph_id(c)))
                .sum::<f32>()
        })
        .fold(0.0f32, f32::max)
}

pub fn draw_text(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    text: &str,
    size: f32,
    color: Rgba<u8>,
    bold: bool,
) {
    let font = FontRef::try_from_slice(if bold { FONT_BOLD } else { FONT_REGULAR })
        .expect("embedded font");
    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let line_height = size * 1.25;
    for (line_idx, line) in text.split('\n').enumerate() {
        let mut caret = x;
        let baseline = y + scaled.ascent() + line_idx as f32 * line_height;
        let mut prev = None;
        for ch in line.chars().filter(|&c| c != '\r') {
            let id = font.glyph_id(ch);
            if let Some(prev_id) = prev {
                caret += scaled.kern(prev_id, id);
            }
            let glyph = id.with_scale_and_position(scale, ab_glyph::point(caret, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    let a = (color[3] as f32 * coverage).round() as u8;
                    blend_pixel(
                        img,
                        bounds.min.x as i32 + gx as i32,
                        bounds.min.y as i32 + gy as i32,
                        Rgba([color[0], color[1], color[2], a]),
                    );
                });
            }
            caret += scaled.h_advance(id);
            prev = Some(id);
        }
    }
}

pub fn apply_watermark(src: &RgbaImage, text: &str) -> RgbaImage {
    if text.trim().is_empty() {
        return src.clone();
    }
    let mut out = src.clone();
    let size = (src.width() as f32 / 42.0).clamp(14.0, 34.0);
    let text_w = text_width(text, size, true);
    let x = (src.width() as f32 - text_w - 28.0).max(8.0);
    let y = (src.height() as f32 - size - 24.0).max(8.0);
    let box_x = (x - 12.0).max(0.0);
    let box_y = (y - 7.0).max(0.0);
    let box_w = (text_w + 24.0).min(out.width() as f32 - box_x);
    let box_h = (size + 16.0).min(out.height() as f32 - box_y);
    for py in box_y.floor() as i32..(box_y + box_h).ceil() as i32 {
        for px in box_x.floor() as i32..(box_x + box_w).ceil() as i32 {
            let distance = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                box_x,
                box_y,
                box_w,
                box_h,
                10.0,
            );
            blend_with_coverage(
                &mut out,
                px,
                py,
                Rgba([10, 12, 16, 120]),
                coverage_from_sdf(distance),
            );
        }
    }
    draw_text(&mut out, x, y, text, size, Rgba([255, 255, 255, 235]), true);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_frame_is_pixel_identical() {
        let mut src = RgbaImage::new(17, 11);
        for (x, y, p) in src.enumerate_pixels_mut() {
            *p = Rgba([(x * 13) as u8, (y * 29) as u8, 77, 255]);
        }
        let out = apply_frame(&src, &Settings::default());
        assert_eq!(out.dimensions(), src.dimensions());
        assert_eq!(out.as_raw(), src.as_raw());
    }

    #[test]
    fn frame_expands_canvas() {
        let src = RgbaImage::from_pixel(100, 60, Rgba([255, 0, 0, 255]));
        let s = Settings {
            frame_style: FrameStyle::Gradient,
            frame_padding: 20,
            ..Default::default()
        };
        let out = apply_frame(&src, &s);
        assert_eq!(out.dimensions(), (140, 100));
    }

    #[test]
    fn frame_thickness_is_exact_and_zero_means_no_stroke() {
        let src = RgbaImage::from_pixel(80, 50, Rgba([20, 40, 60, 255]));
        let base = Settings {
            frame_style: FrameStyle::Solid,
            frame_color: [255, 122, 26],
            frame_padding: 10,
            corner_radius: 0,
            ..Default::default()
        };
        let no_stroke = apply_frame(&src, &base);
        assert_eq!(no_stroke.dimensions(), (100, 70));
        assert_eq!(no_stroke.get_pixel(10, 35), &Rgba([20, 40, 60, 255]));

        let mut thick = base.clone();
        thick.frame_width = 4;
        let out = apply_frame(&src, &thick);
        // Border occupies the four pixels immediately outside the capture;
        // the capture itself starts at x=10 and remains untouched.
        for x in 6..10 {
            assert_eq!(out.get_pixel(x, 35), &Rgba([255, 122, 26, 255]));
        }
        assert_eq!(out.get_pixel(10, 35), &Rgba([20, 40, 60, 255]));
        for y in 6..10 {
            assert_eq!(out.get_pixel(50, y), &Rgba([255, 122, 26, 255]));
        }
        assert_eq!(out.get_pixel(50, 10), &Rgba([20, 40, 60, 255]));

        // A border thicker than the background padding expands the canvas
        // instead of eating into the screenshot.
        thick.frame_width = 24;
        let expanded = apply_frame(&src, &thick);
        assert_eq!(expanded.dimensions(), (128, 98));
        assert_eq!(expanded.get_pixel(24, 49), &Rgba([20, 40, 60, 255]));
    }

    #[test]
    fn rounded_corners_are_antialiased_without_black_fringe() {
        let src = RgbaImage::from_pixel(80, 80, Rgba([240, 120, 30, 255]));
        let out = round_corners(&src, 24);
        let alphas: Vec<u8> = out.pixels().map(|p| p[3]).collect();
        assert!(alphas.iter().any(|a| *a > 0 && *a < 255));
        for p in out.pixels() {
            assert_eq!([p[0], p[1], p[2]], [240, 120, 30]);
        }
        // Symmetry catches one-sided corner notches.
        for y in 0..80 {
            for x in 0..80 {
                assert_eq!(out.get_pixel(x, y)[3], out.get_pixel(79 - x, y)[3]);
                assert_eq!(out.get_pixel(x, y)[3], out.get_pixel(x, 79 - y)[3]);
            }
        }
    }

    #[test]
    fn vietnamese_text_has_width() {
        assert!(text_width("Chụp màn hình", 24.0, true) > 80.0);
    }

    #[test]
    fn multiline_text_width_and_draw() {
        let w_multi = text_width("Hi\nHello World", 24.0, true);
        let w_long = text_width("Hello World", 24.0, true);
        let w_joined = text_width("HiHello World", 24.0, true);
        assert!((w_multi - w_long).abs() < 0.01);
        assert!(w_multi < w_joined);

        let mut img = RgbaImage::from_pixel(140, 120, Rgba([255, 255, 255, 255]));
        draw_text(&mut img, 10.0, 10.0, "AAA\nBBB", 24.0, Rgba([0, 0, 0, 255]), true);
        let top_line_has_ink = (10..36).any(|y| (10..120).any(|x| img.get_pixel(x, y)[0] < 128));
        let second_line_has_ink = (40..72).any(|y| (10..120).any(|x| img.get_pixel(x, y)[0] < 128));
        assert!(top_line_has_ink, "expected ink on first line");
        assert!(second_line_has_ink, "expected ink on second line");
    }
}
