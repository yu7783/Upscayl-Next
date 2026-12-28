# Builds the files of a Windows release from one staged tree:
#   target\package\Upscayl-Next-Setup-<version>.exe   NSIS Setup
#   target\package\Upscayl-Next-Setup-<version>.zip   what version 2 updates from
#   target\package\latest.yml, SHA256SUMS.txt
# Nothing is installed and nothing is published.
#
# Needs: node_modules (npm ci), the Rust toolchain. The Tauri CLI is built into
# target\tools when it is missing.

param(
  # Use the renderer\out that is already there.
  [switch]$SkipPage
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$root = Split-Path -Parent $PSScriptRoot
$stage = Join-Path $root "target\stage"
$out = Join-Path $root "target\package"
$tauriVersion = "2.13.1"

function Invoke-Checked {
  param([string]$File, [string[]]$Arguments)
  & $File @Arguments
  if ($LASTEXITCODE -ne 0) { throw "$File $($Arguments -join ' ') failed with $LASTEXITCODE" }
}

# The version has one source, the Cargo workspace; the others must agree.
$cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($cargo -notmatch '(?s)\[workspace\.package\][^\[]*?\bversion\s*=\s*"([^"]+)"') {
  throw "Cargo.toml has no workspace version"
}
$version = $Matches[1]
$package = (Get-Content (Join-Path $root "package.json") -Raw | ConvertFrom-Json).version
if ($package -cne $version) { throw "package.json says $package, Cargo.toml says $version" }
foreach ($name in "tauri.conf.json", "tauri.release.conf.json") {
  $config = Get-Content (Join-Path $root "src-tauri\$name") -Raw | ConvertFrom-Json
  if ($config.PSObject.Properties["version"] -and $config.version -cne $version) {
    throw "src-tauri\$name says $($config.version), Cargo.toml says $version"
  }
}
Write-Host "=== Upscayl-Next $version"

# Packages for users are built with the release profile of Cargo.toml only.
foreach ($name in "LTO", "INCREMENTAL", "STRIP") {
  Remove-Item "Env:CARGO_PROFILE_RELEASE_$name" -ErrorAction SilentlyContinue
}

Push-Location $root
try {
  $tauri = Join-Path $root "target\tools\bin\cargo-tauri.exe"
  if (-not (Test-Path $tauri) -or (& $tauri --version) -ne "tauri-cli $tauriVersion") {
    Invoke-Checked cargo @("install", "tauri-cli", "--version", $tauriVersion, "--locked",
      "--root", (Join-Path $root "target\tools"), "--force")
  }

  if (-not $SkipPage) {
    Write-Host "=== page"
    Invoke-Checked node @("node_modules\typescript\bin\tsc")
    Invoke-Checked node @("scripts\validate-schema.js")
    # A build over the cache of an earlier one has been seen to hang.
    if (Test-Path "renderer\.next") { Remove-Item -LiteralPath (Join-Path $root "renderer\.next") -Recurse -Force }
    Invoke-Checked node @("node_modules\next\dist\bin\next", "build", "renderer")
  }
  if (-not (Test-Path "renderer\out\index.html")) { throw "renderer\out is missing" }

  Write-Host "=== stage"
  if (Test-Path $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
  $resources = Join-Path $stage "resources"
  foreach ($folder in "bin", "models", "native") {
    [void](New-Item -ItemType Directory -Force (Join-Path $resources $folder))
  }
  function Add-File($source, $name) {
    $target = Join-Path $resources $name
    [void](New-Item -ItemType Directory -Force (Split-Path -Parent $target))
    Copy-Item -LiteralPath (Join-Path $root $source) -Destination $target
  }
  # vcomp140d.dll of version 2 is the debug runtime; nothing loads it.
  foreach ($name in "upscayl-bin.exe", "vcomp140.dll") {
    Add-File "resources\win\bin\$name" "bin\$name"
  }
  foreach ($file in Get-ChildItem "resources\models" -File) {
    Add-File "resources\models\$($file.Name)" "models\$($file.Name)"
  }
  # Our own models, and the old video model so that it can still be chosen.
  $own = @(Get-ChildItem "models" -File | Where-Object { $_.Name -like "orca-sr-*" -or $_.Name -like "realesr-animevideov3-*" })
  if (-not ($own.Name -contains "orca-sr-core-x2.bin")) { throw "models\orca-sr-core-x2.bin is missing" }
  foreach ($file in $own) { Add-File "models\$($file.Name)" "models\$($file.Name)" }
  $native = Join-Path $root "native"
  foreach ($file in Get-ChildItem $native -Recurse -File -Force) {
    $name = $file.FullName.Substring($native.Length + 1)
    if ($name -match '(^|\\)(\.venv|__pycache__)(\\|$)' -or $name -like "*.pyc") { continue }
    Add-File "native\$name" "native\$name"
  }
  Add-File "LICENSE" "LICENSE"
  Add-File "Real-ESRGAN_LICENSE.txt" "Real-ESRGAN_LICENSE.txt"
  Add-File "build\THIRD_PARTY_NOTICES.txt" "THIRD_PARTY_NOTICES.txt"
  Add-File "resources\icons\128x128.png" "128x128.png"
  Add-File "resources\icons\512x512.png" "512x512.png"
  Add-File "build\legacy-electron-files.txt" "legacy-electron-files.txt"
  # Version 2 refuses a package without this file.
  [IO.File]::WriteAllText((Join-Path $resources "app.asar"), "Upscayl-Next 3 marker`r`n")

  $files = @(Get-ChildItem $stage -Recurse -File | ForEach-Object { $_.FullName.Substring($stage.Length + 1) })
  $manifest = @($files + "resources\upn-manifest.txt" + "Upscayl-Next.exe" + "uninstall.exe" | Sort-Object)
  # Setup reads the list byte by byte.
  $odd = @($manifest | Where-Object { $_ -match '[^\x20-\x7e]' })
  if ($odd) { throw "File names must be ASCII: $($odd -join ', ')" }
  [IO.File]::WriteAllText((Join-Path $resources "upn-manifest.txt"), ($manifest -join "`r`n") + "`r`n")

  Write-Host "=== build"
  $release = Join-Path $root "target\release"
  # tauri-build copies the resources here; an older copy must not linger.
  if (Test-Path "$release\resources") { Remove-Item -LiteralPath "$release\resources" -Recurse -Force }
  $bundle = Join-Path $release "bundle\nsis"
  if (Test-Path $bundle) { Remove-Item -LiteralPath $bundle -Recurse -Force }
  Invoke-Checked $tauri @("build", "--ci", "--config", (Join-Path $root "src-tauri\tauri.release.conf.json"), "--", "--locked")

  Write-Host "=== packages"
  if (Test-Path $out) { Remove-Item -LiteralPath $out -Recurse -Force }
  [void](New-Item -ItemType Directory -Force $out)
  $setupName = "Upscayl-Next-Setup-$version.exe"
  $zipName = "Upscayl-Next-Setup-$version.zip"
  $setup = Join-Path $out $setupName
  $built = @(Get-ChildItem $bundle -Filter "*-setup.exe")
  if ($built.Count -ne 1) { throw "Expected one Setup in $bundle" }
  Copy-Item -LiteralPath $built[0].FullName -Destination $setup

  # The exe at the root, no folder around it, "/" in the names: version 2 and
  # its downloader both unpack this.
  Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
  $entries = @(@{ Path = Join-Path $release "Upscayl-Next.exe"; Name = "Upscayl-Next.exe" })
  foreach ($file in Get-ChildItem $resources -Recurse -File) {
    $entries += @{ Path = $file.FullName; Name = $file.FullName.Substring($stage.Length + 1).Replace("\", "/") }
  }
  $zip = [IO.Compression.ZipFile]::Open((Join-Path $out $zipName), "Create")
  try {
    foreach ($entry in $entries) {
      [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $entry.Path, $entry.Name, "Optimal")
    }
  } finally {
    $zip.Dispose()
  }
  $listed = @($manifest | Where-Object { $_ -ne "uninstall.exe" })
  $packed = @($entries | ForEach-Object { $_.Name.Replace("/", "\") })
  $difference = @(Compare-Object $listed $packed)
  if ($difference) { throw "The ZIP and the manifest differ: $($difference.InputObject -join ', ')" }

  $hash = [Security.Cryptography.SHA512]::Create()
  $stream = [IO.File]::OpenRead($setup)
  try { $sha512 = [Convert]::ToBase64String($hash.ComputeHash($stream)) } finally { $stream.Dispose() }
  $size = (Get-Item $setup).Length
  $date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fffZ", [Globalization.CultureInfo]::InvariantCulture)
  [IO.File]::WriteAllText((Join-Path $out "latest.yml"), @"
version: $version
files:
  - url: $setupName
    sha512: $sha512
    size: $size
path: $setupName
sha512: $sha512
releaseDate: '$date'

"@.Replace("`r`n", "`n"))
  $sums = foreach ($name in $setupName, $zipName, "latest.yml") {
    "$((Get-FileHash -LiteralPath (Join-Path $out $name) -Algorithm SHA256).Hash.ToLowerInvariant())  $name"
  }
  [IO.File]::WriteAllText((Join-Path $out "SHA256SUMS.txt"), ($sums -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)

  Remove-Item -LiteralPath "$release\resources" -Recurse -Force -ErrorAction SilentlyContinue
  Get-ChildItem $out | ForEach-Object { "{0,12:N0}  {1}" -f $_.Length, $_.Name }
} finally {
  Pop-Location
}
