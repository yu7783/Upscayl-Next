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
/** Holds the replaced files while an installation is being overwritten. */
const BACKUP_DIR_NAME = ".upscayl-install-backup";

/** A tool that ships with Windows: a bare name could run a planted file. */
function systemTool(name) {
  return nodePath.win32.join(
    process.env.SystemRoot || "C:\\Windows",
    "System32",
    name,
  );
}
const powershellPath = () =>
  systemTool("WindowsPowerShell\\v1.0\\powershell.exe");

/** PowerShell also ends a single-quoted string at the typographic quotes. */
const escapePowerShell = (value) =>
  String(value).replace(/['\u2018\u2019\u201A\u201B]/g, "$&$&");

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

/**
 * Windows refuses to open the executable of a running program for writing.
 * Besides the app this covers its tools (upscayl-bin, ffmpeg, rife, the Python
 * of the AI backend), which may outlive it.
 */
function isAppRunning(installDir, { fs, path = nodePath }) {
  const programs = [path.join(installDir, APP_EXE_NAME)];
  const walk = (dir) => {
    let entries = [];
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const full = path.join(dir, entry.name);
      // Of a Python environment only the programs matter, not the packages.
      if (entry.name === ".venv") walk(path.join(full, "Scripts"));
      else if (entry.isDirectory()) walk(full);
      else if (/\.exe$/i.test(entry.name)) programs.push(full);
    }
  };
  walk(path.join(installDir, "resources"));
  return programs.some((program) => {
    try {
      fs.closeSync(fs.openSync(program, "r+"));
      return false;
    } catch (error) {
      return error.code === "EBUSY";
    }
  });
}

const lstatOrNull = (fs, target) => {
  try {
    return fs.lstatSync(target);
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "ENOTDIR") return null;
    throw error;
  }
};

/** What a link points to, or null when it dangles. */
const statOrNull = (fs, target) => {
  try {
    return fs.statSync(target);
  } catch {
    return null;
  }
};

/**
 * Create a directory, following junctions and links to directories. A stale
 * file at the final path (left by an interrupted install) is replaced; a file
 * or dangling link on the way stops with a clear message. Returns the folders
 * that did not exist before, outermost first.
 */
function ensureDirectory(directory, { fs, path = nodePath }) {
  const resolved = path.resolve(directory);
  const root = path.parse(resolved).root;
  const parts = resolved.slice(root.length).split(path.sep).filter(Boolean);

  const created = [];
  let current = root;
  for (let index = 0; index < parts.length; index += 1) {
    current = path.join(current, parts[index]);
    const stat = lstatOrNull(fs, current);
    if (stat) {
      if (stat.isDirectory()) continue;
      const target = stat.isSymbolicLink() ? statOrNull(fs, current) : stat;
      if (target && target.isDirectory()) continue;
      // A dangling link may point to a drive that is not connected.
      if (!target || index < parts.length - 1) {
        throw new Error(
          `The installation path contains a file or broken link where a folder is required: ${current}. Choose another folder.`,
        );
      }
      fs.rmSync(current, { force: true, maxRetries: 12, retryDelay: 250 });
    }
    fs.mkdirSync(current);
    created.push(current);
  }
  return created;
}

/** Undo ensureDirectory. A folder that holds something by now stays. */
function removeCreatedFolders(created, { fs }) {
  for (const folder of [...created].reverse()) {
    try {
      fs.rmdirSync(folder);
    } catch {
      return;
    }
  }
}

/** Virus scanners keep files open for a moment. */
function withRetry(action) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return action();
    } catch (error) {
      if (!["EPERM", "EBUSY", "EACCES"].includes(error.code) || attempt >= 20) {
        throw error;
      }
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 250);
    }
  }
}

/**
 * Copy the staged package over the installation. Whatever is replaced is moved
 * aside inside the folder first, so a failure restores the previous state.
 * Files that only exist in the installation stay. Call commit() or rollback()
 * on the result; rollback() returns what could not be restored.
 */
function installTree(source, installDir, { fs, path = nodePath }) {
  const backupDir = path.join(installDir, BACKUP_DIR_NAME);
  const journal = [];
  const removeBackup = () => {
    try {
      fs.rmSync(backupDir, {
        recursive: true,
        force: true,
        maxRetries: 12,
        retryDelay: 250,
      });
    } catch {
      // Only leftovers; the next installation removes them.
    }
  };

  const moveAside = (target) => {
    const saved = path.join(backupDir, path.relative(installDir, target));
    fs.mkdirSync(path.dirname(saved), { recursive: true });
    withRetry(() => fs.renameSync(target, saved));
    journal.push({ target, saved });
  };

  const rollback = () => {
    const lost = [];
    for (const { target, saved, placed, created } of journal.reverse()) {
      try {
        if (placed) withRetry(() => fs.rmSync(target, { force: true }));
        if (saved) withRetry(() => fs.renameSync(saved, target));
        if (created) fs.rmdirSync(target);
      } catch {
        // A folder that is not empty holds somebody else's files.
        if (!created) lost.push(target);
      }
    }
    journal.length = 0;
    // A file that could not be restored only exists in the backup.
    if (lost.length === 0) removeBackup();
    return lost;
  };

  const copy = (from, to) => {
    const sourceIsDirectory = fs.lstatSync(from).isDirectory();
    let stat = lstatOrNull(fs, to);
    if (stat) {
      const link = stat.isSymbolicLink();
      const target = link ? statOrNull(fs, to) : stat;
      const isDirectory = Boolean(target && target.isDirectory());
      if (link && isDirectory && !sourceIsDirectory) {
        throw new Error(
          `A link to a folder is in the way of a file: ${to}. Choose another folder.`,
        );
      }
      if (!sourceIsDirectory || !isDirectory) {
        moveAside(to);
        stat = null;
      }
    }
    if (sourceIsDirectory) {
      if (!stat) {
        fs.mkdirSync(to);
        journal.push({ target: to, created: true });
      }
      for (const name of fs.readdirSync(from)) {
        copy(path.join(from, name), path.join(to, name));
      }
      return;
    }
    journal.push({ target: to, placed: true });
    fs.copyFileSync(from, to);
  };

  removeBackup();
  try {
    copy(source, installDir);
  } catch (error) {
    error.lost = rollback();
    throw error;
  }
  return { commit: removeBackup, rollback };
}

/** Files and sizes listed in a ZIP's central directory. */
function listZipEntries(zipPath, { fs }) {
  const file = fs.openSync(zipPath, "r");
  try {
    const read = (position, length) => {
      const buffer = Buffer.alloc(length);
      if (fs.readSync(file, buffer, 0, length, position) !== length) {
        throw new Error("The ZIP package is truncated.");
      }
      return buffer;
    };
    const size = fs.fstatSync(file).size;
    const tail = read(Math.max(0, size - 65557), Math.min(size, 65557));
    const end = tail.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
    if (end < 0) throw new Error("The package is not a ZIP file.");
    let count = tail.readUInt16LE(end + 10);
    let length = tail.readUInt32LE(end + 12);
    let offset = tail.readUInt32LE(end + 16);
    if (count === 0xffff || length === 0xffffffff || offset === 0xffffffff) {
      // ZIP64: the locator right before points to the larger record.
      const record = read(
        Number(tail.readBigUInt64LE(end - 20 + 8)),
        56,
      );
      count = Number(record.readBigUInt64LE(32));
      length = Number(record.readBigUInt64LE(40));
      offset = Number(record.readBigUInt64LE(48));
    }
    const directory = read(offset, length);
    const entries = [];
    let at = 0;
    for (let index = 0; index < count; index += 1) {
      const utf8 = directory.readUInt16LE(at + 8) & 0x800;
      let bytes = directory.readUInt32LE(at + 24);
      const nameLength = directory.readUInt16LE(at + 28);
      const extraLength = directory.readUInt16LE(at + 30);
      const commentLength = directory.readUInt16LE(at + 32);
      const name = directory.toString(
        utf8 ? "utf8" : "latin1",
        at + 46,
        at + 46 + nameLength,
      );
      if (bytes === 0xffffffff) {
        let extra = at + 46 + nameLength;
        const stop = extra + extraLength;
        while (extra < stop && directory.readUInt16LE(extra) !== 1) {
          extra += 4 + directory.readUInt16LE(extra + 2);
        }
        bytes = Number(directory.readBigUInt64LE(extra + 4));
      }
      at += 46 + nameLength + extraLength + commentLength;
      // Without the flag the tools disagree about non-ASCII names.
      if (!name.endsWith("/") && (utf8 || /^[\x20-\x7e]*$/.test(name))) {
        entries.push({ name, size: bytes });
      }
    }
    return entries;
  } finally {
    fs.closeSync(file);
  }
}

/** Throws unless every listed file was extracted completely. */
function assertExtracted(directory, entries, { fs, path = nodePath }) {
  for (const { name, size } of entries) {
    const stat = lstatOrNull(fs, path.join(directory, name));
    if (!stat || !stat.isFile() || stat.size !== size) {
      throw new Error(`The package was extracted incompletely: ${name}`);
    }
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

const quote = (value) => `'${escapePowerShell(value)}'`;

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
    "# Left over when an installation was interrupted.",
    `Remove-Item -LiteralPath (Join-Path $installDir ${quote(BACKUP_DIR_NAME)}) -Recurse -Force`,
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
    "$powershell = Join-Path $env:SystemRoot 'System32\\WindowsPowerShell\\v1.0\\powershell.exe'",
    "Start-Process -FilePath $powershell -WorkingDirectory $env:TEMP -ArgumentList ('-NoProfile -ExecutionPolicy Bypass -File \"{0}\"' -f $tempScript) -WindowStyle Hidden",
  ].join("\r\n");
}

module.exports = {
  APP_EXE_NAME,
  BACKEND_SHORTCUT_NAME,
  BACKUP_DIR_NAME,
  FILE_LIST_NAME,
  INSTALL_INFO_NAME,
  UNINSTALL_KEY,
  UNINSTALLER_NAME,
  assertExtracted,
  buildRemovalScript,
  buildUninstallerScript,
  ensureDirectory,
  escapePowerShell,
  installTree,
  listZipEntries,
  powershellPath,
  removeCreatedFolders,
  systemTool,
  isAppRunning,
  listRelativeFiles,
  mergeFileLists,
  resolveInstallTarget,
};
