param(
    [string]$ExePath = "D:\phudong-target\release\PhuDongCaptureStudio.exe",
    [string]$IconPath = "$PSScriptRoot\..\assets\icon.ico"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$resolvedExe = (Resolve-Path $ExePath).Path
$resolvedIcon = (Resolve-Path $IconPath).Path
$desktopDir = [Environment]::GetFolderPath("Desktop")
$shortcutPath = Join-Path $desktopDir "PhuDong Capture Studio.lnk"

$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $resolvedExe
$shortcut.WorkingDirectory = Split-Path $resolvedExe -Parent
$shortcut.IconLocation = "$resolvedIcon,0"
$shortcut.Description = "PhuDong Capture Studio - Chup man hinh & Quay video"
$shortcut.Save()

Write-Host "Created Desktop shortcut: $shortcutPath"
Write-Host "Tip: Drag this icon onto the Windows Taskbar (or right-click -> Pin to taskbar) for quick access."
