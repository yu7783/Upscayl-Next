$ErrorActionPreference = 'Stop'
$installDir = @@installDir@@
$stageDir = @@stageDir@@
$backupDir = @@backupDir@@
$version = @@version@@
# A log that cannot be written must not stop the restore or the restart.
function Write-Log($text) {
  try { Add-Content -LiteralPath @@logPath@@ -Encoding UTF8 -Value ('[{0:s}] {1}' -f (Get-Date), $text) } catch {}
}
# The app only closes once this exists: a script that PowerShell cannot
# parse or may not run must not leave the app closed.
try { [IO.File]::WriteAllText(@@started@@, '') } catch { exit 1 }
# Closing the app takes a moment, and antivirus may hold on to files.
function Move-Retry($from, $to) {
  $deadline = (Get-Date).AddSeconds(@@waitSeconds@@)
  while ($true) {
    try {
      [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
      # Also moves single files.
      [IO.Directory]::Move($from, $to)
      return
    } catch {
      if ((Get-Date) -ge $deadline) { throw }
      Start-Sleep -Milliseconds 300
    }
  }
}
# Built from names: FullName may spell a short (8.3) path differently.
function Get-Names($dir, $prefix) {
  foreach ($entry in Get-ChildItem -LiteralPath $dir -Force) {
    if ($entry.PSIsContainer) { Get-Names $entry.FullName ($prefix + $entry.Name + '\') }
    else { $prefix + $entry.Name }
  }
}
$done = New-Object System.Collections.ArrayList
$lost = $false
$failed = $false
try {
  Wait-Process -Id @@appPid@@ -Timeout @@waitSeconds@@ -ErrorAction SilentlyContinue
  $files = @(Get-Names $stageDir '')
  if ($files.Count -eq 0) { throw 'The update contains no files.' }
  $exeName = @@exeName@@
  # The executable goes first: while it is locked, nothing has changed yet.
  $ordered = @($exeName) + @($files | Where-Object { $_ -ne $exeName })
  foreach ($file in $ordered) {
    $target = Join-Path $installDir $file
    $step = @{ Target = $target; Backup = $null; Placed = $false }
    if (Test-Path -LiteralPath $target) {
      $saved = Join-Path $backupDir $file
      Move-Retry $target $saved
      $step.Backup = $saved
    }
    [void]$done.Add($step)
    Move-Retry (Join-Path $stageDir $file) $target
    $step.Placed = $true
  }
  $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Upscayl-Next'
  $entry = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
  if ($entry -and ([string]$entry.InstallLocation).TrimEnd('\') -eq $installDir.TrimEnd('\')) {
    Set-ItemProperty -LiteralPath $key -Name DisplayName -Value ('Upscayl-Next ' + $version)
    Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $version
  }
  Write-Log ('Updated to ' + $version)
} catch {
  $failed = $true
  Write-Log ('Update failed, restoring the previous version: ' + $_)
  for ($i = $done.Count - 1; $i -ge 0; $i--) {
    $step = $done[$i]
    try {
      if ($step.Placed) { Remove-Item -LiteralPath $step.Target -Force -Recurse }
      if ($step.Backup) { Move-Retry $step.Backup $step.Target }
    } catch {
      $lost = $true
      Write-Log ('Could not restore ' + $step.Target + ': ' + $_)
    }
  }
}
$exe = Join-Path $installDir @@exeName@@
@@launch@@$ErrorActionPreference = 'SilentlyContinue'
# A file that could not be restored only exists in the backup: keep it.
if (-not $lost) { Remove-Item -LiteralPath @@workDir@@ -Recurse -Force }
Remove-Item -LiteralPath $PSCommandPath -Force
@@failure@@
