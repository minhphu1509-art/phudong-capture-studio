#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    pub fn from_points(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        // Snap outward: the selected pixels are [floor(min), ceil(max)).
        // Rounding origin and size independently can shift a region by one
        // pixel or drop its last row/column on scaled displays.
        let left = x1.min(x2).floor().max(0.0) as u32;
        let top = y1.min(y2).floor().max(0.0) as u32;
        let right = x1.max(x2).ceil().max(0.0) as u32;
        let bottom = y1.max(y2).ceil().max(0.0) as u32;
        Self {
            x: left,
            y: top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
    }
    pub fn clamp_to(self, max_w: u32, max_h: u32) -> Option<Self> {
        if self.x >= max_w || self.y >= max_h {
            return None;
        }
        let width = self.width.min(max_w - self.x);
        let height = self.height.min(max_h - self.y);
        (width >= 2 && height >= 2).then_some(Self {
            width,
            height,
            ..self
        })
    }
    pub fn even(self) -> Self {
        Self {
            width: (self.width / 2 * 2).max(2),
            height: (self.height / 2 * 2).max(2),
            ..self
        }
    }
    pub fn area(self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

pub fn fit_size(src_w: u32, src_h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    if src_w == 0 || src_h == 0 {
        return (0.0, 0.0);
    }
    let scale = (max_w / src_w as f32).min(max_h / src_h as f32).min(1.0);
    (src_w as f32 * scale, src_h as f32 * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rect_normalizes_drag_direction() {
        assert_eq!(
            Rect::from_points(90.0, 80.0, 10.0, 20.0),
            Rect {
                x: 10,
                y: 20,
                width: 80,
                height: 60
            }
        );
    }
    #[test]
    fn rect_snaps_outward_to_whole_pixels() {
        assert_eq!(
            Rect::from_points(10.8, 20.2, 90.1, 80.9),
            Rect {
                x: 10,
                y: 20,
                width: 81,
                height: 61
            }
        );
    }

    #[test]
    fn rect_clamps_and_makes_even() {
        assert_eq!(
            Rect {
                x: 90,
                y: 90,
                width: 51,
                height: 41
            }
            .clamp_to(100, 100)
            .unwrap()
            .even(),
            Rect {
                x: 90,
                y: 90,
                width: 10,
                height: 10
            }
        );
    }
}
