use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, Margin, RichText, Stroke, StrokeKind, Vec2,
};

/// Ant Design 5.x inspired semantic color & spacing tokens for Light and Dark modes.
#[derive(Debug, Clone, Copy)]
pub struct AntTokens {
    pub dark: bool,
    pub primary: Color32,
    pub primary_bg: Color32,
    pub primary_border: Color32,
    pub success: Color32,
    pub success_bg: Color32,
    pub warning: Color32,
    pub warning_bg: Color32,
    pub error: Color32,
    pub error_bg: Color32,
    pub bg_layout: Color32,
    pub bg_container: Color32,
    pub bg_elevated: Color32,
    pub bg_subtle: Color32,
    pub border: Color32,
    pub border_secondary: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub text_on_primary: Color32,
}

impl AntTokens {
    pub fn from_settings(dark: bool, accent: [u8; 3]) -> Self {
        let primary = Color32::from_rgb(accent[0], accent[1], accent[2]);
        let luma = 0.299 * accent[0] as f32 + 0.587 * accent[1] as f32 + 0.114 * accent[2] as f32;
        let text_on_primary = if luma > 170.0 {
            Color32::from_rgb(20, 24, 32)
        } else {
            Color32::WHITE
        };
        if dark {
            Self {
                dark: true,
                primary,
                primary_bg: primary.gamma_multiply(0.18),
                primary_border: primary.gamma_multiply(0.45),
                success: Color32::from_rgb(82, 196, 26),
                success_bg: Color32::from_rgba_unmultiplied(82, 196, 26, 28),
                warning: Color32::from_rgb(250, 173, 20),
                warning_bg: Color32::from_rgba_unmultiplied(250, 173, 20, 28),
                error: Color32::from_rgb(255, 77, 79),
                error_bg: Color32::from_rgba_unmultiplied(255, 77, 79, 28),
                bg_layout: Color32::from_rgb(18, 20, 24),
                bg_container: Color32::from_rgb(26, 29, 36),
                bg_elevated: Color32::from_rgb(34, 38, 46),
                bg_subtle: Color32::from_rgb(30, 34, 42),
                border: Color32::from_rgb(52, 58, 68),
                border_secondary: Color32::from_rgb(42, 46, 56),
                text_primary: Color32::from_rgba_unmultiplied(255, 255, 255, 224),
                text_secondary: Color32::from_rgba_unmultiplied(255, 255, 255, 165),
                text_tertiary: Color32::from_rgba_unmultiplied(255, 255, 255, 145),
                text_on_primary,
            }
        } else {
            Self {
                dark: false,
                primary,
                primary_bg: Color32::from_rgb(
                    ((255 - accent[0]) as f32 * 0.88 + accent[0] as f32) as u8,
                    ((255 - accent[1]) as f32 * 0.88 + accent[1] as f32) as u8,
                    ((255 - accent[2]) as f32 * 0.88 + accent[2] as f32) as u8,
                ),
                primary_border: primary.gamma_multiply(0.5),
                success: Color32::from_rgb(56, 158, 13),
                success_bg: Color32::from_rgb(246, 255, 237),
                warning: Color32::from_rgb(212, 136, 6),
                warning_bg: Color32::from_rgb(255, 251, 230),
                error: Color32::from_rgb(207, 19, 34),
                error_bg: Color32::from_rgb(255, 242, 240),
                bg_layout: Color32::from_rgb(245, 247, 250),
                bg_container: Color32::from_rgb(255, 255, 255),
                bg_elevated: Color32::from_rgb(255, 255, 255),
                bg_subtle: Color32::from_rgb(250, 250, 252),
                border: Color32::from_rgb(217, 221, 228),
                border_secondary: Color32::from_rgb(236, 239, 244),
                text_primary: Color32::from_rgba_unmultiplied(0, 0, 0, 224),
                text_secondary: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                text_tertiary: Color32::from_rgba_unmultiplied(0, 0, 0, 145),
                text_on_primary,
            }
        }
    }
}

pub fn apply_ant_theme(ctx: &egui::Context, tokens: &AntTokens) {
    let mut visuals = if tokens.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = tokens.bg_layout;
    visuals.window_fill = tokens.bg_elevated;
    visuals.extreme_bg_color = if tokens.dark {
        Color32::from_rgb(12, 14, 17)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    visuals.faint_bg_color = tokens.bg_subtle;

    let radius = CornerRadius::same(6);
    visuals.widgets.noninteractive.bg_fill = tokens.bg_container;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens.border_secondary);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, tokens.text_primary);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = tokens.bg_container;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, tokens.text_primary);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = tokens.primary_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.primary);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, tokens.primary);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = tokens.primary;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, tokens.primary);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, tokens.text_on_primary);
    visuals.widgets.active.corner_radius = radius;

    visuals.selection.bg_fill = tokens.primary_bg;
    visuals.selection.stroke = Stroke::new(1.0, tokens.primary);
    visuals.hyperlink_color = tokens.primary;
    visuals.override_text_color = Some(tokens.text_primary);
    visuals.weak_text_color = Some(tokens.text_secondary);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, tokens.border);

    ctx.set_visuals(visuals);
    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.window_margin = Margin::same(12);
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(22.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new(12.0, FontFamily::Proportional),
        );
    });
}

pub fn ant_card<R>(
    ui: &mut egui::Ui,
    tokens: &AntTokens,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::default()
        .fill(tokens.bg_container)
        .stroke(Stroke::new(1.0, tokens.border_secondary))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| ui.vertical(add).inner)
        .inner
}

pub fn ant_tag(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::default()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(fg).strong());
        });
}

pub fn ant_alert(ui: &mut egui::Ui, title: &str, fg: Color32, bg: Color32) {
    egui::Frame::default()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.4)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, fg);
                ui.label(RichText::new(title).size(13.0).color(fg));
            });
        });
}

pub fn ant_primary_button(
    ui: &mut egui::Ui,
    tokens: &AntTokens,
    label: impl Into<String>,
    min_size: Vec2,
) -> egui::Response {
    let text = RichText::new(label.into())
        .color(tokens.text_on_primary)
        .strong();
    ui.add(
        egui::Button::new(text)
            .fill(tokens.primary)
            .stroke(Stroke::new(1.0, tokens.primary))
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

pub fn ant_danger_button(
    ui: &mut egui::Ui,
    tokens: &AntTokens,
    label: impl Into<String>,
    min_size: Vec2,
) -> egui::Response {
    let text = RichText::new(label.into()).color(Color32::WHITE).strong();
    ui.add(
        egui::Button::new(text)
            .fill(tokens.error)
            .stroke(Stroke::new(1.0, tokens.error))
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

pub fn ant_segmented_tab(
    ui: &mut egui::Ui,
    tokens: &AntTokens,
    selected: bool,
    label: &str,
) -> egui::Response {
    let fill = if selected {
        tokens.primary_bg
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(1.0, tokens.primary_border)
    } else {
        Stroke::new(1.0, Color32::TRANSPARENT)
    };
    let fg = if selected {
        tokens.primary
    } else {
        tokens.text_secondary
    };
    ui.add(
        egui::Button::new(RichText::new(label).color(fg).strong())
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn draw_checkerboard(painter: &egui::Painter, rect: egui::Rect, dark: bool) {
    let (c_a, c_b) = if dark {
        (Color32::from_rgb(28, 31, 38), Color32::from_rgb(38, 42, 52))
    } else {
        (
            Color32::from_rgb(238, 240, 244),
            Color32::from_rgb(220, 224, 232),
        )
    };
    painter.rect_filled(rect, CornerRadius::ZERO, c_a);
    let visible = rect.intersect(painter.clip_rect());
    if visible.is_positive() {
        let tile = 10.0;
        let col_start = ((visible.min.x - rect.min.x) / tile).floor().max(0.0) as usize;
        let col_end = ((visible.max.x - rect.min.x) / tile).ceil().max(0.0) as usize;
        let row_start = ((visible.min.y - rect.min.y) / tile).floor().max(0.0) as usize;
        let row_end = ((visible.max.y - rect.min.y) / tile).ceil().max(0.0) as usize;
        for row in row_start..row_end {
            let y0 = rect.min.y + row as f32 * tile;
            let y1 = (y0 + tile).min(rect.max.y);
            for col in col_start..col_end {
                if (row + col) % 2 == 1 {
                    let x0 = rect.min.x + col as f32 * tile;
                    let x1 = (x0 + tile).min(rect.max.x);
                    painter.rect_filled(
                        egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1)),
                        CornerRadius::ZERO,
                        c_b,
                    );
                }
            }
        }
    }
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(
            1.0,
            if dark {
                Color32::from_rgb(55, 60, 70)
            } else {
                Color32::from_rgb(210, 215, 222)
            },
        ),
        StrokeKind::Outside,
    );
}
