use image::{Rgba, RgbaImage, imageops};
use phudong_capture_studio::effects::{apply_frame, draw_text};
use phudong_capture_studio::settings::{FrameStyle, Settings};

fn synthetic_capture() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(520, 320, Rgba([248, 249, 252, 255]));
    for y in 0..72 {
        for x in 0..520 {
            img.put_pixel(x, y, Rgba([24, 29, 38, 255]));
        }
    }
    draw_text(
        &mut img,
        28.0,
        20.0,
        "PhuDong Capture Studio",
        30.0,
        Rgba([255, 255, 255, 255]),
        true,
    );
    draw_text(
        &mut img,
        30.0,
        98.0,
        "Chữ tiếng Việt sắc nét: chụp màn hình, cửa sổ, vùng chọn",
        22.0,
        Rgba([24, 29, 38, 255]),
        false,
    );
    draw_text(
        &mut img,
        30.0,
        136.0,
        "Đường chéo và góc bo phải mượt, không răng cưa thô.",
        20.0,
        Rgba([71, 85, 105, 255]),
        false,
    );
    for i in 0..420 {
        let x = 40 + i;
        let y = 285 - i / 3;
        for dy in -2..=2 {
            img.put_pixel(x, (y as i32 + dy) as u32, Rgba([255, 59, 48, 255]));
        }
    }
    for (i, color) in [
        [255, 122, 26],
        [14, 165, 233],
        [34, 197, 94],
        [168, 85, 247],
    ]
    .iter()
    .enumerate()
    {
        for y in 190..235 {
            for x in (34 + i * 112)..(126 + i * 112) {
                img.put_pixel(x as u32, y, Rgba([color[0], color[1], color[2], 255]));
            }
        }
    }
    img
}

fn panel(src: &RgbaImage, label: &str, settings: Settings) -> RgbaImage {
    let framed = apply_frame(src, &settings);
    let mut out = RgbaImage::from_pixel(620, 470, Rgba([15, 18, 24, 255]));
    draw_text(
        &mut out,
        24.0,
        18.0,
        label,
        25.0,
        Rgba([255, 255, 255, 255]),
        true,
    );
    let x = (620 - framed.width()) / 2;
    imageops::overlay(&mut out, &framed, x as i64, 72);
    out
}

fn main() -> anyhow::Result<()> {
    let src = synthetic_capture();
    let panels = [
        panel(&src, "Mặc định: không khung, 0 px", Settings::default()),
        panel(
            &src,
            "Gradient: độ dày 4 px",
            Settings {
                frame_style: FrameStyle::Gradient,
                frame_width: 4,
                frame_padding: 28,
                corner_radius: 22,
                ..Default::default()
            },
        ),
        panel(
            &src,
            "Neon: độ dày 12 px",
            Settings {
                frame_style: FrameStyle::Neon,
                frame_width: 12,
                frame_padding: 28,
                corner_radius: 28,
                ..Default::default()
            },
        ),
        panel(
            &src,
            "Khung màu: độ dày 24 px",
            Settings {
                frame_style: FrameStyle::Solid,
                frame_width: 24,
                frame_padding: 18,
                corner_radius: 18,
                ..Default::default()
            },
        ),
    ];
    let mut canvas = RgbaImage::from_pixel(1240, 940, Rgba([15, 18, 24, 255]));
    for (i, panel) in panels.iter().enumerate() {
        imageops::overlay(
            &mut canvas,
            panel,
            ((i % 2) * 620) as i64,
            ((i / 2) * 470) as i64,
        );
    }
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "docs/qa-frame-preview.png".into());
    canvas.save(&output)?;
    println!("{output}");
    Ok(())
}
