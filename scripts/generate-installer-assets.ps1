# Generates the two pictures of the Upscayl-Next Setup (build/anim/*.bmp).
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2024-2026 Upscayl-Next contributors.
#
# Every pixel here is derived from build/icon.png and generated gradients.
# No third-party icons, photos, music or video clips are embedded.
#
# Usage (from the upscayl folder):
#   pwsh -NoProfile -File scripts/generate-installer-assets.ps1
#
# Requires Windows PowerShell or PowerShell 7 with System.Drawing.

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$iconPath = Join-Path $root "build\icon.png"
$outDir = Join-Path $root "build\anim"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$icon = [System.Drawing.Image]::FromFile($iconPath)

function New-Canvas {
    param(
        [int]$Width,
        [int]$Height,
        [double]$Phase,
        [double]$HueShift = 0
    )
    $bmp = New-Object System.Drawing.Bitmap($Width, $Height, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit

    $r1 = 16 + [int](12 * [Math]::Sin($Phase))
    $g1 = 12 + [int](8 * [Math]::Cos($Phase * 0.7))
    $b1 = 42 + [int](18 * [Math]::Sin($Phase + 1.2))
    $r2 = 54 + [int](22 * [Math]::Cos($Phase + 0.4 + $HueShift))
    $g2 = 22 + [int](10 * [Math]::Sin($Phase * 1.3))
    $b2 = 128 + [int](34 * [Math]::Sin($Phase + 2.1 + $HueShift))

    $c1 = [System.Drawing.Color]::FromArgb(255, $r1, $g1, $b1)
    $c2 = [System.Drawing.Color]::FromArgb(255, $r2, $g2, $b2)
    $rect = New-Object System.Drawing.Rectangle(0, 0, $Width, $Height)
    $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, $c1, $c2, 35)
    $g.FillRectangle($brush, $rect)
    $brush.Dispose()

    # Subtle diagonal glass lines keep the dark background from looking flat.
    $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(18, 255, 255, 255), 1)
    for ($x = -$Height; $x -lt $Width; $x += 18) {
        $g.DrawLine($pen, $x, 0, $x + $Height, $Height)
    }
    $pen.Dispose()

    return @{ Bitmap = $bmp; Graphics = $g }
}

# ---------------------------------------------------------------------------
# Static sidebar 164x314 and header 150x57.
# ---------------------------------------------------------------------------
function New-StaticBranding {
    param([int]$Width, [int]$Height, [double]$Phase)
    $c = New-Canvas -Width $Width -Height $Height -Phase $Phase -HueShift 1.1
    return $c
}

$sc = New-StaticBranding -Width 164 -Height 314 -Phase 1.4
$sg = $sc.Graphics
$sg.DrawImage($icon, 36, 78, 92, 92)
$tFont = New-Object System.Drawing.Font("Segoe UI", 13, [System.Drawing.FontStyle]::Bold)
$sFont = New-Object System.Drawing.Font("Segoe UI", 7.5)
$white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
$soft = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(220, 215, 220, 255))
$sf = New-Object System.Drawing.StringFormat
$sf.Alignment = [System.Drawing.StringAlignment]::Center
$sg.DrawString("UPSCAYL", $tFont, $white, (New-Object System.Drawing.RectangleF(0, 196, 164, 28)), $sf)
$sg.DrawString("NEXT", $tFont, $white, (New-Object System.Drawing.RectangleF(0, 220, 164, 28)), $sf)
$sg.DrawString("AI IMAGE UPSCALER", $sFont, $soft, (New-Object System.Drawing.RectangleF(0, 258, 164, 20)), $sf)
$sg.DrawString("AGPL-3.0", $sFont, $soft, (New-Object System.Drawing.RectangleF(0, 278, 164, 20)), $sf)
$sc.Bitmap.Save((Join-Path $outDir "installerSidebar.bmp"), [System.Drawing.Imaging.ImageFormat]::Bmp)

$hc = New-StaticBranding -Width 150 -Height 57 -Phase 0.7
$hg = $hc.Graphics
$hg.DrawImage($icon, 8, 11, 34, 34)
$hFont = New-Object System.Drawing.Font("Segoe UI", 12, [System.Drawing.FontStyle]::Bold)
$hg.DrawString("UPSCAYL-NEXT", $hFont, $white, 48, 18)
$hc.Bitmap.Save((Join-Path $outDir "installerHeader.bmp"), [System.Drawing.Imaging.ImageFormat]::Bmp)


# Dispose static drawing objects.
$sf.Dispose(); $white.Dispose(); $soft.Dispose(); $tFont.Dispose(); $sFont.Dispose()
$sg.Dispose(); $sc.Bitmap.Dispose(); $hFont.Dispose(); $hg.Dispose(); $hc.Bitmap.Dispose()
$icon.Dispose()

Write-Host "Generated installer artwork in $outDir"

