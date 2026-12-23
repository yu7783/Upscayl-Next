/**
 * Helpers for updating an installation made by the downloader (or unpacked
 * from the ZIP) in place. Only installations made by the NSIS setup may be
 * updated with Setup.exe: it always installs into its own folder and would
 * leave a second copy of the app behind for everybody else.
 */

/**
 * - "folder": installed by the downloader, which records its files
 * - "nsis": installed by Setup.exe
 * - "portable": unpacked by hand; updated by the user
 */
export type InstallKind = "folder" | "nsis" | "portable";

export const INSTALL_INFO_NAME = "install.json";
export const FILE_LIST_NAME = "uninstall-files.txt";
export const NSIS_UNINSTALLER_NAME = "Uninstall Upscayl-Next.exe";
/** Written by the update script into its work folder as soon as it runs. */
export const UPDATE_STARTED_NAME = "started";

/** `rootFiles` are the names found next to the app executable. */
export function detectInstallKind(rootFiles: readonly string[]): InstallKind {
  const names = new Set(rootFiles.map((name) => name.toLowerCase()));
  if (names.has(NSIS_UNINSTALLER_NAME.toLowerCase())) return "nsis";
  if (
    names.has(INSTALL_INFO_NAME.toLowerCase()) &&
    names.has(FILE_LIST_NAME.toLowerCase())
  ) {
    return "folder";
  }
  return "portable";
}

export function getUpdatePackage(version: string): {
  tag: string;
  zipName: string;
  zipUrl: string;
  checksumsUrl: string;
  pageUrl: string;
} {
  const clean = version.replace(/^v/i, "");
  const tag = `v${clean}`;
  const releases = "https://github.com/yu7783/Upscayl-Next/releases";
  const zipName = `Upscayl-Next-Setup-${clean}.zip`;
  return {
    tag,
    zipName,
    zipUrl: `${releases}/download/${tag}/${zipName}`,
    checksumsUrl: `${releases}/download/${tag}/SHA256SUMS.txt`,
    pageUrl: `${releases}/tag/${tag}`,
  };
}

/** Find the hash of `fileName` in the text of a SHA256SUMS.txt file. */
export function findChecksum(
  checksums: string,
  fileName: string,
): string | null {
  for (const line of checksums.split(/\r?\n/)) {
    const match = line.trim().match(/^([a-f0-9]{64})\s+\*?(.+)$/i);
    if (match && match[2].toLowerCase() === fileName.toLowerCase()) {
      return match[1].toLowerCase();
    }
  }
  return null;
}

/** Keep files of earlier versions listed, so uninstalling removes them too. */
export function mergeFileLists(
  previousText: string,
  files: readonly string[],
): string[] {
  const previous = previousText
    .replace(/^\uFEFF/, "")
    .split(/\r?\n/)
    .filter(Boolean);
  return Array.from(new Set([...previous, ...files])).sort();
}

/** PowerShell also ends a single-quoted string at the typographic quotes. */
const quote = (value: string) =>
  `'${value.replace(/['\u2018\u2019\u201A\u201B]/g, "$&$&")}'`;

/**
 * PowerShell that runs after the app has closed: it moves the staged files
 * over the installed ones and starts the app again. Every replaced file is
 * kept until the end, so a failure restores the previous version completely.
 */
export function buildUpdateScript({
  installDir,
  stageDir,
  backupDir,
  workDir,
  exeName,
  version,
  appPid,
  logPath,
  waitSeconds = 60,
  launch = true,
  failureMessage,
}: {
  installDir: string;
  stageDir: string;
  backupDir: string;
  /** Holds the staged files and the backup. Removed at the end. */
  workDir: string;
  exeName: string;
  version: string;
  appPid: number;
  logPath: string;
  waitSeconds?: number;
  /** Start the app again when done. */
  launch?: boolean;
  /** Shown when the previous version is started again instead. */
  failureMessage?: string;
}): string {
  return [
    "$ErrorActionPreference = 'Stop'",
    `$installDir = ${quote(installDir)}`,
    `$stageDir = ${quote(stageDir)}`,
    `$backupDir = ${quote(backupDir)}`,
    `$version = ${quote(version)}`,
    "# A log that cannot be written must not stop the restore or the restart.",
    "function Write-Log($text) {",
    `  try { Add-Content -LiteralPath ${quote(logPath)} -Encoding UTF8 -Value ('[{0:s}] {1}' -f (Get-Date), $text) } catch {}`,
    "}",
    "# The app only closes once this exists: a script that PowerShell cannot",
    "# parse or may not run must not leave the app closed.",
    `try { [IO.File]::WriteAllText(${quote(`${workDir}\${UPDATE_STARTED_NAME}`)}, '') } catch { exit 1 }`,
    "# Closing the app takes a moment, and antivirus may hold on to files.",
    "function Move-Retry($from, $to) {",
    `  $deadline = (Get-Date).AddSeconds(${waitSeconds})`,
    "  while ($true) {",
    "    try {",
    "      [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))",
    "      # Also moves single files.",
    "      [IO.Directory]::Move($from, $to)",
    "      return",
    "    } catch {",
    "      if ((Get-Date) -ge $deadline) { throw }",
    "      Start-Sleep -Milliseconds 300",
    "    }",
    "  }",
    "}",
    "# Built from names: FullName may spell a short (8.3) path differently.",
    "function Get-Names($dir, $prefix) {",
    "  foreach ($entry in Get-ChildItem -LiteralPath $dir -Force) {",
    "    if ($entry.PSIsContainer) { Get-Names $entry.FullName ($prefix + $entry.Name + '\\') }",
    "    else { $prefix + $entry.Name }",
    "  }",
    "}",
    "$done = New-Object System.Collections.ArrayList",
    "$lost = $false",
    "$failed = $false",
    "try {",
    `  Wait-Process -Id ${appPid} -Timeout ${waitSeconds} -ErrorAction SilentlyContinue`,
    "  $files = @(Get-Names $stageDir '')",
    "  if ($files.Count -eq 0) { throw 'The update contains no files.' }",
    `  $exeName = ${quote(exeName)}`,
    "  # The executable goes first: while it is locked, nothing has changed yet.",
    "  $ordered = @($exeName) + @($files | Where-Object { $_ -ne $exeName })",
    "  foreach ($file in $ordered) {",
    "    $target = Join-Path $installDir $file",
    "    $step = @{ Target = $target; Backup = $null; Placed = $false }",
    "    if (Test-Path -LiteralPath $target) {",
    "      $saved = Join-Path $backupDir $file",
    "      Move-Retry $target $saved",
    "      $step.Backup = $saved",
    "    }",
    "    [void]$done.Add($step)",
    "    Move-Retry (Join-Path $stageDir $file) $target",
    "    $step.Placed = $true",
    "  }",
    "  $key = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Upscayl-Next'",
    "  $entry = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue",
    "  if ($entry -and ([string]$entry.InstallLocation).TrimEnd('\\') -eq $installDir.TrimEnd('\\')) {",
    "    Set-ItemProperty -LiteralPath $key -Name DisplayName -Value ('Upscayl-Next ' + $version)",
    "    Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $version",
    "  }",
    "  Write-Log ('Updated to ' + $version)",
    "} catch {",
    "  $failed = $true",
    "  Write-Log ('Update failed, restoring the previous version: ' + $_)",
    "  for ($i = $done.Count - 1; $i -ge 0; $i--) {",
    "    $step = $done[$i]",
    "    try {",
    "      if ($step.Placed) { Remove-Item -LiteralPath $step.Target -Force -Recurse }",
    "      if ($step.Backup) { Move-Retry $step.Backup $step.Target }",
    "    } catch {",
    "      $lost = $true",
    "      Write-Log ('Could not restore ' + $step.Target + ': ' + $_)",
    "    }",
    "  }",
    "}",
    `$exe = Join-Path $installDir ${quote(exeName)}`,
    ...(launch
      ? [
          "if (Test-Path -LiteralPath $exe) { Start-Process -FilePath $exe -WorkingDirectory $installDir }",
        ]
      : []),
    "$ErrorActionPreference = 'SilentlyContinue'",
    "# A file that could not be restored only exists in the backup: keep it.",
    `if (-not $lost) { Remove-Item -LiteralPath ${quote(workDir)} -Recurse -Force }`,
    "Remove-Item -LiteralPath $PSCommandPath -Force",
    ...(failureMessage
      ? [
          `if ($failed) { [void](New-Object -ComObject WScript.Shell).Popup(${quote(failureMessage)}, 0, 'Upscayl-Next', 48) }`,
        ]
      : []),
  ].join("\r\n");
}

/**
 * Arguments for a PowerShell that starts the script in a second one and exits.
 * A PowerShell started with Node's `detached` option has no console: it exits
 * with code 0 without running anything. Without `detached` it would be stopped
 * together with the app. The second one has a hidden console and keeps running.
 */
export const buildUpdateLauncherArgs = (
  powershell: string,
  scriptPath: string,
): string[] => {
  return [
    "-NoProfile",
    "-Command",
    `$ErrorActionPreference='Stop'; Start-Process -FilePath ${quote(powershell)} -WindowStyle Hidden -ArgumentList ${quote(`-NoProfile -ExecutionPolicy Bypass -File "${scriptPath}"`)}`,
  ];
};
