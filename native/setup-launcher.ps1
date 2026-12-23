# Launcher for the optional HAT/DAT/SUPIR backend.
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2024-2026 Upscayl-Next contributors.
#
# This script is installed with the application and is used by the
# "Set up AI backend" Start Menu shortcut and by Setup.exe. It runs
# native/setup.ps1 as the current user and keeps the window open. Keeping the
# launcher next to setup.ps1 means the shortcut keeps working after updates.

$ErrorActionPreference = "Stop"

$scriptPath = Join-Path $PSScriptRoot "setup.ps1"
if (-not (Test-Path -LiteralPath $scriptPath)) {
    Write-Host "Could not find setup.ps1 next to this launcher." -ForegroundColor Red
    Read-Host "Press Enter to close"
    exit 1
}

Write-Host "Upscayl-Next optional AI backend setup" -ForegroundColor Cyan

Write-Host ""

try {
    $powershell = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    & $powershell -NoProfile -ExecutionPolicy Bypass -File $scriptPath
    if ($LASTEXITCODE -ne 0) {
        Write-Host "The AI backend setup exited with code $LASTEXITCODE." -ForegroundColor Yellow
        Write-Host "Check that Python 3.10 or 3.11 is installed and try again."
    } else {
        Write-Host "The AI backend setup finished successfully." -ForegroundColor Green
    }
} catch {
    Write-Host "The AI backend setup could not be started: $($_.Exception.Message)" -ForegroundColor Yellow
}

Read-Host "Press Enter to close"
