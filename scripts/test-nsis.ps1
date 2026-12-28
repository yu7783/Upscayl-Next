# Tests the file logic of src-tauri\nsis\hooks.nsh (safe folder, files in use,
# rollback, removal of the files of version 2) in a small NSIS program with test
# names. It asks for no rights, writes no registry key and works only below
# target\nsis-test.
#
# Needs makensis: from Tauri's or electron-builder's cache, or -Makensis.

param([string]$Makensis)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path $root "target\nsis-test"

if (-not $Makensis) {
  $Makensis = @(
    foreach ($cache in "$env:LOCALAPPDATA\tauri\NSIS", "$env:LOCALAPPDATA\electron-builder\Cache") {
      if (Test-Path $cache) {
        Get-ChildItem $cache -Recurse -Filter makensis.exe | ForEach-Object FullName
      }
    }
  ) | Select-Object -First 1
}
if (-not $Makensis) { throw "makensis was not found; run scripts\package-windows.ps1 once or pass -Makensis" }

if (Test-Path $work) { Remove-Item -LiteralPath $work -Recurse -Force }
[void](New-Item -ItemType Directory -Force $work)

function Write-File($dir, $name, $text = $name) {
  $file = Join-Path $dir $name
  [void][IO.Directory]::CreateDirectory((Split-Path -Parent $file))
  [IO.File]::WriteAllText($file, $text)
}

# Relative path -> content, files and nothing else.
function Get-Tree($dir) {
  $tree = @{}
  if (Test-Path -LiteralPath $dir) {
    foreach ($file in Get-ChildItem -LiteralPath $dir -Recurse -File -Force) {
      $tree[$file.FullName.Substring($dir.Length + 1)] = [IO.File]::ReadAllText($file.FullName)
    }
  }
  return $tree
}

$script:failures = 0
function Assert($condition, $message) {
  if ($condition) { Write-Host "  ok: $message" }
  else { Write-Host "  FAILED: $message"; $script:failures++ }
}

function Assert-Tree($dir, $expected, $message) {
  $actual = Get-Tree $dir
  $wrong = @($expected.Keys | Where-Object { $actual[$_] -cne $expected[$_] })
  $extra = @($actual.Keys | Where-Object { -not $expected.ContainsKey($_) })
  Assert ($wrong.Count -eq 0 -and $extra.Count -eq 0) "$message (wrong: $($wrong -join ', '); extra: $($extra -join ', '))"
}

$new = @("App.exe", "uninstall.exe", "resources\app.asar", "resources\bin\tool.exe",
  "resources\upn-manifest.txt", "added\deeper\new.dll", "blocked.txt")
Write-File $work "legacy.txt" "vulkan-1.dll`r`nlocales\de.pak`r`nUninstall App.exe`r`n"
Write-File $work "new.txt" "new"
$lines = $new | ForEach-Object { "  !insertmacro UpnNew `"$_`"" }
$writes = $new | ForEach-Object { "  File `"/oname=$_`" `"$work\new.txt`"" }
Write-File $work "harness.nsi" @"
Unicode true
RequestExecutionLevel user
OutFile "$work\harness.exe"
InstallDir "$work\unset"
!include "StrFunc.nsh"
`${StrLoc}
Var PassiveMode
Var UpdateMode
!define UPN_OLD_UNINSTALLER "Uninstall App.exe"
!include "$root\src-tauri\nsis\hooks.nsh"
!define UPN_EXE "App.exe"
!define UPN_SUBDIR "App"
!define UPN_LEGACY_LIST "$work\legacy.txt"
!insertmacro UpnInstallerFunctions

Section
  StrCpy `$PassiveMode 0
  StrCpy `$UpdateMode 0
  StrCpy `$UpnForceRun 0
  !insertmacro UpnRequireSafeDir
  SetOutPath `$INSTDIR
  !insertmacro UpnBeginList
$($lines -join "`r`n")
  !insertmacro UpnEndList
  Call UpnPrepare
  CreateDirectory "`$INSTDIR\resources\bin"
  CreateDirectory "`$INSTDIR\added\deeper"
  SetOverwrite try
  ClearErrors
$($writes -join "`r`n")
  !insertmacro UpnCheckWritten
  SetOverwrite on
  Call UpnCommit
SectionEnd

Function .onInstFailed
  Call UpnRollback
FunctionEnd
"@
& $Makensis /WX /V2 /INPUTCHARSET UTF8 "$work\harness.nsi"
if ($LASTEXITCODE -ne 0) { throw "The harness does not compile" }

# NSIS wants /D= last and without quotes, so the arguments are one string.
function Install($dir) {
  $info = [Diagnostics.ProcessStartInfo]::new("$work\harness.exe")
  $info.Arguments = "/S /D=$dir"
  $info.UseShellExecute = $false
  $process = [Diagnostics.Process]::Start($info)
  if (-not $process.WaitForExit(60000)) { $process.Kill(); throw "The harness hangs" }
  return $process.ExitCode
}

function Get-NewTree($extra = @{}) {
  $tree = @{}
  foreach ($name in $new) { $tree[$name] = "new" }
  foreach ($name in $extra.Keys) { $tree[$name] = $extra[$name] }
  return $tree
}

# An installation of version 2 with the user's own files.
$user = @{
  "mine.txt" = "mine"
  "my project\src\main.c" = "code"
  "resources\models\my model.bin" = "weights"
  "resources\native\.venv\pyvenv.cfg" = "venv"
  "locales\my own.pak" = "mine too"
}
function New-Old($dir, $manifest) {
  $old = @("App.exe", "Uninstall App.exe", "vulkan-1.dll", "locales\de.pak",
    "resources\app.asar", "resources\app.asar.unpacked\node_modules\x\y.js", "resources\bin\tool.exe")
  foreach ($name in $old) { Write-File $dir $name "old $name" }
  foreach ($name in $user.Keys) { Write-File $dir $name $user[$name] }
  if ($manifest) {
    $list = $old + "resources\uninstall-manifest.txt" + "..\outside.txt" + "$work\outside.txt" + "\rooted.txt"
    Write-File $dir "resources\uninstall-manifest.txt" (($list -join "`r`n") + "`r`n")
  }
}

Write-Host "=== safe folder"
Assert ((Install "$work\fresh") -eq 0) "installs into a new folder"
Assert-Tree "$work\fresh" (Get-NewTree) "only the new files are there"
Write-File "$work\photos" "holiday.txt"
Assert ((Install "$work\photos") -eq 0) "a folder with other files gets a subfolder"
Assert-Tree "$work\photos" (@{ "holiday.txt" = "holiday.txt" } + (Get-Tree "$work\photos\App" | ForEach-Object {
        $tree = @{}; foreach ($name in $_.Keys) { $tree["App\$name"] = $_[$name] }; $tree
      })) "the user's file stays beside it"
Write-File "$work\taken" "a.txt"
Write-File "$work\taken\App" "b.txt"
$before = Get-Tree "$work\taken"
Assert ((Install "$work\taken") -eq 2) "a foreign subfolder ends Setup with 2"
Assert-Tree "$work\taken" $before "nothing changed"

Write-Host "=== over version 2"
Write-File $work "outside.txt" "outside"
New-Old "$work\listed" $true
Assert ((Install "$work\listed") -eq 0) "installs over an installation with a file list"
Assert-Tree "$work\listed" (Get-NewTree $user) "listed files are gone, the user's files stay"
Assert (-not (Test-Path "$work\listed\resources\app.asar.unpacked")) "emptied folders are removed"
Assert (Test-Path "$work\outside.txt") "entries that leave the folder are ignored"
New-Old "$work\unlisted" $false
Assert ((Install "$work\unlisted") -eq 0) "installs over 2.1.1 and older"
$kept = @{ "resources\app.asar.unpacked\node_modules\x\y.js" = "old resources\app.asar.unpacked\node_modules\x\y.js" }
Assert-Tree "$work\unlisted" (Get-NewTree ($user + $kept)) "the built-in list is used"

Write-Host "=== over version 3"
Write-File "$work\next" "App.exe" "old"
Write-File "$work\next" "gone.dll" "old"
Write-File "$work\next" "mine.txt" "mine"
Write-File "$work\next" "resources\upn-manifest.txt" "App.exe`r`ngone.dll`r`nresources\upn-manifest.txt`r`n"
Assert ((Install "$work\next") -eq 0) "installs over an earlier version 3"
Assert-Tree "$work\next" (Get-NewTree @{ "mine.txt" = "mine" }) "files that are no longer shipped are removed"

Write-Host "=== a file in use"
New-Old "$work\busy" $true
$before = Get-Tree "$work\busy"
$lock = [IO.File]::Open("$work\busy\resources\app.asar", "Open", "Read", "Read")
try { Assert ((Install "$work\busy") -eq 2) "Setup ends with 2" } finally { $lock.Dispose() }
Assert-Tree "$work\busy" $before "nothing changed"

Write-Host "=== a file that cannot be written"
New-Old "$work\broken" $true
Write-File "$work\broken" "blocked.txt\inside" "a folder where the last file goes"
$before = Get-Tree "$work\broken"
Assert ((Install "$work\broken") -eq 2) "Setup ends with 2"
Assert-Tree "$work\broken" $before "the old version is back"

if ($script:failures) { throw "$($script:failures) checks failed" }
Write-Host "All NSIS tests passed."
