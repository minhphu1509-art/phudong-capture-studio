param(
    [string]$OutDir = "$PSScriptRoot\..\assets"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing

function New-RoundedRectPath([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $path.AddArc($x, $y, $d, $d, 180, 90)
    $path.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $path.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function Render-IconBitmap([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    $s = [float]$size
    $pad = $s * 0.045
    $box = $s - $pad * 2.0
    $radius = $box * 0.235

    # 1. Main Ant Design Blue-to-Indigo modern gradient squircle
    $bgPath = New-RoundedRectPath $pad $pad $box $box $radius
    $gradRect = New-Object System.Drawing.RectangleF($pad, $pad, $box, $box)
    $bgBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $gradRect,
        [System.Drawing.Color]::FromArgb(255, 22, 119, 255),
        [System.Drawing.Color]::FromArgb(255, 29, 57, 196),
        45.0
    )
    $g.FillPath($bgBrush, $bgPath)

    # Subtle top-left gloss highlight
    $hlBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $gradRect,
        [System.Drawing.Color]::FromArgb(46, 255, 255, 255),
        [System.Drawing.Color]::FromArgb(0, 255, 255, 255),
        90.0
    )
    $g.FillPath($hlBrush, $bgPath)

    # Crisp subtle inner glass rim
    $rimPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(65, 255, 255, 255), [Math]::Max(1.0, $s * 0.008))
    $g.DrawPath($rimPen, $bgPath)

    # 2. Four minimalist rounded-cap viewfinder brackets
    $strokeW = [Math]::Max(2.0, $s * 0.068)
    $bracketPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(245, 255, 255, 255), $strokeW)
    $bracketPen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $bracketPen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $bracketPen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round

    $m = $s * 0.225
    $arm = $s * 0.145
    $r2 = $s - $m

    # Top-Left
    $g.DrawLines($bracketPen, @(
        (New-Object System.Drawing.PointF($m, ($m + $arm))),
        (New-Object System.Drawing.PointF($m, $m)),
        (New-Object System.Drawing.PointF(($m + $arm), $m))
    ))
    # Top-Right
    $g.DrawLines($bracketPen, @(
        (New-Object System.Drawing.PointF(($r2 - $arm), $m)),
        (New-Object System.Drawing.PointF($r2, $m)),
        (New-Object System.Drawing.PointF($r2, ($m + $arm)))
    ))
    # Bottom-Right
    $g.DrawLines($bracketPen, @(
        (New-Object System.Drawing.PointF($r2, ($r2 - $arm))),
        (New-Object System.Drawing.PointF($r2, $r2)),
        (New-Object System.Drawing.PointF(($r2 - $arm), $r2))
    ))
    # Bottom-Left
    $g.DrawLines($bracketPen, @(
        (New-Object System.Drawing.PointF(($m + $arm), $r2)),
        (New-Object System.Drawing.PointF($m, $r2)),
        (New-Object System.Drawing.PointF($m, ($r2 - $arm)))
    ))

    # 3. Center minimalist lens ring + translucent glass fill
    $cx = $s * 0.5
    $cy = $s * 0.5
    $lensR = $s * 0.195
    $glassBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(38, 255, 255, 255))
    $g.FillEllipse($glassBrush, $cx - $lensR, $cy - $lensR, $lensR * 2, $lensR * 2)

    $lensPen = New-Object System.Drawing.Pen([System.Drawing.Color]::White, [Math]::Max(1.8, $s * 0.052))
    $g.DrawEllipse($lensPen, $cx - $lensR, $cy - $lensR, $lensR * 2, $lensR * 2)

    # 4. Crisp Coral-Red REC / Capture core dot
    $dotR = $s * 0.088
    $dotBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 255, 77, 79))
    $g.FillEllipse($dotBrush, $cx - $dotR, $cy - $dotR, $dotR * 2, $dotR * 2)

    # Subtle specular glint on core dot
    $glintR = $dotR * 0.28
    $glintBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(140, 255, 255, 255))
    $g.FillEllipse($glintBrush, $cx - $dotR * 0.48, $cy - $dotR * 0.48, $glintR * 2, $glintR * 2)

    $glintBrush.Dispose()
    $dotBrush.Dispose()
    $lensPen.Dispose()
    $glassBrush.Dispose()
    $bracketPen.Dispose()
    $rimPen.Dispose()
    $hlBrush.Dispose()
    $bgBrush.Dispose()
    $bgPath.Dispose()
    $g.Dispose()
    return $bmp
}

if (!(Test-Path $OutDir)) { New-Item -ItemType Directory -Path $OutDir | Out-Null }

# Save 512x512 icon.png
$pngPath = Join-Path $OutDir "icon.png"
$bmp512 = Render-IconBitmap 512
$bmp512.Save($pngPath, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp512.Dispose()

# Build multi-resolution Windows .ico (PNG-encoded entries for 16, 24, 32, 48, 64, 128, 256)
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$pngBlobs = @()
foreach ($sz in $sizes) {
    $b = Render-IconBitmap $sz
    $ms = New-Object System.IO.MemoryStream
    $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngBlobs += ,($ms.ToArray())
    $ms.Dispose()
    $b.Dispose()
}

$icoPath = Join-Path $OutDir "icon.ico"
$fs = [System.IO.File]::Open($icoPath, [System.IO.FileMode]::Create)
$bw = New-Object System.IO.BinaryWriter($fs)

# ICONDIR header (6 bytes)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]$sizes.Count)

$offset = 6 + (16 * $sizes.Count)
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $sz = $sizes[$i]
    $blob = $pngBlobs[$i]
    $dimByte = if ($sz -ge 256) { [byte]0 } else { [byte]$sz }
    $bw.Write($dimByte)            # Width
    $bw.Write($dimByte)            # Height
    $bw.Write([byte]0)             # ColorCount
    $bw.Write([byte]0)             # Reserved
    $bw.Write([uint16]1)           # Planes
    $bw.Write([uint16]32)          # BitCount
    $bw.Write([uint32]$blob.Length)# BytesInRes
    $bw.Write([uint32]$offset)     # ImageOffset
    $offset += $blob.Length
}
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $bw.Write($pngBlobs[$i])
}
$bw.Close()
$fs.Close()

Write-Host "Generated $pngPath and $icoPath successfully."
