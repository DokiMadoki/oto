param(
  [string]$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$masterPath = Join-Path $RootDir 'assets\brand\oto-icon-master.png'
if (-not (Test-Path $masterPath)) {
  throw "Master icon not found at $masterPath"
}

$iconsDir = Join-Path $RootDir 'apps\desktop\src-tauri\icons'
$icoStageDir = Join-Path $iconsDir '_ico_stage'
New-Item -ItemType Directory -Force -Path $iconsDir | Out-Null
New-Item -ItemType Directory -Force -Path $icoStageDir | Out-Null

function New-RoundedRectPath {
  param([float]$X, [float]$Y, [float]$W, [float]$H, [float]$R)
  $path = New-Object System.Drawing.Drawing2D.GraphicsPath
  $d = $R * 2.0
  if ($d -le 0.5) {
    $path.AddRectangle([System.Drawing.RectangleF]::new($X, $Y, $W, $H))
    return $path
  }
  $path.AddArc($X, $Y, $d, $d, 180, 90)
  $path.AddArc($X + $W - $d, $Y, $d, $d, 270, 90)
  $path.AddArc($X + $W - $d, $Y + $H - $d, $d, $d, 0, 90)
  $path.AddArc($X, $Y + $H - $d, $d, $d, 90, 90)
  $path.CloseFigure()
  return $path
}

function Draw-SquircleMaster {
  param(
    [System.Drawing.Graphics]$Graphics,
    [System.Drawing.Image]$Master,
    [float]$X,
    [float]$Y,
    [float]$BoxSize,
    [float]$CornerRatio = 0.225,
    [switch]$WithShadow
  )

  $r = $BoxSize * $CornerRatio
  if ($WithShadow) {
    for ($i = 3; $i -ge 1; $i--) {
      $pad = $i * ($BoxSize * 0.018)
      $alpha = [int](26 - $i * 6)
      $sp = New-RoundedRectPath -X ($X - $pad * 0.35) -Y ($Y + $pad * 0.8) -W ($BoxSize + $pad * 0.7) -H ($BoxSize + $pad * 0.7) -R ($r + $pad * 0.25)
      $sb = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb($alpha, 0, 0, 0))
      $Graphics.FillPath($sb, $sp)
      $sb.Dispose()
      $sp.Dispose()
    }
  }

  $clipPath = New-RoundedRectPath -X $X -Y $Y -W $BoxSize -H $BoxSize -R $r
  $state = $Graphics.Save()
  $Graphics.SetClip($clipPath)
  $Graphics.DrawImage($Master, [System.Drawing.RectangleF]::new($X, $Y, $BoxSize, $BoxSize))
  $Graphics.Restore($state)

  # Crisp subtle glass rim highlight so squircle separates cleanly on dark or light surfaces
  $rimWidth = [Math]::Max(1.0, $BoxSize * 0.012)
  $rimPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(46, 255, 245, 224), $rimWidth)
  $inset = $rimWidth * 0.5
  $rimPath = New-RoundedRectPath -X ($X + $inset) -Y ($Y + $inset) -W ($BoxSize - $rimWidth) -H ($BoxSize - $rimWidth) -R ([Math]::Max(1.0, $r - $inset))
  $Graphics.DrawPath($rimPen, $rimPath)
  $rimPath.Dispose()
  $rimPen.Dispose()
  $clipPath.Dispose()
}

function Save-SquircleIconPng {
  param(
    [System.Drawing.Image]$Master,
    [int]$CanvasSize,
    [string]$OutPath
  )
  $bmp = New-Object System.Drawing.Bitmap($CanvasSize, $CanvasSize, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.Clear([System.Drawing.Color]::Transparent)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality

  $margin = if ($CanvasSize -le 16) { 0.5 } elseif ($CanvasSize -le 32) { $CanvasSize * 0.03 } else { $CanvasSize * 0.04 }
  $box = $CanvasSize - ($margin * 2.0)
  Draw-SquircleMaster -Graphics $g -Master $Master -X $margin -Y $margin -BoxSize $box -CornerRatio 0.225

  $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose()
  $bmp.Dispose()
}

function Save-TrayIconPng {
  param([string]$OutPath)
  # Render at 128x128 supersampled, then bicubic downsample to 32x32
  $hi = New-Object System.Drawing.Bitmap(128, 128, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($hi)
  $g.Clear([System.Drawing.Color]::Transparent)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.ScaleTransform(2.0, 2.0) # 64x64 coordinate space

  $outlinePen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(245, 13, 19, 36), 5.6)
  $outlinePen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round
  $outlinePen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
  $outlinePen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round

  $fillBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 246, 229, 188))
  $loopPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 246, 229, 188), 3.6)

  # Construct vector shapes matching oto-mark.svg
  $domePath = New-Object System.Drawing.Drawing2D.GraphicsPath
  $domePath.AddBezier(14.5, 31.0, 14.5, 17.5, 21.5, 11.5, 32.0, 11.5)
  $domePath.AddBezier(32.0, 11.5, 42.5, 11.5, 49.5, 17.5, 49.5, 31.0)
  $domePath.CloseFigure()

  $ribbonPath = New-Object System.Drawing.Drawing2D.GraphicsPath
  $ribbonPath.AddBezier(29.8, 41.8, 28.8, 47.6, 25.0, 51.6, 22.0, 57.2)
  $ribbonPath.AddLine(22.0, 57.2, 31.2, 58.2)
  $ribbonPath.AddBezier(31.2, 58.2, 34.4, 52.4, 37.2, 47.6, 36.2, 41.8)
  $ribbonPath.CloseFigure()

  $pearlRect = [System.Drawing.RectangleF]::new(27.5, 31.8, 9.0, 9.0)
  $loopRect = [System.Drawing.RectangleF]::new(28.8, 5.2, 6.4, 6.4)

  # Pass 1: crisp dark outline so tray icon reads cleanly on both Light and Dark Windows taskbars
  $loopOutlinePen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(245, 13, 19, 36), 8.2)
  $g.DrawEllipse($loopOutlinePen, $loopRect)
  $g.DrawPath($outlinePen, $domePath)
  $g.DrawEllipse($outlinePen, $pearlRect)
  $g.DrawPath($outlinePen, $ribbonPath)

  # Pass 2: luminous cream-gold fill
  $g.DrawEllipse($loopPen, $loopRect)
  $g.FillPath($fillBrush, $domePath)
  $g.FillEllipse($fillBrush, $pearlRect)
  $g.FillPath($fillBrush, $ribbonPath)

  $lo = New-Object System.Drawing.Bitmap(32, 32, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $gl = [System.Drawing.Graphics]::FromImage($lo)
  $gl.Clear([System.Drawing.Color]::Transparent)
  $gl.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $gl.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $gl.DrawImage($hi, 0, 0, 32, 32)
  $lo.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)

  $gl.Dispose(); $lo.Dispose()
  $loopOutlinePen.Dispose(); $loopPen.Dispose(); $fillBrush.Dispose(); $outlinePen.Dispose()
  $domePath.Dispose(); $ribbonPath.Dispose()
  $g.Dispose(); $hi.Dispose()
}

function Save-24BitBmp {
  param([System.Drawing.Bitmap]$SrcBmp, [string]$OutPath)
  $bmp24 = New-Object System.Drawing.Bitmap($SrcBmp.Width, $SrcBmp.Height, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $g24 = [System.Drawing.Graphics]::FromImage($bmp24)
  $g24.DrawImageUnscaled($SrcBmp, 0, 0)
  $g24.Dispose()
  $bmp24.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Bmp)
  $bmp24.Dispose()
}

function Save-NsisSidebarBmp {
  param([System.Drawing.Image]$Master, [string]$OutPath)
  $w = 164; $h = 314
  $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit

  $bgRect = [System.Drawing.Rectangle]::new(0, 0, $w, $h)
  $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
    $bgRect,
    [System.Drawing.Color]::FromArgb(255, 13, 19, 36),
    [System.Drawing.Color]::FromArgb(255, 43, 35, 48),
    90.0
  )
  $g.FillRectangle($grad, $bgRect)
  $grad.Dispose()

  # Subtle ambient glow behind icon
  $glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
  $glowPath.AddEllipse(12, 22, 140, 140)
  $pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
  $pgb.CenterColor = [System.Drawing.Color]::FromArgb(62, 229, 181, 103)
  $pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 13, 19, 36))
  $g.FillPath($pgb, $glowPath)
  $pgb.Dispose(); $glowPath.Dispose()

  # Delicate lower acoustic sine waves
  $pts1 = New-Object 'System.Collections.Generic.List[System.Drawing.PointF]'
  $pts2 = New-Object 'System.Collections.Generic.List[System.Drawing.PointF]'
  for ($x = 0; $x -le $w; $x += 4) {
    $u = $x / [float]$w
    $y1 = 264.0 + [Math]::Sin($u * [Math]::PI * 2.2) * 14.0
    $y2 = 276.0 + [Math]::Sin($u * [Math]::PI * 2.2 + 1.1) * 10.0
    $pts1.Add([System.Drawing.PointF]::new($x, $y1))
    $pts2.Add([System.Drawing.PointF]::new($x, $y2))
  }
  $pGold = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(110, 229, 181, 103), 1.6)
  $pBlue = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(85, 158, 197, 214), 1.3)
  $g.DrawCurve($pGold, $pts1.ToArray())
  $g.DrawCurve($pBlue, $pts2.ToArray())
  $pGold.Dispose(); $pBlue.Dispose()

  # 96x96 centered rounded-squircle icon
  Draw-SquircleMaster -Graphics $g -Master $Master -X 34 -Y 40 -BoxSize 96 -CornerRatio 0.225 -WithShadow

  # Typography
  $sf = New-Object System.Drawing.StringFormat
  $sf.Alignment = [System.Drawing.StringAlignment]::Center
  $titleFont = New-Object System.Drawing.Font('Georgia', 19, [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Point)
  $subFont = New-Object System.Drawing.Font('Segoe UI', 8.8, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Point)
  $inkBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 244, 237, 225))
  $mutedBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 184, 177, 163))

  $g.DrawString('Oto', $titleFont, $inkBrush, [System.Drawing.RectangleF]::new(0, 152, $w, 34), $sf)
  $g.DrawString('Voice Dictation', $subFont, $mutedBrush, [System.Drawing.RectangleF]::new(0, 188, $w, 22), $sf)

  $sf.Dispose(); $titleFont.Dispose(); $subFont.Dispose(); $inkBrush.Dispose(); $mutedBrush.Dispose()
  Save-24BitBmp -SrcBmp $bmp -OutPath $OutPath
  $g.Dispose(); $bmp.Dispose()
}

function Save-NsisHeaderBmp {
  param([System.Drawing.Image]$Master, [string]$OutPath)
  $w = 150; $h = 57
  $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.Clear([System.Drawing.Color]::White)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality

  Draw-SquircleMaster -Graphics $g -Master $Master -X 96 -Y 7 -BoxSize 43 -CornerRatio 0.225 -WithShadow
  Save-24BitBmp -SrcBmp $bmp -OutPath $OutPath
  $g.Dispose(); $bmp.Dispose()
}

function Save-ReadmeBannerPng {
  param([System.Drawing.Image]$Master, [string]$OutPath)
  $w = 1280; $h = 360
  $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.Clear([System.Drawing.Color]::Transparent)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit

  $outerPath = New-RoundedRectPath -X 0 -Y 0 -W $w -H $h -R 24
  $state = $g.Save()
  $g.SetClip($outerPath)

  $bgRect = [System.Drawing.Rectangle]::new(0, 0, $w, $h)
  $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
    $bgRect,
    [System.Drawing.Color]::FromArgb(255, 13, 19, 36),
    [System.Drawing.Color]::FromArgb(255, 44, 34, 49),
    18.0
  )
  $g.FillRectangle($grad, $bgRect)
  $grad.Dispose()

  # Warm radial back-glow behind the hero icon
  $glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
  $glowPath.AddEllipse(24, 14, 320, 320)
  $pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
  $pgb.CenterColor = [System.Drawing.Color]::FromArgb(72, 229, 181, 103)
  $pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 13, 19, 36))
  $g.FillPath($pgb, $glowPath)
  $pgb.Dispose(); $glowPath.Dispose()

  # Subtle acoustic waves across lower background (stays cleanly below tagline text)
  $pts1 = New-Object 'System.Collections.Generic.List[System.Drawing.PointF]'
  $pts2 = New-Object 'System.Collections.Generic.List[System.Drawing.PointF]'
  for ($x = 0; $x -le $w; $x += 16) {
    $u = $x / [float]$w
    $env = [Math]::Sin($u * [Math]::PI)
    $y1 = 296.0 + [Math]::Sin($u * [Math]::PI * 3.0) * 28.0 * $env
    $y2 = 308.0 + [Math]::Sin($u * [Math]::PI * 3.0 + 1.1) * 22.0 * $env
    $pts1.Add([System.Drawing.PointF]::new($x, $y1))
    $pts2.Add([System.Drawing.PointF]::new($x, $y2))
  }
  $pGold = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(70, 229, 181, 103), 2.2)
  $pBlue = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(52, 158, 197, 214), 1.6)
  $g.DrawCurve($pGold, $pts1.ToArray())
  $g.DrawCurve($pBlue, $pts2.ToArray())
  $pGold.Dispose(); $pBlue.Dispose()

  # Hero 192x192 rounded-squircle icon
  Draw-SquircleMaster -Graphics $g -Master $Master -X 88 -Y 84 -BoxSize 192 -CornerRatio 0.225 -WithShadow

  # Typography + Badge
  $titleFont = New-Object System.Drawing.Font('Georgia', 54, [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Point)
  $badgeFont = New-Object System.Drawing.Font('Segoe UI', 10.5, [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Point)
  $tagFont = New-Object System.Drawing.Font('Segoe UI', 15.5, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Point)

  $inkBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 244, 237, 225))
  $goldBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 229, 181, 103))
  $mutedBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 196, 189, 176))
  $badgeFill = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(30, 229, 181, 103))
  $badgePen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(115, 229, 181, 103), 1.4)

  $g.DrawString('Oto', $titleFont, $inkBrush, [System.Drawing.PointF]::new(324, 98))

  $badgePath = New-RoundedRectPath -X 492 -Y 127 -W 168 -H 32 -R 16
  $g.FillPath($badgeFill, $badgePath)
  $g.DrawPath($badgePen, $badgePath)
  $badgeSf = New-Object System.Drawing.StringFormat
  $badgeSf.Alignment = [System.Drawing.StringAlignment]::Center
  $badgeSf.LineAlignment = [System.Drawing.StringAlignment]::Center
  $g.DrawString('VOICE DICTATION', $badgeFont, $goldBrush, [System.Drawing.RectangleF]::new(492, 127, 168, 32), $badgeSf)
  $badgeSf.Dispose(); $badgePath.Dispose()

  $g.DrawString('Hold a key. Speak. Clean text lands wherever your cursor is.', $tagFont, $mutedBrush, [System.Drawing.PointF]::new(328, 206))

  $titleFont.Dispose(); $badgeFont.Dispose(); $tagFont.Dispose()
  $inkBrush.Dispose(); $goldBrush.Dispose(); $mutedBrush.Dispose(); $badgeFill.Dispose(); $badgePen.Dispose()
  $g.Restore($state)

  # Subtle outer border
  $borderPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(52, 229, 181, 103), 1.5)
  $borderPath = New-RoundedRectPath -X 0.75 -Y 0.75 -W ($w - 1.5) -H ($h - 1.5) -R 23.25
  $g.DrawPath($borderPen, $borderPath)
  $borderPath.Dispose(); $borderPen.Dispose()
  $outerPath.Dispose()

  $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

$masterImg = [System.Drawing.Image]::FromFile($masterPath)
try {
  Save-SquircleIconPng -Master $masterImg -CanvasSize 512 -OutPath (Join-Path $iconsDir 'icon.png')
  Save-SquircleIconPng -Master $masterImg -CanvasSize 256 -OutPath (Join-Path $iconsDir '128x128@2x.png')
  Save-SquircleIconPng -Master $masterImg -CanvasSize 128 -OutPath (Join-Path $iconsDir '128x128.png')
  Save-SquircleIconPng -Master $masterImg -CanvasSize 32  -OutPath (Join-Path $iconsDir '32x32.png')

  foreach ($s in @(16, 24, 32, 48, 64, 128, 256)) {
    Save-SquircleIconPng -Master $masterImg -CanvasSize $s -OutPath (Join-Path $icoStageDir "ico-$s.png")
  }

  Save-TrayIconPng -OutPath (Join-Path $iconsDir 'tray.png')
  Save-NsisSidebarBmp -Master $masterImg -OutPath (Join-Path $iconsDir 'nsis-sidebar.bmp')
  Save-NsisHeaderBmp -Master $masterImg -OutPath (Join-Path $iconsDir 'nsis-header.bmp')
  Save-ReadmeBannerPng -Master $masterImg -OutPath (Join-Path $RootDir 'assets\brand\readme-banner.png')
} finally {
  $masterImg.Dispose()
}

Write-Host 'Generated Oto brand PNGs and NSIS BMPs successfully.'
