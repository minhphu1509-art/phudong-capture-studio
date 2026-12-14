# PhuDong Capture Studio

<p align="center">
  <img src="assets/icon.png" alt="PhuDong Capture Studio" width="112" />
</p>

Phần mềm chụp màn hình và quay video màn hình native bằng **Rust** cho Windows 10/11, giao diện **Ant Design 5.x** hiện đại (hỗ trợ cả chế độ Sáng/Tối), tối ưu hiệu năng và trải nghiệm người dùng.

## Cài đặt & Bắt đầu nhanh

### 1. Chọn bản cài đặt
- **Bản cài đặt (`PhuDongCaptureStudio-Setup-*.exe`)** — *Khuyên dùng*: Chạy trực tiếp (không cần quyền Admin), tự tạo shortcut trên Desktop & Start Menu, hỗ trợ gỡ cài đặt sạch qua Windows Settings.
- **Bản Portable (`PhuDongCaptureStudio-Portable-*.zip`)**: Giải nén vào thư mục bất kỳ và chạy `PhuDongCaptureStudio.exe`, không ghi registry cài đặt.

### 2. Bật quay video (FFmpeg) & OCR (Tesseract)
- **FFmpeg (quay MP4/WebM/GIF, cắt video, xuất GIF)**: Mở mục **Cài đặt** trong ứng dụng và bấm nút **Tải FFmpeg tự động (1-click)** để tải và cài đặt vào thư mục `tools\ffmpeg.exe` (hoặc đặt sẵn `ffmpeg.exe` cạnh ứng dụng).
- **Tesseract OCR (nhận dạng văn bản ngoại tuyến)**: Tùy chọn — cài đặt [Tesseract OCR cho Windows](https://github.com/UB-Mannheim/tesseract/wiki) (kèm gói ngôn ngữ `vie` / `eng`), sau đó ứng dụng tự nhận diện hoặc chọn đường dẫn `tesseract.exe` trong **Cài đặt**.

### 3. Phím tắt toàn cục mặc định
| Phím tắt | Chức năng |
| --- | --- |
| `PrintScreen` | Chụp vùng thông minh (click bắt cửa sổ hoặc kéo chọn vùng) |
| `Ctrl + PrintScreen` | Chụp toàn màn hình |
| `Alt + PrintScreen` | Chụp cửa sổ đang hoạt động |
| `Shift + PrintScreen` | Bắt đầu / Dừng quay video màn hình |

## Tính năng nổi bật

### Chụp màn hình
- **Chụp vùng thông minh**: Tự động bắt khung cửa sổ khi rê chuột (click 1 lần để chụp cửa sổ hoặc kéo thả để chọn vùng tự do), kính lúp phóng đại, tọa độ, mã màu HEX, `Esc` để hủy.
- **Đa màn hình & Cửa sổ**: Chụp toàn màn hình từng monitor, ghép tất cả monitor, chụp cửa sổ ứng dụng/trình duyệt theo ID ổn định (tự cắt viền trong suốt), chụp cửa sổ đang hoạt động, chụp lại vùng gần nhất, độ trễ 0–10 giây, tự ẩn ứng dụng khi chụp.
- **Chụp cuộn trang tự động (Beta)**: Tự cuộn và ghép các khung hình theo độ chồng lấp.
- **Phím tắt toàn cục & Khay hệ thống**: `PrintScreen` (vùng), `Ctrl+PrintScreen` (toàn màn hình), `Alt+PrintScreen` (cửa sổ), `Shift+PrintScreen` (quay/dừng).
- **Thanh công cụ nổi nằm ngang phía trên màn hình**: Bấm **Thu gọn thanh trên** trên Header để chuyển thành thanh điều khiển mini luôn nổi trên cùng (kéo di chuyển tự do, tự ẩn khỏi ảnh/video chụp), truy cập nhanh 1 click Chụp vùng / Toàn màn / Cửa sổ / Cuộn / Quay & Dừng video.

### Trình sửa ảnh 3 vùng (Studio Layout)
- **Bố cục Ant Design trực quan**: Thanh công cụ gọn trên cùng, canvas chỉnh sửa rộng ở trung tâm, và panel Inspector bên phải chia 3 tab (**Chú thích**, **Khung**, **Màu sắc**).
- **Chú thích đầy đủ & tương tác trực tiếp**:
  - Công cụ: `Chọn` (click chọn, kéo di chuyển, đổi màu/độ dày, sửa chữ, nhấn `Delete` để xóa từng đối tượng), `Lấy màu (Eyedropper)`, `Khung`, `Ellipse`, `Đường`, `Mũi tên`, `Vẽ tay`, `Tô sáng`, `Nổi bật (Spotlight)`, `Ghi chú (Callout)`, `Làm mờ`, `Pixelate`, `Chữ`, `Số bước`, `Cắt ảnh`.
  - Hỗ trợ Undo/Redo an toàn (giữ nguyên snapshot chú thích khi cắt/xoay/lật/resize).
- **Hiệu ứng & Khung ảnh**:
  - Xoay, lật, đổi kích thước 25–200% (Lanczos3); chỉnh độ sáng, tương phản, bão hòa, mờ, đen trắng, sepia, âm bản, làm nét unsharp mask ít halo.
  - Mặc định không khung (pixel-exact); tùy chọn khung màu, gradient, neon, kính/bóng đổ, Polaroid với viền vẽ ngoài ảnh, bo góc anti-aliasing, watermark.
  - Cache render nhiều tầng giúp kéo thanh trượt mượt mà.
- **Tiện ích thông minh**: Ghim ảnh luôn trên cùng (hỗ trợ zoom bằng cuộn chuột, Sao chép, Lưu), OCR ngoại tuyến bằng Tesseract (chạy nền không treo UI), quét mã QR.

### Quay video & Hậu kỳ nhanh
- **Quay video đa định dạng**: MP4 (H.264), WebM (VP9), GIF; 15/24/30/60 FPS; 3 mức chất lượng (**Sắc nét / Cân bằng / Dung lượng nhẹ**); tùy chọn **Tăng tốc phần cứng GPU** (`h264_nvenc` / `h264_qsv` / `h264_amf`).
- **Tiện ích khi quay**: Đếm ngược, tạm dừng/tiếp tục, vòng sáng con trỏ anti-alias (tối ưu tái sử dụng buffer), chụp ảnh trong lúc quay, thu âm thanh DirectShow, **Webcam overlay hỗ trợ bo tròn & chọn 4 vị trí góc**.
- **Thư viện & Hậu kỳ nhanh**: Lọc Ảnh/Video, tìm kiếm file, tải thumbnail bất đồng bộ, **Cắt video Lossless (`-c copy`)** và **Xuất GIF** trực tiếp từ video ngay trong Thư viện.

### CLI tự động hóa
```powershell
PhuDongCaptureStudio.exe --list-monitors
PhuDongCaptureStudio.exe --list-windows
PhuDongCaptureStudio.exe --capture full --output D:\anh.png
PhuDongCaptureStudio.exe --capture region 100 100 1280 720 --output D:\vung.png
PhuDongCaptureStudio.exe --record 30 --fps 30 --quality sharp --output D:\video.mp4
```

## Build trên Windows

### Cách 1: Rust MSVC (Visual Studio Build Tools + Windows SDK)
```powershell
cargo test
.\scripts\build-windows.ps1
```

### Cách 2: Rust GNU (WinLibs MinGW-w64)
```powershell
cargo +stable-x86_64-pc-windows-gnu test
cargo +stable-x86_64-pc-windows-gnu build --release
```

### Tạo icon & shortcut ra màn hình Desktop (kéo xuống Taskbar)
```powershell
.\scripts\generate-icon.ps1
.\scripts\create-desktop-shortcut.ps1 -ExePath "path\to\PhuDongCaptureStudio.exe"
```

## Kiến trúc mã nguồn
```text
src/
  app/mod.rs       Giao diện Ant Design Pro (egui), overlay bắt cửa sổ, editor 3 vùng, thư viện, cài đặt
  app/theme.rs     Hệ thống Design Tokens (Light/Dark) và các component Ant Design tái sử dụng
  capture.rs       Quản lý monitor/cửa sổ (capture theo ID), chụp vùng, chụp cuộn + ghép ảnh
  recorder.rs      Quay màn hình xcap -> FFmpeg, GPU encoder, webcam bo tròn, cắt video & xuất GIF
  annotation.rs    Chú thích (Spotlight, Callout, Eyedropper, hit-test, di chuyển) & raster hóa
  effects.rs       Khung màu/gradient/neon, chỉnh màu, watermark, chữ tiếng Việt
  platform.rs      Phím tắt toàn cục, khay hệ thống, autostart, Windows display affinity
  settings.rs      Cài đặt JSON, theme Sáng/Tối, vị trí webcam, mẫu tên file
  tools.rs         Lưu ảnh (PNG/WebP/JPEG/BMP), clipboard, OCR, QR, thư viện
  geometry.rs      Hình học vùng chọn
scripts/
  generate-icon.ps1            Tạo bộ icon.png (512px) và icon.ico đa kích thước
  create-desktop-shortcut.ps1  Tạo shortcut ngoài Desktop để kéo xuống Taskbar
  build-windows.ps1            Đóng gói portable ZIP và installer
```

## Bản quyền & Ủng hộ nhà phát triển

- **Bản quyền**: `PhuDong AI - 0766771509`
- **Ngân hàng**: `MBBank` — STK: `0766771509` — Chủ TK: `Dong Minh Phu`
- **PayPal**: `minhphu1509@gmail.com`
- **Ví MoMo**: `0766771509`

<p align="center">
  <img src="assets/donate-qr.png" alt="VietQR MBBank - Dong Minh Phu - 0766771509" width="240" />
</p>
