#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use phudong_capture_studio::app::CaptureApp;
use phudong_capture_studio::capture;
use phudong_capture_studio::geometry::Rect;
use phudong_capture_studio::recorder::{self, RecordConfig};
use phudong_capture_studio::settings::{Settings, VideoQuality};
use phudong_capture_studio::tools;
use std::path::PathBuf;
use std::time::Duration;

fn print_help() {
    println!(
        "PhuDong Capture Studio 1.1.0\n\n\
         Không tham số: mở giao diện.\n\n\
         CLI:\n  \
         --capture full|window|region X Y W H [--monitor N] [--output FILE]\n  \
         --record SECONDS [--monitor N] [--region X Y W H] [--fps N] [--quality sharp|balanced|compact] [--output FILE]\n  \
         --list-monitors\n  \
         --list-windows\n  \
         --help"
    );
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn run_cli(args: &[String]) -> anyhow::Result<bool> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Ok(true);
    }
    let settings = Settings::load();
    if args.iter().any(|a| a == "--list-monitors") {
        for m in capture::monitors()? {
            println!(
                "{}: {} {}x{} @ {},{} scale {} {}Hz{}",
                m.index,
                m.name,
                m.width,
                m.height,
                m.x,
                m.y,
                m.scale,
                m.frequency,
                if m.primary { " primary" } else { "" }
            );
        }
        return Ok(true);
    }
    if args.iter().any(|a| a == "--list-windows") {
        for w in capture::windows()? {
            println!(
                "{}: [{}] {} {}x{} browser={} minimized={}",
                w.index, w.app_name, w.title, w.width, w.height, w.is_browser, w.minimized
            );
        }
        return Ok(true);
    }
    if let Some(mode) = arg_value(args, "--capture") {
        let monitor: usize = arg_value(args, "--monitor")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(capture::primary_monitor_index);
        let image = match mode.as_str() {
            "full" => capture::capture_monitor(monitor)?,
            "all" => capture::capture_all_monitors()?,
            "window" => capture::capture_focused_window()?,
            "region" => {
                let pos = args.iter().position(|a| a == "--capture").unwrap();
                let nums: Vec<u32> = args
                    .iter()
                    .skip(pos + 2)
                    .take(4)
                    .filter_map(|v| v.parse().ok())
                    .collect();
                if nums.len() != 4 {
                    anyhow::bail!("--capture region cần X Y W H");
                }
                capture::capture_region(
                    monitor,
                    Rect {
                        x: nums[0],
                        y: nums[1],
                        width: nums[2],
                        height: nums[3],
                    },
                )?
            }
            other => anyhow::bail!("Chế độ chụp không hỗ trợ: {other}"),
        };
        let output = arg_value(args, "--output")
            .map(PathBuf::from)
            .unwrap_or_else(|| settings.output_path("capture", settings.image_format.extension()));
        tools::save_image(
            &image,
            &output,
            settings.image_format,
            settings.jpeg_quality,
        )?;
        println!("{}", output.display());
        return Ok(true);
    }
    if let Some(seconds) = arg_value(args, "--record") {
        let seconds: u64 = seconds
            .parse()
            .map_err(|_| anyhow::anyhow!("Số giây không hợp lệ"))?;
        let monitor: usize = arg_value(args, "--monitor")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(capture::primary_monitor_index);
        let origin = capture::monitors()?
            .get(monitor)
            .map(|m| (m.x, m.y))
            .unwrap_or((0, 0));
        let region = arg_value(args, "--region").and_then(|_| {
            let pos = args.iter().position(|a| a == "--region")?;
            let nums: Vec<u32> = args
                .iter()
                .skip(pos + 1)
                .take(4)
                .filter_map(|v| v.parse().ok())
                .collect();
            (nums.len() == 4).then_some(Rect {
                x: nums[0],
                y: nums[1],
                width: nums[2],
                height: nums[3],
            })
        });
        let output = arg_value(args, "--output")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                settings.video_output_path("record", settings.video_format.extension())
            });
        let handle = recorder::start_recording(RecordConfig {
            monitor_index: monitor,
            monitor_origin: origin,
            region,
            fps: arg_value(args, "--fps")
                .and_then(|v| v.parse().ok())
                .unwrap_or(settings.video_fps),
            format: settings.video_format,
            quality: match arg_value(args, "--quality").as_deref() {
                Some("balanced") => VideoQuality::Balanced,
                Some("compact") => VideoQuality::Compact,
                _ => VideoQuality::Sharp,
            },
            bitrate_kbps: settings.video_bitrate_kbps,
            use_hw_encoder: settings.use_hw_encoder,
            output,
            ffmpeg_path: settings.ffmpeg_path.clone(),
            audio_device: None,
            audio_device_2: None,
            webcam_device: None,
            webcam_width: settings.webcam_width,
            webcam_position: settings.webcam_position,
            webcam_round: settings.webcam_round,
            webcam_mirror: settings.webcam_mirror,
            webcam_border: settings.webcam_border,
            webcam_only: false,
            cursor_highlight: settings.cursor_highlight,
            click_ripple: settings.click_ripple,
            keystroke_hud: settings.keystroke_hud,
            auto_zoom: settings.auto_zoom,
            video_frame_color: None,
        })?;
        std::thread::sleep(Duration::from_secs(seconds));
        let path = handle.stop()?;
        println!("{}", path.display());
        return Ok(true);
    }
    Ok(false)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if run_cli(&args)? {
        return Ok(());
    }
    let _instance_guard = match phudong_capture_studio::platform::acquire_single_instance() {
        Some(g) => g,
        None => return Ok(()),
    };
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .map(|img| {
            let rgba = img.to_rgba8();
            eframe::egui::IconData {
                width: rgba.width(),
                height: rgba.height(),
                rgba: rgba.into_raw(),
            }
        })
        .ok();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("PhuDong Capture Studio")
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([980.0, 640.0])
            .with_icon(icon.unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native(
        "PhuDong Capture Studio",
        options,
        Box::new(|cc| Ok(Box::new(CaptureApp::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("Không mở được giao diện: {e}"))?;
    Ok(())
}
