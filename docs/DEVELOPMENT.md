# 🛠 Development

## Requirements

- Node.js 22.12.0 or newer (the repository pins this version through Volta)
- npm
- Windows for building the NSIS installer
- FFmpeg for generating the installer animation

## Running from source

```sh
git clone https://github.com/yu7783/Upscayl-Next.git
cd Upscayl-Next

npm install
npm run start
```

`npm run start` compiles the TypeScript sources and launches Electron.

## Tests

```sh
npm test
```

This runs `tsc` and the Node.js test suite in `tests/`.

## Engine of version 3 (in development)

`crates/upn-engine` is the Vulkan engine that will replace upscayl-bin, and
`crates/upn-bench` measures a PC with both engines. The plan is in
[V3_PLAN.md](V3_PLAN.md) (Japanese). The app does not use them yet.
`upn-bench` ends at the first failure of the GPU (driver reset, timeout, Vulkan
error, crash of upscayl-bin) and notes the place under `stopped` in its result
file. After a freeze, `running` in that file names what was being measured.

```sh
cargo test --release               # needs a Vulkan driver, e.g. mesa-vulkan-drivers
cargo run --release -p upn-bench   # add --quick to only test the program
scripts/package-bench.sh           # Windows ZIP, built on Linux
```

After changing a shader, run `crates/upn-engine/shaders/compile.sh` (needs
`glslang-tools` and `spirv-tools`) and commit the result.

## Building the Windows installer

The `predist:win` hook regenerates the animated installer artwork before the
build, so a normal build is enough:

```sh
npm run dist:win
```

You can also refresh the artwork on its own (requires ffmpeg on PATH):

```powershell
npm run installer-assets
```

Outputs:

- `dist/Upscayl-Next-Setup-2.1.2.exe` (legacy NSIS installer / auto-update)
- `dist/Upscayl-Next-Setup-2.1.2.exe.blockmap`
- `dist/Upscayl-Next-Setup-2.1.2.zip` (portable app package used by the downloader)
- `dist/latest.yml`

Build the custom modern downloader (Electron app in `installer/`):

```powershell
npm run installer-app
```

Output:

- `installer/dist/Upscayl-Next-Installer-2.1.2.exe`

The custom installer downloads the portable ZIP from the latest GitHub release,
verifies `SHA256SUMS.txt`, extracts the app, creates shortcuts, registers an
uninstaller and optionally runs `resources/native/setup.ps1`.

Generate or verify checksums with:

```powershell
Get-FileHash dist\Upscayl-Next-Setup-2.1.2.exe -Algorithm SHA256
Get-FileHash installer\dist\Upscayl-Next-Installer-2.1.2.exe -Algorithm SHA256
```

The Windows workflow runs `scripts/test-setup.ps1` on the built Setup.exe: an update from
2.1.1 with foreign files in the folder, a start, a locked file, uninstalling and fresh
installations. It installs for all users and therefore only runs on a GitHub-hosted runner.

## Installer artwork and pages

The modern downloader in `installer/` is the primary installer. It uses a
frameless dark window, animated background orbs, a step rail, a download
progress ring with speed/ETA, install log and an animated completion screen.

The legacy `build/installer.nsh` remains for the NSIS fallback and is loaded
through the `nsis.include` option in `package.json`. It uses four dark animated
pages:

`build/installer.nsh` is loaded through the `nsis.include` option in
`package.json`. It replaces the default wizard with four dark animated pages:

| Page | Animation | Purpose |
| --- | --- | --- |
| Welcome | `build/anim/welcome.avi` | Product intro and Vulkan/GPU notice |
| License & credits | `build/anim/credits.avi` | AGPL-3.0 notice, upstream and model credits, acceptance checkbox |
| Options | `build/anim/options.avi` | Optional HAT/DAT/SUPIR Python backend |
| Finish | `build/anim/finish.avi` | Completion message and launch checkbox |

The pages also create a Start Menu shortcut named
**Upscayl-Next – Set up AI backend**, which runs
`native/setup-launcher.ps1`. The optional backend is installed as the normal
user, in its own window after setup (never in silent installs), or later from
that shortcut. Under Program Files its environment is created in
`%LOCALAPPDATA%\Upscayl-Next\native\.venv`.

Setup only installs into a new or empty folder or over an earlier installation
(exe and uninstaller present); otherwise it appends `\Upscayl-Next`. The
uninstaller removes only the files listed at build time by
`build/after-pack.js` (`build/upn-files.nsh` has the logic), so a build with
`--prepackaged` needs the `build/uninstall-files.nsh` of the same package.

All artwork is generated from `build/icon.png`; no third-party photos, icons,
music or video clips are embedded. The script also writes the static
`installerHeader.bmp` and `installerSidebar.bmp` and converts the BMP frame
sequences to raw AVI with ffmpeg:

```powershell
pwsh -NoProfile -File scripts/generate-installer-assets.ps1
```

If ffmpeg is unavailable the script keeps existing AVI files and falls back to
the legacy `banner.avi` for all animated pages.

## Publishing

Maintainers can publish the Windows build with a GitHub token:

```powershell
$env:GH_TOKEN = "your_token"
npm run publish-win-app
```
