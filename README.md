<div align="center">

<img src="resources/128x128.png" width="96" alt="">

# Upscayl-Next

**Make images and videos sharper and larger with AI, right on your Windows PC**

[![Latest release](https://img.shields.io/github/v/release/yu7783/Upscayl-Next?style=for-the-badge)](https://github.com/yu7783/Upscayl-Next/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/yu7783/Upscayl-Next/total.svg?style=for-the-badge)](https://github.com/yu7783/Upscayl-Next/releases)
![Windows 10 / 11](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4?style=for-the-badge)
[![AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-6f42c1?style=for-the-badge)](LICENSE)

**English** · [日本語](README.ja.md)

[<img src="docs/media/preview-en.webp" width="800" alt="Preview of the intro video. Click to play it with sound">](https://yu7783.github.io/Upscayl-Next/#video)

### [⬇️ Download for Windows](https://github.com/yu7783/Upscayl-Next/releases/latest)

[▶ Watch the full film with sound (75 s)](https://yu7783.github.io/Upscayl-Next/#video) · [Website](https://yu7783.github.io/Upscayl-Next/) · [Release notes](RELEASE_NOTES_v3.0.0.md) · [Report an issue](https://github.com/yu7783/Upscayl-Next/issues)

</div>

## See the difference

<img src="docs/media/demo-en.gif" width="800" alt="Dragging the before/after slider in the app: a small photo of a cat becomes sharp">

### Photos

![Cat photo before and after 4x upscaling](docs/media/photo-cat.jpg)

![Coffee cup before and after 4x upscaling](docs/media/photo-coffee.jpg)

### Anime and illustrations

![Anime-style illustration before and after 4x upscaling](docs/media/anime.jpg)

### Anime video

<img src="docs/media/anime-video.gif" width="640" alt="Anime-style video, 240×160 on the left and 960×640 on the right">

These are real, unedited results from the models in this app: Upscayl-Next Standard for the photos, Digital Art for the illustration and `realesr-animevideov3-x4` (free in the 📦 model catalog) for the video. The left side is the small original, enlarged without AI.

## New in 3.0 (Orion)

- **A new app and a new engine.** Tauri and Rust instead of Electron. Upscaling runs
  in our own Vulkan engine inside the app.
- **Videos without image files.** Frames go from FFmpeg to the GPU and back in memory.
- **Our own 2x video model, Orca SR Core.**
- **Live preview** of the visible part of a picture while you change settings.
- **"Automatic" for pictures**: the app looks at each file and picks bundled models.
  **Effort** (Low, Medium, High, XHigh) sets how many it runs and mixes.
  A model you pick by name is never changed.
- **Time estimate** before a job starts. It improves after a few jobs.
- **Watch while processing**: play finished parts of a video next to the source.
- **Reuse of unchanged parts** in videos.

## What it does

| | |
| --- | --- |
| 🖼 **Images** | Upscale one image or a whole folder, subfolders included, up to 16x. Transparency is preserved |
| 🎬 **Videos** | Keep the original audio and subtitles, trim clips, interpolate frames and resume interrupted jobs |
| 🎞 **GIFs and comics** | Upscale animated GIFs and CBZ comics and get the same format back |
| 🖱 **Right-click** | Send files and folders to the app straight from File Explorer |
| 🔍 **Model comparison** | Run several models on one image and compare them side by side |
| 📋 **Queue** | Line up images, folders and videos and let them run |
| 📦 **Model catalog** | Download more models in the app, each verified with SHA-256 |
| 🙂 **Faces** | Restore faces with GFPGAN (optional AI backend) |
| 🧠 **HAT / DAT / SUPIR** | Run advanced PyTorch and ONNX models (optional AI backend) |
| 💻 **Command line** | Automate your upscaling (see [docs/CLI.md](docs/CLI.md)) |

![Comparing three models in the app](docs/media/compare-en.jpg)

Everything runs on your own PC. Your images are not uploaded.

Upscayl-Next is a Windows-focused fork of [Upscayl](https://github.com/upscayl/upscayl).
See [what's different](docs/CHANGES_FROM_UPSTREAM.md). For Linux and macOS, use the
upstream [Upscayl releases](https://github.com/upscayl/upscayl/releases).

## Installation

### Requirements

- Windows 10 or 11 (x64)
- A **GPU with Vulkan**. Integrated graphics can work; large models are slow on them
- **Microsoft Edge WebView2 Runtime**. Windows 11 has it. Setup installs it if it is
  missing; with the ZIP, the app asks you to install it
- **FFmpeg 5.1 or newer** for videos and GIFs (you can install it from within the app)
- **Python 3.10 or 3.11** (optional), only for HAT/DAT/SUPIR models

### Setup (recommended)

1. Open the [latest release](https://github.com/yu7783/Upscayl-Next/releases/latest).
2. Download **`Upscayl-Next-Setup-3.0.0.exe`** and run it. It installs for all users
   and asks for administrator rights.

Version 3.0 has no separate downloader program.

### ZIP

1. Download **`Upscayl-Next-Setup-3.0.0.zip`** from the same release.
2. Extract it to a folder of your choice and run `Upscayl-Next.exe`.

A copy unpacked by hand does not update itself. It tells you about a new version
and opens the download page.

> [!NOTE]
> The files are **not code-signed**, so Windows SmartScreen may show a warning.
> Check the file against `SHA256SUMS.txt` of the release, then click
> **More Info → Run Anyway**:
> `Get-FileHash .\Upscayl-Next-Setup-3.0.0.exe -Algorithm SHA256`

### Updating

The app checks for a new version at startup. Settings, recipes and custom models
are kept.

| You have | What to do |
| --- | --- |
| Installed with `Upscayl-Next-Setup-….exe` (2.0.3 or newer), or with the downloader (2.0.3 to 2.1.1) | Update from inside the app |
| Installed with the downloader, **2.1.2** | The update inside the app **does not work** (a fault in 2.1.2). Close the app and extract the 3.0.0 ZIP over its folder, replacing files. Or uninstall it and run the 3.0.0 Setup |
| 2.0.2 or older | Run the 3.0.0 Setup |

The folder of a downloader install is normally
`%LOCALAPPDATA%\Programs\Upscayl-Next`. Videos that were interrupted in version 2
cannot be resumed; the app offers to start them again.

> [!WARNING]
> **Uninstalling some older versions deletes the whole installation folder:** v2.1.1 and
> older if installed with `Upscayl-Next-Setup-….exe`, and v2.0.0 and older in any case.
> If you keep files of your own in that folder, move them away first.

## Quick start

1. Choose an image, a folder (batch mode) or a CBZ comic.
2. Select a model, or **Automatic** and an **Effort**.
3. Select the output folder and scale.
4. Click **Upscale 🚀**.

### Multi-model comparison

1. Enable **Compare Multiple Models** at the top of the Image tab.
2. Select an input image and choose 2 or more models (bundled or custom).
3. Click **Compare N Models 🚀**.
4. Inspect results with **Slider (A/B)**, **Grid (All)** with synchronized zoom, or **Lens (A/B)**.

### Video upscaling

1. Switch to the **Video** tab, or drop a video or GIF into the window.
2. If FFmpeg is missing, click **Install FFmpeg**. You can also use your own copy: put
   `ffmpeg` and `ffprobe` in `PATH`, or set `UPSCAYL_FFMPEG_PATH` and `UPSCAYL_FFPROBE_PATH`.
3. Choose the model, scale, output folder, format (`MP4 H.264`, `MP4 H.265`, `MKV` or
   `WebM VP9`), quality and audio option.
4. Start the upscale. Afterwards a before/after player opens.

**Differential processing** decides what happens to parts that did not change:
**Off**, **Exact changes only** (the default; same result as Off) or **Ignore noise**
(faster, fine grain may be lost).

**Watch while processing** needs *Save resumable checkpoints* (on by default) and an
output of H.264 in MP4 or VP9 in WebM.

## Command line

```powershell
.\Upscayl-Next.exe --cli image -i photo.jpg -o .\out -s 4 | Out-Host
.\Upscayl-Next.exe --cli video -i clip.mp4 -o .\out -m orca-sr-core-x2 -s 2 | Out-Host
```

All commands and options are in [docs/CLI.md](docs/CLI.md).

## Building from source

Needs Node.js 22, the Rust toolchain (pinned in `rust-toolchain.toml`) and Windows.

```powershell
npm ci
npm test
pwsh -File scripts/package-windows.ps1   # Setup, ZIP, latest.yml, SHA256SUMS.txt in target/package
```

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Troubleshooting

| Problem | Fix |
| --- | --- |
| Out of GPU memory | The app already retries with smaller tiles. Close other GPU apps, lower the scale, or use a lighter model |
| The GPU stopped responding | Update the graphics driver and start the job again |
| `FFmpeg was not found` | Click **Install FFmpeg** in the Video tab, or add your own `bin` folder to `PATH`. `ffprobe` is needed too |
| `Invalid GPU` | Set the correct **GPU ID** in Settings |
| SmartScreen warning | Expected for an unsigned build. Click **More Info → Run Anyway** |

## Documentation

- [What's different from Upscayl](docs/CHANGES_FROM_UPSTREAM.md)
- [HAT / DAT / SUPIR backend](native/README.md)
- [Command line](docs/CLI.md)
- [Building from source and releasing](docs/DEVELOPMENT.md)
- [Additional custom models](https://github.com/upscayl/custom-models)
- [Upstream Upscayl documentation](https://docs.upscayl.org/)

## FAQ

- **Does this fork work on Linux or macOS?**
  - No. Releases are Windows-only. Use upstream Upscayl there.
- **Do I need a GPU?**
  - Yes, one with a Vulkan driver.
- **Can I use my own models?**
  - Yes. Put an NCNN `.param` and `.bin` pair in a folder, then select that folder
    through **Settings → Custom models**.
- **Where can I get more models?**
  - See [upscayl/custom-models](https://github.com/upscayl/custom-models).
- **How do I report a bug?**
  - Open an issue at [yu7783/Upscayl-Next/issues](https://github.com/yu7783/Upscayl-Next/issues).

## License and credits

Upscayl-Next is distributed under the **AGPL-3.0** license. See [LICENSE](LICENSE).

This project is a fork of [Upscayl](https://github.com/upscayl/upscayl) by
Nayam Amarshe and TGS963. Custom models that the built-in engine cannot run use
[upscayl/upscayl-ncnn](https://github.com/upscayl/upscayl-ncnn). Licenses of all
included parts are in [build/THIRD_PARTY_NOTICES.txt](build/THIRD_PARTY_NOTICES.txt).

Additional credits:

- Real-ESRGAN — [Xintao Wang](https://github.com/xinntao/Real-ESRGAN/)
- @JanDeDinoMan, @xanderfrangos, @Fdawgs, @keturn for code contributions
- @aaronliu0130 for community support
- Helaman for the HFA2k model (bundled as **High Fidelity**)
- Foolhardy for the Remacri model
- [Kim2091](https://upscale.wiki/wiki/User:Kim2091) for UltraSharp and Ultramix Balanced
- @NicKoehler for the logo

Media in this README: photos "Chelsea" by Stefan van der Walt and "Coffee" by
Rachel Michetti, and in the videos a rocket photo by SpaceX (all CC0, from
scikit-image) and the Hubble eXtreme Deep Field (NASA, public domain). The anime-style artwork was made
for this project.

<div align="center">

Maintained by [yu7783](https://github.com/yu7783)  
Based on Upscayl by Nayam Amarshe and TGS963  
Made with 🖱 & ⌨

</div>

