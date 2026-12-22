/*
 * Which files the installer owns, and how they are removed again.
 * SPDX-License-Identifier: AGPL-3.0-or-later
 *
 * The uninstaller deletes exactly the files recorded during installation. It
 * must never delete the installation folder recursively: the user may have
 * chosen a folder that already contained their own files.
 */

const nodePath = require("path");

const APP_FOLDER_NAME = "Upscayl-Next";
const APP_EXE_NAME = "Upscayl-Next.exe";
const UNINSTALL_KEY = "Upscayl-Next";
const FILE_LIST_NAME = "uninstall-files.txt";
const UNINSTALLER_NAME = "uninstall.ps1";
// Same name as in common/explorer-menu.ts.
const EXPLORER_MENU_KEY = "UpscaylNext";
const INSTALL_INFO_NAME = "install.json";
const BACKEND_SHORTCUT_NAME = "Upscayl-Next - Set up AI backend.lnk";

/**
 * Install into a dedicated subfolder unless the chosen folder is already meant
 * for the app or holds an earlier installation.
 */
function resolveInstallTarget(directory, { fs, path = nodePath }) {
  const resolved = path.resolve(directory);
  if (path.basename(resolved).toLowerCase() === APP_FOLDER_NAME.toLowerCase()) {
    return resolved;
  }
  const isExistingInstall =
    fs.existsSync(path.join(resolved, APP_EXE_NAME)) &&
    fs.existsSync(path.join(resolved, "resources", "app.asar"));
  return isExistingInstall ? resolved : path.join(resolved, APP_FOLDER_NAME);
}

/** Windows refuses to open the executable of a running program for writing. */
function isAppRunning(installDir, { fs, path = nodePath }) {
  try {
    fs.closeSync(fs.openSync(path.join(installDir, APP_EXE_NAME), "r+"));
    return false;
  } catch (error) {
    return error.code === "EBUSY";
  }
}

/** Relative paths ("\\" separated) of all files below `root`. */
function listRelativeFiles(root, { fs, path = nodePath }) {
  const files = [];
  const walk = (relativeDir) => {
    const entries = fs.readdirSync(path.join(root, relativeDir), {
      withFileTypes: true,
    });
    for (const entry of entries) {
      const relative = path.join(relativeDir, entry.name);
      if (entry.isDirectory()) walk(relative);
      else files.push(relative.split(path.sep).join("\\"));
    }
  };
  walk("");
  return files;
}

/** Keep files of earlier versions listed, so an upgrade leaves nothing behind. */
function mergeFileLists(previousText, files) {
  const previous = String(previousText || "")
    .replace(/^\uFEFF/, "")
    .split(/\r?\n/)
    .filter(Boolean);
  return Array.from(new Set([...previous, ...files])).sort();
}

const quote = (value) => `'${String(value).replace(/'/g, "''")}'`;

/** PowerShell that removes the recorded files, then folders that are empty. */
function buildRemovalScript(installDir) {
  return [
    "$ErrorActionPreference = 'SilentlyContinue'",
    `$installDir = ${quote(installDir)}`,
    `$listPath = Join-Path $installDir ${quote(FILE_LIST_NAME)}`,
    "if (-not (Test-Path -LiteralPath $listPath)) { exit 1 }",
    "$files = @(Get-Content -LiteralPath $listPath -Encoding UTF8 | Where-Object {",
    "  $_ -and -not [IO.Path]::IsPathRooted($_) -and (($_ -split '[\\\\/]') -notcontains '..')",
    "})",
    "$folders = @{}",
    "foreach ($file in $files) {",
    "  Remove-Item -LiteralPath (Join-Path $installDir $file) -Force",
    "  $parent = ($file -replace '/', '\\') -replace '\\\\?[^\\\\]+$', ''",
    "  while ($parent) {",
    "    $folders[$parent] = $true",
    "    $parent = $parent -replace '\\\\?[^\\\\]+$', ''",
    "  }",
    "}",
    "# Created by the optional AI backend, never by the user.",
    "$native = Join-Path (Join-Path $installDir 'resources') 'native'",
    "Remove-Item -LiteralPath (Join-Path $native '.venv') -Recurse -Force",
    "Remove-Item -LiteralPath (Join-Path (Join-Path $native 'upscayl_native') '__pycache__') -Recurse -Force",
    `foreach ($name in @(${[INSTALL_INFO_NAME, UNINSTALLER_NAME, FILE_LIST_NAME].map(quote).join(", ")})) {`,
    "  Remove-Item -LiteralPath (Join-Path $installDir $name) -Force",
    "}",
    "function Remove-IfEmpty($path) {",
    "  if ((Test-Path -LiteralPath $path) -and -not (Get-ChildItem -LiteralPath $path -Force | Select-Object -First 1)) {",
    "    Remove-Item -LiteralPath $path -Force",
    "  }",
    "}",
    "foreach ($folder in ($folders.Keys | Sort-Object -Property Length -Descending)) {",
    "  Remove-IfEmpty (Join-Path $installDir $folder)",
    "}",
    "Remove-IfEmpty $installDir",
  ].join("\r\n");
}

/** uninstall.ps1: removes shortcuts, then runs the removal from %TEMP%. */
function buildUninstallerScript(installDir) {
  return [
    "$ErrorActionPreference = 'SilentlyContinue'",
    `$exe = Join-Path ${quote(installDir)} ${quote(APP_EXE_NAME)}`,
    "if (Test-Path -LiteralPath $exe) {",
    "  try { [IO.File]::Open($exe, 'Open', 'ReadWrite', 'None').Close() } catch [IO.IOException] {",
    "    [void](New-Object -ComObject WScript.Shell).Popup(\"Close Upscayl-Next first, then uninstall it again.`r`nUpscayl-Next を終了してから、もう一度アンインストールしてください。\", 0, 'Upscayl-Next', 48)",
    "    exit 1",
    "  }",
    "}",
    "$desktop = [Environment]::GetFolderPath('Desktop')",
    "$startMenu = [Environment]::GetFolderPath('StartMenu')",
    "Remove-Item -LiteralPath (Join-Path $desktop 'Upscayl-Next.lnk') -Force",
    "Remove-Item -LiteralPath (Join-Path (Join-Path $startMenu 'Programs') 'Upscayl-Next.lnk') -Force",
    `Remove-Item -LiteralPath (Join-Path (Join-Path $startMenu 'Programs') '${BACKEND_SHORTCUT_NAME}') -Force`,
    `Remove-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${UNINSTALL_KEY}' -Recurse -Force`,
    "# Entries in the Explorer menu.",
    "$classes = 'HKCU:\\Software\\Classes'",
    "Get-ChildItem -LiteralPath \"$classes\\SystemFileAssociations\" | ForEach-Object {",
    `  Remove-Item -LiteralPath (Join-Path $_.PSPath 'shell\\${EXPLORER_MENU_KEY}') -Recurse -Force`,
    "}",
    `Remove-Item -LiteralPath "$classes\\Directory\\shell\\${EXPLORER_MENU_KEY}" -Recurse -Force`,
    "# FFmpeg that was downloaded by the app.",
    "Remove-Item -LiteralPath (Join-Path $env:APPDATA 'Upscayl-Next\\ffmpeg') -Recurse -Force",
    "# This script lies inside the folder, so the removal runs from a copy.",
    "$removal = @'",
    "Start-Sleep -Seconds 2",
    buildRemovalScript(installDir),
    "Remove-Item -LiteralPath $PSCommandPath -Force",
    "'@",
    "$tempScript = Join-Path $env:TEMP 'upscayl-next-remove.ps1'",
    "Set-Content -LiteralPath $tempScript -Value $removal -Encoding UTF8",
    "Set-Location -LiteralPath $env:TEMP",
    "Start-Process -FilePath 'powershell.exe' -WorkingDirectory $env:TEMP -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File \"{0}\"' -f $tempScript) -WindowStyle Hidden",
  ].join("\r\n");
}

module.exports = {
  APP_EXE_NAME,
  BACKEND_SHORTCUT_NAME,
  FILE_LIST_NAME,
  INSTALL_INFO_NAME,
  UNINSTALL_KEY,
  UNINSTALLER_NAME,
  buildRemovalScript,
  buildUninstallerScript,
  isAppRunning,
  listRelativeFiles,
  mergeFileLists,
  resolveInstallTarget,
};
