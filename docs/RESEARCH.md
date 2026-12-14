# Nghiên cứu GitHub và quyết định kỹ thuật

Ngày rà soát: 14/12/2026.

## Repo tham khảo
- ShareX / ShareX-Rust — chuẩn tính năng chụp vùng/full/cửa sổ/cuộn, chú thích, hiệu ứng, OCR/QR, workflow phím tắt: https://github.com/ShareX/ShareX-Rust
- nashaofu/xcap — thư viện Rust chụp monitor/cửa sổ/vùng và quay khung hình; Windows dùng DXGI, tùy chọn Windows Graphics Capture bằng feature `wgc`: https://github.com/nashaofu/xcap
- Busbar2297/screenit — Rust + egui native Windows, vùng/cửa sổ/cuộn, chú thích, OCR, MP4 mic/system/webcam, workspace phân lớp: https://github.com/Busbar2297/screenit
- takeflow-oficial/takeshot — Rust + egui, tray, PrintScreen, chú thích, nền/watermark: https://github.com/takeflow-oficial/takeshot
- mmdk11278-hub/cliprec — Rust quay MP4, highlight con trỏ, webcam bubble, chụp khi đang quay, installer tự chứa: https://github.com/mmdk11278-hub/cliprec
- catalingrigoriev285/openclip — egui region picker, Windows.Graphics.Capture, OpenH264/LAME: https://github.com/catalingrigoriev285/openclip

## Quyết định v1
- UI: egui/eframe native, không Electron/webview; font Noto Sans nhúng để hiển thị và vẽ chữ tiếng Việt.
- Capture: xcap; trên Windows bật `wgc` (Windows Graphics Capture), fallback theo backend của xcap.
- Video: khung RGBA từ xcap ghi CFR vào FFmpeg (H.264/VP9/GIF, AAC/Opus, webcam overlay). FFmpeg là sidecar thay được, không khóa cứng encoder; đường nâng cấp là Media Foundation native khi cần bỏ sidecar.
- Overlay vùng: đóng băng màn hình rồi kéo chọn, kèm kính lúp/mã màu/kích thước như ShareX/Flameshot.
- Riêng tư: cửa sổ ứng dụng dùng `WDA_EXCLUDEFROMCAPTURE` trên Windows để không lọt vào ảnh/video; không telemetry, không tự upload.
- Module hóa theo trách nhiệm để thay backend capture/encoder mà không sửa UI.

## Roadmap cao cấp tiếp theo
1. Media Foundation encoder native + WASAPI loopback để bỏ phụ thuộc FFmpeg/Stereo Mix.
2. Bám cửa sổ khi quay bằng Windows.Graphics.Capture item theo HWND.
3. Chụp cuộn bám DOM/ảnh chồng lấp nâng cao, chụp menu/object/freehand, multi-area.
4. Editor layer thật: chọn/di chuyển/xóa từng đối tượng, spotlight, magnify callout, emoji/sticker.
5. Upload đích tùy chọn (S3/WebDAV/Imgur) với khóa lưu trong Windows Credential Manager, workflow sau chụp.
6. Ký số installer, auto-update, crash report opt-in.
