$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "== Test ==" -ForegroundColor Cyan
cargo test --release

Write-Host "== Build release (MSVC) ==" -ForegroundColor Cyan
cargo build --release

New-Item -ItemType Directory -Force dist\portable | Out-Null
Copy-Item target\release\PhuDongCaptureStudio.exe dist\portable\
Copy-Item README.md dist\portable\
if (Test-Path dist\sidecars\ffmpeg.exe) { Copy-Item dist\sidecars\ffmpeg.exe dist\portable\ }
if (Test-Path dist\sidecars\tesseract.exe) { Copy-Item dist\sidecars\tesseract.exe dist\portable\ }
Compress-Archive -Path dist\portable\* -DestinationPath dist\PhuDongCaptureStudio-Portable-1.1.0.zip -Force

$iscc = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if ($iscc) {
    Write-Host "== Inno Setup installer ==" -ForegroundColor Cyan
    & $iscc.Source installer\PhuDongCaptureStudio.iss
} else {
    Write-Warning "Chua co Inno Setup 6 (ISCC.exe), da tao ban portable ZIP."
}
Write-Host "Xong. Ket qua trong thu muc dist\" -ForegroundColor Green
