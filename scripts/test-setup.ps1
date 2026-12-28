# Runs the real Setup.exe on a throw-away CI machine: updates from 2.1.1 and
# 2.1.2 with the arguments their updater passes, the user's own files in the
# folder, start, an update of version 3, a locked file, uninstall, fresh
# installs. It installs and uninstalls for all users, so it refuses to run
# anywhere else.
#
# Usage (GitHub-hosted runner only):
#   ./scripts/test-setup.ps1 -NewSetup <exe> -Version 3.0.0 -OldSetup <2.1.1 exe>,<2.1.2 exe>

param(
  [Parameter(Mandatory = $true)][string]$NewSetup,
  [Parameter(Mandatory = $true)][string]$Version,
  [Parameter(Mandatory = $true)][string[]]$OldSetup
)

if ($env:GITHUB_ACTIONS -ne "true" -or $env:RUNNER_ENVIRONMENT -ne "github-hosted") {
  throw "test-setup.ps1 installs and uninstalls Upscayl-Next; it only runs on a GitHub-hosted runner."
}

$ErrorActionPreference = "Stop"

Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class UpnWindows {
  delegate bool EnumProc(IntPtr window, IntPtr parameter);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr parameter);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr parameter);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint id);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);

  // The window of NSIS holds its pages as child dialogs; a message box does not.
  static bool HasPages(IntPtr window) {
    var found = false;
    EnumChildWindows(window, (child, x) => {
      var name = new StringBuilder(64);
      GetClassName(child, name, name.Capacity);
      found = found || name.ToString() == "#32770";
      return true;
    }, IntPtr.Zero);
    return found;
  }

  static string Text(IntPtr window) {
    var text = new StringBuilder(1024);
    GetWindowText(window, text, text.Capacity);
    return text.ToString();
  }

  // Visible message boxes and dialogs of a process: handle and all their text.
  public static List<KeyValuePair<IntPtr, string>> Dialogs(int process) {
    var found = new List<KeyValuePair<IntPtr, string>>();
    EnumWindows((window, unused) => {
      uint id;
      GetWindowThreadProcessId(window, out id);
      var name = new StringBuilder(64);
      GetClassName(window, name, name.Capacity);
      if (id == process && IsWindowVisible(window) && name.ToString() == "#32770" && !HasPages(window)) {
        var all = new StringBuilder(Text(window));
        EnumChildWindows(window, (child, x) => { all.Append(" | ").Append(Text(child)); return true; }, IntPtr.Zero);
        found.Add(new KeyValuePair<IntPtr, string>(window, all.ToString()));
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@

function Write-Step($text) { Write-Host "`n=== $text" }

function Assert($condition, $message) {
  if (-not $condition) { throw "FAILED: $message" }
  Write-Host "  ok: $message"
}

function Write-Diagnostics {
  Write-Host "--- windows and processes"
  foreach ($process in Get-Process) {
    foreach ($dialog in [UpnWindows]::Dialogs($process.Id)) {
      Write-Host "dialog of $($process.ProcessName) ($($process.Id)): $($dialog.Value)"
    }
  }
  Get-Process | Sort-Object ProcessName |
    Format-Table Id, ProcessName, MainWindowTitle, Path -AutoSize | Out-String -Width 250 | Write-Host
}

# Waits for a setup or uninstaller. A dialog fails the test, unless it is the
# expected one, which is then closed. Returns the text of closed dialogs. The
# main window has no page for a moment before it closes and then looks like a
# dialog, so an unexpected one has to stay for 10 seconds.
function Wait-Tool($process, $what, [int]$minutes = 10, [string]$expectDialog = "") {
  $deadline = (Get-Date).AddMinutes($minutes)
  $seen = ""
  $since = @{}
  while (-not $process.WaitForExit(1000)) {
    foreach ($dialog in [UpnWindows]::Dialogs($process.Id)) {
      if ($expectDialog -and $dialog.Value -match $expectDialog) {
        $seen = $dialog.Value
        [void][UpnWindows]::PostMessage($dialog.Key, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) # WM_CLOSE
      } elseif (-not $since.ContainsKey($dialog.Key)) {
        $since[$dialog.Key] = Get-Date
      } elseif (((Get-Date) - $since[$dialog.Key]).TotalSeconds -ge 10) {
        Write-Diagnostics
        $process.Kill($true)
        throw "FAILED: $what shows a dialog: $($dialog.Value)"
      }
    }
    if ((Get-Date) -gt $deadline) {
      Write-Diagnostics
      $process.Kill($true)
      throw "FAILED: $what did not finish within $minutes minutes"
    }
  }
  return $seen
}

# The arguments are one string: NSIS wants /D= last and without quotes.
function Start-Tool($file, $arguments) {
  Write-Host "  run: `"$file`" $arguments"
  $info = [Diagnostics.ProcessStartInfo]::new($file)
  $info.Arguments = $arguments
  $info.UseShellExecute = $false
  return [Diagnostics.Process]::Start($info)
}

function Invoke-Setup($file, $arguments) {
  $process = Start-Tool $file $arguments
  [void](Wait-Tool $process "Setup")
  Assert ($process.ExitCode -eq 0) "Setup exits with 0 (got $($process.ExitCode))"
}

function Get-Entry {
  Get-ItemProperty -Path @(
    "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"
  ) -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like "Upscayl-Next*" }
}

$publicDesktop = [Environment]::GetFolderPath("CommonDesktopDirectory")
$commonPrograms = [Environment]::GetFolderPath("CommonPrograms")
$shortcuts = @(
  (Join-Path $publicDesktop "Upscayl-Next.lnk"),
  (Join-Path $commonPrograms "Upscayl-Next.lnk"),
  (Join-Path $commonPrograms "Upscayl-Next - Set up AI backend.lnk")
)

# Relative path -> SHA-256 of every file below a folder.
function Get-Snapshot($dir) {
  $snapshot = @{}
  if (Test-Path -LiteralPath $dir) {
    foreach ($file in Get-ChildItem -LiteralPath $dir -Recurse -File -Force) {
      $snapshot[$file.FullName.Substring($dir.Length + 1)] = (Get-FileHash -LiteralPath $file.FullName).Hash
    }
  }
  return $snapshot
}

function Assert-Unchanged($dir, $expected, $message) {
  $actual = Get-Snapshot $dir
  $wrong = @($expected.Keys | Where-Object { $actual[$_] -ne $expected[$_] })
  Assert ($wrong.Count -eq 0) "$message (missing or changed: $($wrong -join ', '))"
}

function Assert-Only($dir, $expected, $message) {
  Assert-Unchanged $dir $expected $message
  $extra = @((Get-Snapshot $dir).Keys | Where-Object { -not $expected.ContainsKey($_) })
  Assert ($extra.Count -eq 0) "$message, nothing else is left (left: $($extra -join ', '))"
}

function New-Files($dir, $names) {
  foreach ($name in $names) {
    $file = Join-Path $dir $name
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $file))
    [IO.File]::WriteAllText($file, "the user's own file $name")
  }
  return Get-Snapshot $dir
}

$uninstallKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
$oldGuid = "b0f6be7d-0c56-50f9-abcc-91b61de660a2"

function Assert-Installed($dir, $expectedVersion) {
  foreach ($name in @("Upscayl-Next.exe", "uninstall.exe", "resources\app.asar", "resources\upn-manifest.txt", "resources\bin\upscayl-bin.exe", "resources\models\orca-sr-core-x2.bin")) {
    Assert (Test-Path -LiteralPath (Join-Path $dir $name) -PathType Leaf) "installed: $name"
  }
  $found = (Get-Item -LiteralPath (Join-Path $dir "Upscayl-Next.exe")).VersionInfo.ProductVersion
  Assert ($found -like "$($expectedVersion.Split('-')[0])*") "the app is version $expectedVersion (got $found)"
  $entry = @(Get-Entry)
  Assert ($entry.Count -eq 1) "one uninstall entry (got $($entry.PSChildName -join ', '))"
  Assert ($entry[0].PSChildName -eq "Upscayl-Next") "the entry is the new one"
  Assert ($entry[0].DisplayVersion -eq $expectedVersion) "the entry says $expectedVersion (got $($entry[0].DisplayVersion))"
  Assert ($entry[0].UninstallString -eq "`"$dir\uninstall.exe`"") "the entry points into $dir (got $($entry[0].UninstallString))"
  Assert (-not (Test-Path -LiteralPath "HKLM:\SOFTWARE\$oldGuid")) "the key of version 2 is gone"
  Assert (-not (Test-Path -LiteralPath "$uninstallKey\$oldGuid")) "the entry of version 2 is gone"
  Assert (-not (Test-Path -LiteralPath "$dir\.upn-setup-backup")) "no backup folder is left"
  foreach ($shortcut in $shortcuts) {
    Assert (Test-Path -LiteralPath $shortcut) "shortcut: $shortcut"
  }
}

# The exact file list of an installation: what the manifest names and no more.
function Assert-OnlyShipped($dir, $others) {
  $shipped = @(Get-Content -LiteralPath "$dir\resources\upn-manifest.txt")
  $extra = @((Get-Snapshot $dir).Keys | Where-Object {
      $shipped -notcontains $_ -and -not $others.ContainsKey($_) -and $_ -notlike "resources\native\.venv\*" })
  Assert ($extra.Count -eq 0) "no file of version 2 is left (left: $($extra -join ', '))"
  foreach ($name in "locales\en-US.pak", "vulkan-1.dll", "resources\app.asar.unpacked", "Uninstall Upscayl-Next.exe", "resources\uninstall-manifest.txt", "resources\elevate.exe") {
    Assert (-not (Test-Path -LiteralPath (Join-Path $dir $name))) "gone: $name"
  }
}

# Without _?= the uninstaller copies itself to TEMP and returns at once.
function Uninstall($dir) {
  $process = Start-Tool (Join-Path $dir "uninstall.exe") "/S"
  [void](Wait-Tool $process "the uninstaller")
  $deadline = (Get-Date).AddMinutes(10)
  while ($true) {
    $copies = @(Get-Process | Where-Object { $_.ProcessName -match "^(Un|Au)_" })
    foreach ($copy in $copies) { [void](Wait-Tool $copy "the uninstaller") }
    if ($copies.Count -eq 0 -and -not (Get-Entry)) { break }
    if ((Get-Date) -gt $deadline) {
      Write-Diagnostics
      throw "FAILED: the uninstaller did not remove its entry within 10 minutes"
    }
    Start-Sleep -Seconds 1
  }
  foreach ($shortcut in $shortcuts) {
    Assert (-not (Test-Path -LiteralPath $shortcut)) "shortcut removed: $shortcut"
  }
}

function Get-AppProcesses($dir) {
  @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$dir\", [StringComparison]::OrdinalIgnoreCase) })
}

# Ends what runs from the test installation, and only that.
function Stop-App($dir) {
  Get-AppProcesses $dir | Stop-Process -Force -ErrorAction SilentlyContinue
  $deadline = (Get-Date).AddSeconds(30)
  while ((Get-AppProcesses $dir).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
  Start-Sleep -Seconds 2
}

$NewSetup = (Resolve-Path -LiteralPath $NewSetup).Path
$OldSetup = @($OldSetup | ForEach-Object { (Resolve-Path -LiteralPath $_).Path })
$newSetupHash = (Get-FileHash -LiteralPath $NewSetup).Hash
Assert (-not (Get-Entry)) "the runner has no Upscayl-Next yet"

# 2.1.1 runs native\setup.ps1 even when silent, installs gigabytes of packages
# and shows a dialog if that fails. It starts "powershell.exe" by name, so a
# stand-in next to the old Setup answers instead.
$work = Join-Path $env:RUNNER_TEMP "upn-setup-test"
[void][IO.Directory]::CreateDirectory($work)
$stubSource = Join-Path $work "stub.cs"
Set-Content -LiteralPath $stubSource -Encoding ascii -Value 'class P { static void Main() { System.IO.File.WriteAllText(System.Reflection.Assembly.GetExecutingAssembly().Location + ".called", ""); } }'
$stub = Join-Path $work "powershell.exe"
& (Join-Path $env:SystemRoot "Microsoft.NET\Framework64\v4.0.30319\csc.exe") /nologo "/out:$stub" $stubSource
Assert ($LASTEXITCODE -eq 0) "the stand-in for powershell.exe is built"

Write-Step "a) updates of version 2 installations that hold the user's files"
$mixed = "C:\upn test\Upscayl-Next"
$nonAscii = "$([char]0x65E5)$([char]0x672C) $([char]0x00E9).txt"
$ownFiles = @(
  "mine.txt",
  "my project\src\main.c",
  $nonAscii,
  "resources\my notes.txt",
  "resources\models\my own model.bin"
)
# The two argument forms of the updater of version 2, neither names a folder.
$cases = foreach ($old in $OldSetup) {
  foreach ($arguments in "--updated /S", "--updated --force-run") {
    @{ Old = $old; Arguments = $arguments }
  }
}
$foreign = $null
$caseNumber = 0
foreach ($case in $cases) {
  $caseNumber++
  Write-Step "a$caseNumber) $(Split-Path -Leaf $case.Old) then $($case.Arguments)"
  if ($caseNumber -gt 1) {
    Uninstall $mixed
    Remove-Item -LiteralPath $mixed -Recurse -Force
  }
  $oldCopy = Join-Path $work "old-setup.exe"
  Copy-Item -LiteralPath $case.Old -Destination $oldCopy -Force
  Invoke-Setup $oldCopy "/S /D=$mixed"
  Assert (Test-Path -LiteralPath "$mixed\Uninstall Upscayl-Next.exe") "version 2 is installed"
  # Afterwards: 2.1.2 does not install into a folder that holds other files.
  $snapshot = New-Files $mixed $ownFiles
  $foreign = @{}
  foreach ($name in $ownFiles) { $foreign[$name] = $snapshot[$name] }
  # Stands for the environment of the AI backend, which the app owns.
  [void][IO.Directory]::CreateDirectory("$mixed\resources\native\.venv")
  Set-Content -LiteralPath "$mixed\resources\native\.venv\pyvenv.cfg" -Value "home = none"

  Invoke-Setup $NewSetup $case.Arguments
  Assert-Unchanged $mixed $foreign "the update keeps the user's files"
  Assert-Installed $mixed $Version
  Assert-OnlyShipped $mixed $foreign
  Assert (Test-Path -LiteralPath "$mixed\resources\native\.venv\pyvenv.cfg") "the environment of the AI backend is kept"
  if ($case.Arguments -like "*--force-run*") {
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-AppProcesses $mixed).Count -eq 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    Assert ((Get-AppProcesses $mixed).Count -gt 0) "--force-run starts the new version"
    Stop-App $mixed
  }
}

Write-Step "b) the installed app runs"
$info = [Diagnostics.ProcessStartInfo]::new("$mixed\Upscayl-Next.exe", "--cli --version")
$info.UseShellExecute = $false
$info.RedirectStandardOutput = $true
$info.RedirectStandardError = $true
$cli = [Diagnostics.Process]::Start($info)
$stdout = $cli.StandardOutput.ReadToEndAsync()
$stderr = $cli.StandardError.ReadToEndAsync()
[void](Wait-Tool $cli "--cli --version" 3)
Write-Host $stdout.Result
Write-Host $stderr.Result
Assert ($cli.ExitCode -eq 0) "--cli --version exits with 0 (got $($cli.ExitCode))"
Assert ($stdout.Result -match [regex]::Escape("upscayl-next v$Version")) "--cli --version prints $Version"

$app = Start-Tool "$mixed\Upscayl-Next.exe" ""
$started = Get-Date
do {
  Start-Sleep -Seconds 1
  $app.Refresh()
  if ($app.HasExited) { throw "FAILED: the app exited during start with code $($app.ExitCode)" }
  $dialogs = [UpnWindows]::Dialogs($app.Id)
  if ($dialogs.Count -gt 0) {
    Write-Diagnostics
    throw "FAILED: the app shows a dialog: $($dialogs[0].Value)"
  }
  $elapsed = ((Get-Date) - $started).TotalSeconds
  if ($elapsed -gt 120) {
    Write-Diagnostics
    throw "FAILED: the app showed no window within 120 seconds"
  }
} while ($elapsed -lt 15 -or $app.MainWindowHandle -eq [IntPtr]::Zero)
Write-Host "  window: $($app.MainWindowTitle)"
Assert ($app.CloseMainWindow()) "the window accepts the close request"
if (-not $app.WaitForExit(60000)) {
  Write-Diagnostics
  throw "FAILED: the app did not exit within 60 seconds after closing its window"
}
Assert ($app.ExitCode -eq 0) "the app exits cleanly (got $($app.ExitCode))"
$deadline = (Get-Date).AddSeconds(30)
while ((Get-AppProcesses $mixed).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
Assert ((Get-AppProcesses $mixed).Count -eq 0) "no process of the app is left"

Write-Step "c) update of version 3, as its updater runs it"
Invoke-Setup $NewSetup "/P /UPDATE /R"
Assert-Installed $mixed $Version
Assert-Unchanged $mixed $foreign "the update keeps the user's files"
$deadline = (Get-Date).AddSeconds(60)
while ((Get-AppProcesses $mixed).Count -eq 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
Assert ((Get-AppProcesses $mixed).Count -gt 0) "/R starts the app again"
Stop-App $mixed

Write-Step "c2) update while a file is in use"
$before = Get-Snapshot $mixed
$lock = [IO.File]::Open("$mixed\resources\app.asar", "Open", "Read", "Read")
try {
  $update = Start-Tool $NewSetup "--updated /S"
  [void](Wait-Tool $update "Setup" 15)
  Assert ($update.ExitCode -eq 2) "Setup reports the failure with 2 (got $($update.ExitCode))"
} finally {
  $lock.Dispose()
}
Assert-Only $mixed $before "the installation is as before"
Assert-Installed $mixed $Version

Write-Step "d) silent uninstall"
$menu = "HKCU:\Software\Classes\Directory\shell\UpscaylNext"
[void](New-Item -Path $menu -Force)
Uninstall $mixed
Assert (-not (Test-Path -LiteralPath $menu)) "the Explorer menu entry is removed"
Assert-Only $mixed $foreign "only the user's files remain"

Write-Step "e) fresh installs"
foreach ($case in @(
    @{ Chosen = "C:\upn other\photos"; Own = "holiday.txt" },
    @{ Chosen = "C:\upn git\Upscayl-Next"; Own = "src\main.c" }
  )) {
  $own = New-Files $case.Chosen @($case.Own)
  $target = Join-Path $case.Chosen "Upscayl-Next"
  Invoke-Setup $NewSetup "/S /D=$($case.Chosen)"
  Assert-Installed $target $Version
  Assert-Unchanged $case.Chosen $own "installing keeps the user's files"
  Uninstall $target
  Assert (-not (Test-Path -LiteralPath $target)) "the app folder is gone: $target"
  Assert-Only $case.Chosen $own "uninstalling keeps the user's files"
}

$taken = "C:\upn taken"
$own = New-Files $taken @("a.txt", "Upscayl-Next\b.txt")
$process = Start-Tool $NewSetup "/S /D=$taken"
[void](Wait-Tool $process "Setup")
Assert ($process.ExitCode -eq 2) "a folder with other files in both places ends Setup with 2 (got $($process.ExitCode))"
Assert-Only $taken $own "nothing is written there"
Assert (-not (Get-Entry)) "and nothing is registered"

$default = Join-Path $env:ProgramFiles "Upscayl-Next"
Assert (-not (Test-Path -LiteralPath $default)) "the default folder does not exist yet"
Invoke-Setup $NewSetup "/S"
Assert-Installed $default $Version
Uninstall $default
Assert (-not (Test-Path -LiteralPath $default)) "the default folder is gone"

Assert ((Get-FileHash -LiteralPath $NewSetup).Hash -eq $newSetupHash) "the built Setup is unchanged"
Write-Host "`nAll Setup tests passed."
