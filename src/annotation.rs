use crate::effects::{blend_pixel, draw_text, text_width};
use image::{Rgba, RgbaImage, imageops};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Eyedropper,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Freehand,
    Highlight,
    Spotlight,
    Callout,
    Blur,
    Pixelate,
    Text,
    Step,
    Crop,
}
impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Chọn",
            Self::Eyedropper => "Lấy màu",
            Self::Rectangle => "Khung",
            Self::Ellipse => "Ellipse",
            Self::Line => "Đường",
            Self::Arrow => "Mũi tên",
            Self::Freehand => "Vẽ tay",
            Self::Highlight => "Tô sáng",
            Self::Spotlight => "Nổi bật",
            Self::Callout => "Ghi chú",
            Self::Blur => "Làm mờ",
            Self::Pixelate => "Pixelate",
            Self::Text => "Chữ",
            Self::Step => "Số bước",
            Self::Crop => "Cắt ảnh",
        }
    }
    pub const ALL: [Self; 15] = [
        Self::Select,
        Self::Eyedropper,
        Self::Rectangle,
        Self::Ellipse,
        Self::Line,
        Self::Arrow,
        Self::Freehand,
        Self::Highlight,
        Self::Spotlight,
        Self::Callout,
        Self::Blur,
        Self::Pixelate,
        Self::Text,
        Self::Step,
        Self::Crop,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone)]
pub struct Annotation {
    pub tool: Tool,
    pub points: Vec<(f32, f32)>,
    pub color: [u8; 3],
    pub width: f32,
    pub text: String,
    pub step: u32,
}

impl Annotation {
    pub fn bounding_box(&self) -> Option<(f32, f32, f32, f32)> {
        match self.tool {
            Tool::Text => {
                let p = *self.points.first()?;
                let size = (self.width * 7.0).clamp(16.0, 96.0);
                let lines = self.text.split('\n').count().max(1) as f32;
                let w = text_width(&self.text, size, true).max(24.0);
                Some((p.0, p.1, p.0 + w, p.1 + size * 1.25 * lines))
            }
            Tool::Callout => {
                let p = *self.points.first()?;
                let size = (self.width * 5.0).clamp(15.0, 42.0);
                let lines = self.text.split('\n').count().max(1) as f32;
                let w = text_width(&self.text, size, true).max(60.0) + 28.0;
                let h = size * 1.25 * lines + 18.0;
                Some((p.0, p.1, p.0 + w, p.1 + h + 14.0))
            }
            Tool::Step => {
                let p = *self.points.first()?;
                let r = (self.width * 4.0).clamp(16.0, 48.0);
                Some((p.0 - r, p.1 - r, p.0 + r, p.1 + r))
            }
            _ => bounds(&self.points),
        }
    }

    pub fn hit_test(&self, px: f32, py: f32, tolerance: f32) -> bool {
        let Some((x0, y0, x1, y1)) = self.bounding_box() else {
            return false;
        };
        let pad = tolerance.max(self.width * 0.5 + 4.0);
        px >= x0 - pad && px <= x1 + pad && py >= y0 - pad && py <= y1 + pad
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        for p in &mut self.points {
            p.0 += dx;
            p.1 += dy;
        }
    }

    pub fn resize_from_corner(&mut self, corner: ResizeCorner, new_pos: (f32, f32)) {
        let Some((x0, y0, x1, y1)) = bounds(&self.points) else {
            return;
        };
        const MIN_SIZE: f32 = 4.0;
        let (nx0, ny0, nx1, ny1) = match corner {
            ResizeCorner::TopLeft => (new_pos.0.min(x1 - MIN_SIZE), new_pos.1.min(y1 - MIN_SIZE), x1, y1),
            ResizeCorner::TopRight => (x0, new_pos.1.min(y1 - MIN_SIZE), new_pos.0.max(x0 + MIN_SIZE), y1),
            ResizeCorner::BottomLeft => (new_pos.0.min(x1 - MIN_SIZE), y0, x1, new_pos.1.max(y0 + MIN_SIZE)),
            ResizeCorner::BottomRight => (x0, y0, new_pos.0.max(x0 + MIN_SIZE), new_pos.1.max(y0 + MIN_SIZE)),
        };

        match self.tool {
            Tool::Rectangle
            | Tool::Ellipse
            | Tool::Highlight
            | Tool::Spotlight
            | Tool::Blur
            | Tool::Pixelate => {
                self.points = vec![(nx0, ny0), (nx1, ny1)];
            }
            Tool::Line | Tool::Arrow | Tool::Freehand => {
                let old_w = x1 - x0;
                let old_h = y1 - y0;
                let new_w = nx1 - nx0;
                let new_h = ny1 - ny0;
                for p in &mut self.points {
                    let tx = if old_w.abs() > 1e-3 {
                        (p.0 - x0) / old_w
                    } else {
                        0.5
                    };
                    let ty = if old_h.abs() > 1e-3 {
                        (p.1 - y0) / old_h
                    } else {
                        0.5
                    };
                    p.0 = nx0 + tx * new_w;
                    p.1 = ny0 + ty * new_h;
                }
            }
            Tool::Text | Tool::Callout | Tool::Step | Tool::Select | Tool::Eyedropper | Tool::Crop => {}
        }
    }
}

fn dist_to_segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = vx * vx + vy * vy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - a.0) * vx + (py - a.1) * vy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + vx * t, a.1 + vy * t);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn draw_segment(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), width: f32, color: Rgba<u8>) {
    let pad = width.ceil() as i32 + 2;
    let x0 = (a.0.min(b.0) as i32 - pad).max(0);
    let x1 = (a.0.max(b.0) as i32 + pad).min(img.width() as i32 - 1);
    let y0 = (a.1.min(b.1) as i32 - pad).max(0);
    let y1 = (a.1.max(b.1) as i32 + pad).min(img.height() as i32 - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            // Pixel-centre distance + one-pixel coverage ramp gives smooth,
            // symmetric diagonals instead of stair-stepped hard edges.
            let distance = dist_to_segment(x as f32 + 0.5, y as f32 + 0.5, a, b);
            let coverage = (width / 2.0 + 0.5 - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let alpha = (color[3] as f32 * coverage).round() as u8;
                blend_pixel(img, x, y, Rgba([color[0], color[1], color[2], alpha]));
            }
        }
    }
}

fn bounds(points: &[(f32, f32)]) -> Option<(f32, f32, f32, f32)> {
    let first = *points.first()?;
    let mut b = (first.0, first.1, first.0, first.1);
    for p in points {
        b.0 = b.0.min(p.0);
        b.1 = b.1.min(p.1);
        b.2 = b.2.max(p.0);
        b.3 = b.3.max(p.1);
    }
    Some(b)
}

pub fn render_annotations(src: &RgbaImage, annotations: &[Annotation]) -> RgbaImage {
    let mut img = src.clone();
    for ann in annotations {
        let color = Rgba([ann.color[0], ann.color[1], ann.color[2], 255]);
        match ann.tool {
            Tool::Select | Tool::Eyedropper | Tool::Crop => {}
            Tool::Line | Tool::Freehand => {
                for pair in ann.points.windows(2) {
                    draw_segment(&mut img, pair[0], pair[1], ann.width, color);
                }
            }
            Tool::Arrow => {
                if ann.points.len() >= 2 {
                    let a = ann.points[0];
                    let b = *ann.points.last().unwrap();
                    draw_segment(&mut img, a, b, ann.width, color);
                    let angle = (b.1 - a.1).atan2(b.0 - a.0);
                    let len = (ann.width * 5.0).clamp(16.0, 64.0);
                    for da in [2.65, -2.65] {
                        let end = (
                            b.0 + len * (angle + da).cos(),
                            b.1 + len * (angle + da).sin(),
                        );
                        draw_segment(&mut img, b, end, ann.width, color);
                    }
                }
            }
            Tool::Rectangle
            | Tool::Highlight
            | Tool::Spotlight
            | Tool::Blur
            | Tool::Pixelate => {
                if let Some((x0, y0, x1, y1)) = bounds(&ann.points) {
                    // Snap outward to whole pixels so a selection never loses
                    // its final row/column to floating-point truncation.
                    let ix = x0.floor().clamp(0.0, img.width() as f32) as u32;
                    let iy = y0.floor().clamp(0.0, img.height() as f32) as u32;
                    let ex = x1.ceil().clamp(0.0, img.width() as f32) as u32;
                    let ey = y1.ceil().clamp(0.0, img.height() as f32) as u32;
                    let w = ex
                        .saturating_sub(ix)
                        .max(1)
                        .min(img.width().saturating_sub(ix));
                    let h = ey
                        .saturating_sub(iy)
                        .max(1)
                        .min(img.height().saturating_sub(iy));
                    if w == 0 || h == 0 {
                        continue;
                    }
                    match ann.tool {
                        Tool::Rectangle => {
                            draw_segment(&mut img, (x0, y0), (x1, y0), ann.width, color);
                            draw_segment(&mut img, (x1, y0), (x1, y1), ann.width, color);
                            draw_segment(&mut img, (x1, y1), (x0, y1), ann.width, color);
                            draw_segment(&mut img, (x0, y1), (x0, y0), ann.width, color);
                        }
                        Tool::Highlight => {
                            for y in iy..iy + h {
                                for x in ix..ix + w {
                                    blend_pixel(
                                        &mut img,
                                        x as i32,
                                        y as i32,
                                        Rgba([ann.color[0], ann.color[1], ann.color[2], 95]),
                                    );
                                }
                            }
                        }
                        Tool::Spotlight => {
                            // Dim everything outside the selected rectangle to focus attention.
                            let dim = Rgba([0, 0, 0, 155]);
                            let (iw, ih) = (img.width(), img.height());
                            for y in 0..ih {
                                for x in 0..iw {
                                    if x < ix || x >= ix + w || y < iy || y >= iy + h {
                                        blend_pixel(&mut img, x as i32, y as i32, dim);
                                    }
                                }
                            }
                            draw_segment(&mut img, (x0, y0), (x1, y0), 2.0, color);
                            draw_segment(&mut img, (x1, y0), (x1, y1), 2.0, color);
                            draw_segment(&mut img, (x1, y1), (x0, y1), 2.0, color);
                            draw_segment(&mut img, (x0, y1), (x0, y0), 2.0, color);
                        }
                        Tool::Blur => {
                            // Blur a padded crop, then feather the mask edge.
                            // This avoids both a hard rectangular seam and the
                            // bright/dark halo caused by blurring only inside
                            // the selected rectangle.
                            let sigma = (ann.width * 2.2).clamp(4.0, 28.0);
                            let pad = 18u32.max((sigma * 1.5).ceil() as u32);
                            let px = ix.saturating_sub(pad);
                            let py = iy.saturating_sub(pad);
                            let pw = (w + pad * 2).min(img.width() - px);
                            let ph = (h + pad * 2).min(img.height() - py);
                            let crop = imageops::crop_imm(&img, px, py, pw, ph).to_image();
                            let blurred = imageops::blur(&crop, sigma);
                            let feather = 7.0f32;
                            for y in iy..iy + h {
                                for x in ix..ix + w {
                                    let edge = (x - ix)
                                        .min(y - iy)
                                        .min(ix + w - 1 - x)
                                        .min(iy + h - 1 - y)
                                        as f32;
                                    let coverage = ((edge + 1.0) / feather).clamp(0.0, 1.0);
                                    let src = *blurred.get_pixel(x - px, y - py);
                                    let alpha = (src[3] as f32 * coverage).round() as u8;
                                    blend_pixel(
                                        &mut img,
                                        x as i32,
                                        y as i32,
                                        Rgba([src[0], src[1], src[2], alpha]),
                                    );
                                }
                            }
                        }
                        Tool::Pixelate => {
                            let block = (ann.width * 2.5).round().clamp(6.0, 40.0) as u32;
                            let crop = imageops::crop_imm(&img, ix, iy, w, h).to_image();
                            let small = imageops::resize(
                                &crop,
                                (w / block).max(1),
                                (h / block).max(1),
                                imageops::FilterType::Triangle,
                            );
                            let big = imageops::resize(&small, w, h, imageops::FilterType::Nearest);
                            imageops::overlay(&mut img, &big, ix as i64, iy as i64);
                        }
                        _ => unreachable!(),
                    }
                }
            }
            Tool::Ellipse => {
                if let Some((x0, y0, x1, y1)) = bounds(&ann.points) {
                    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                    let (rx, ry) = (((x1 - x0) / 2.0).max(1.0), ((y1 - y0) / 2.0).max(1.0));
                    let steps = ((rx + ry) * 4.0) as usize;
                    let mut prev = (cx + rx, cy);
                    for i in 1..=steps {
                        let t = i as f32 / steps as f32 * std::f32::consts::TAU;
                        let p = (cx + rx * t.cos(), cy + ry * t.sin());
                        draw_segment(&mut img, prev, p, ann.width, color);
                        prev = p;
                    }
                }
            }
            Tool::Text => {
                if let Some(p) = ann.points.first() {
                    let size = (ann.width * 7.0).clamp(16.0, 96.0);
                    draw_text(&mut img, p.0, p.1, &ann.text, size, color, true);
                }
            }
            Tool::Callout => {
                if let Some(p) = ann.points.first() {
                    let size = (ann.width * 5.0).clamp(15.0, 42.0);
                    let lines = ann.text.split('\n').count().max(1) as f32;
                    let tw = text_width(&ann.text, size, true).max(60.0);
                    let bw = tw + 28.0;
                    let bh = size * 1.25 * lines + 18.0;
                    let radius = 10.0f32.min(bh / 2.0);
                    let x0 = p.0.floor().max(0.0) as u32;
                    let y0 = p.1.floor().max(0.0) as u32;
                    let x1 = (p.0 + bw).ceil().min(img.width() as f32) as u32;
                    let y1 = (p.1 + bh).ceil().min(img.height() as f32) as u32;
                    let cx = p.0 + bw / 2.0;
                    let cy = p.1 + bh / 2.0;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let qx = (x as f32 + 0.5 - cx).abs() - (bw / 2.0 - radius);
                            let qy = (y as f32 + 0.5 - cy).abs() - (bh / 2.0 - radius);
                            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
                            let cov = (0.5 - d).clamp(0.0, 1.0);
                            if cov > 0.0 {
                                let a = (238.0 * cov).round() as u8;
                                blend_pixel(&mut img, x as i32, y as i32, Rgba([color[0], color[1], color[2], a]));
                            }
                        }
                    }
                    // Small speech bubble tail at bottom-left
                    let tail_x = p.0 + 22.0;
                    let tail_y = p.1 + bh;
                    for dy in 0..14 {
                        let span = (14 - dy) as i32;
                        for dx in 0..span {
                            blend_pixel(
                                &mut img,
                                (tail_x as i32 + dx).max(0),
                                (tail_y as i32 + dy).max(0),
                                Rgba([color[0], color[1], color[2], 238]),
                            );
                        }
                    }
                    draw_text(
                        &mut img,
                        p.0 + 14.0,
                        p.1 + 8.0,
                        &ann.text,
                        size,
                        Rgba([255, 255, 255, 255]),
                        true,
                    );
                }
            }
            Tool::Step => {
                if let Some(p) = ann.points.first() {
                    let r = (ann.width * 4.0).clamp(16.0, 48.0);
                    for y in (p.1 - r - 1.0).floor() as i32..=(p.1 + r + 1.0).ceil() as i32 {
                        for x in (p.0 - r - 1.0).floor() as i32..=(p.0 + r + 1.0).ceil() as i32 {
                            let distance = ((x as f32 + 0.5 - p.0).powi(2)
                                + (y as f32 + 0.5 - p.1).powi(2))
                            .sqrt();
                            let coverage = (r + 0.5 - distance).clamp(0.0, 1.0);
                            if coverage > 0.0 {
                                let alpha = (color[3] as f32 * coverage).round() as u8;
                                blend_pixel(
                                    &mut img,
                                    x,
                                    y,
                                    Rgba([color[0], color[1], color[2], alpha]),
                                );
                            }
                        }
                    }
                    let label = ann.step.to_string();
                    let size = r * 1.15;
                    let w = text_width(&label, size, true);
                    draw_text(
                        &mut img,
                        p.0 - w / 2.0,
                        p.1 - size / 2.0,
                        &label,
                        size,
                        Rgba([255, 255, 255, 255]),
                        true,
                    );
                }
            }
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_annotation_is_antialiased() {
        let src = RgbaImage::from_pixel(80, 80, Rgba([255, 255, 255, 255]));
        let ann = Annotation {
            tool: Tool::Line,
            points: vec![(8.0, 72.0), (72.0, 8.0)],
            color: [0, 0, 0],
            width: 5.0,
            text: String::new(),
            step: 0,
        };
        let out = render_annotations(&src, &[ann]);
        assert!(out.pixels().any(|p| p[0] > 0 && p[0] < 255));
        assert!(out.pixels().any(|p| p[0] == 0));
    }

    #[test]
    fn resize_from_corner_rectangle_all_corners() {
        let mut ann = Annotation {
            tool: Tool::Rectangle,
            points: vec![(10.0, 20.0), (110.0, 120.0)],
            color: [255, 0, 0],
            width: 3.0,
            text: String::new(),
            step: 0,
        };
        ann.resize_from_corner(ResizeCorner::BottomRight, (160.0, 180.0));
        assert_eq!(ann.bounding_box(), Some((10.0, 20.0, 160.0, 180.0)));

        ann.resize_from_corner(ResizeCorner::TopLeft, (30.0, 40.0));
        assert_eq!(ann.bounding_box(), Some((30.0, 40.0, 160.0, 180.0)));

        ann.resize_from_corner(ResizeCorner::TopRight, (200.0, 10.0));
        assert_eq!(ann.bounding_box(), Some((30.0, 10.0, 200.0, 180.0)));

        ann.resize_from_corner(ResizeCorner::BottomLeft, (0.0, 220.0));
        assert_eq!(ann.bounding_box(), Some((0.0, 10.0, 200.0, 220.0)));

        // Clamps to minimum 4px rather than inverting
        ann.resize_from_corner(ResizeCorner::TopLeft, (500.0, 500.0));
        assert_eq!(ann.bounding_box(), Some((196.0, 216.0, 200.0, 220.0)));
    }

    #[test]
    fn resize_from_corner_preserves_arrow_direction_and_scales_freehand() {
        let mut arrow = Annotation {
            tool: Tool::Arrow,
            points: vec![(10.0, 100.0), (110.0, 20.0)],
            color: [0, 0, 255],
            width: 4.0,
            text: String::new(),
            step: 0,
        };
        arrow.resize_from_corner(ResizeCorner::BottomRight, (210.0, 180.0));
        // Still goes from bottom-left (10, 180) to top-right (210, 20)
        assert!((arrow.points[0].0 - 10.0).abs() < 0.01);
        assert!((arrow.points[0].1 - 180.0).abs() < 0.01);
        assert!((arrow.points[1].0 - 210.0).abs() < 0.01);
        assert!((arrow.points[1].1 - 20.0).abs() < 0.01);

        let mut freehand = Annotation {
            tool: Tool::Freehand,
            points: vec![(0.0, 0.0), (50.0, 50.0), (100.0, 100.0)],
            color: [0, 0, 0],
            width: 2.0,
            text: String::new(),
            step: 0,
        };
        freehand.resize_from_corner(ResizeCorner::BottomRight, (200.0, 300.0));
        assert!((freehand.points[1].0 - 100.0).abs() < 0.01);
        assert!((freehand.points[1].1 - 150.0).abs() < 0.01);
        assert_eq!(freehand.bounding_box(), Some((0.0, 0.0, 200.0, 300.0)));
    }

    #[test]
    fn multiline_text_and_callout_bounding_box_scales_with_lines() {
        let one_line = Annotation {
            tool: Tool::Text,
            points: vec![(10.0, 10.0)],
            color: [0, 0, 0],
            width: 4.0,
            text: "Line 1".into(),
            step: 0,
        };
        let three_lines = Annotation {
            text: "Line 1\nLine 2\nLine 3".into(),
            ..one_line.clone()
        };
        let (_, y0_a, _, y1_a) = one_line.bounding_box().unwrap();
        let (_, y0_b, _, y1_b) = three_lines.bounding_box().unwrap();
        assert!(((y1_b - y0_b) - (y1_a - y0_a) * 3.0).abs() < 0.01);
    }
}
