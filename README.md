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

[▶ Watch the full film with sound (75 s)](https://yu7783.github.io/Upscayl-Next/#video) · [Website](https://yu7783.github.io/Upscayl-Next/) · [Release notes](RELEASE_NOTES_v2.1.0.md) · [Report an issue](https://github.com/yu7783/Upscayl-Next/issues)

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
- A **Vulkan-compatible GPU** (most integrated GPUs are not supported)
- **FFmpeg** for videos and GIFs (you can install it from within the app)
- At least 2 GB of free disk space for the app and bundled models
- **Python 3.10 or 3.11** (optional), only if you want to use native HAT/DAT/SUPIR
  models; the bundled NCNN models do not need Python

### Windows installer

The recommended download is the custom **modern downloader**:

1. Open the [latest release](https://github.com/yu7783/Upscayl-Next/releases/latest).
2. Download **`Upscayl-Next-Installer-2.1.0.exe`**.
3. Run it. The installer checks GitHub for the latest portable
   package, verifies its SHA-256 checksum and installs it per-user.
4. Choose the installation folder and shortcuts. You can optionally install the
   HAT/DAT/SUPIR AI backend during setup.
5. Finish and launch **Upscayl-Next** from the Start Menu or desktop shortcut.

The older NSIS installer (`Upscayl-Next-Setup-2.1.0.exe`) is still published for
auto-update and as a fallback, but new users should use the custom downloader.

> [!NOTE]
> The installer is **not code-signed**, so Windows SmartScreen may show a warning.
> Click **More Info → Run Anyway** to continue. The custom downloader needs an
> internet connection to fetch the latest package.

### Portable ZIP

1. Download **`Upscayl-Next-Setup-2.1.0.zip`** from the same release.
2. Extract the archive to a folder of your choice.
3. Run `Upscayl-Next.exe`.

### Upgrading or reinstalling

Starting with v2.0.3, the app checks for new versions at startup and can update itself.
If you have v2.0.2 or older, run the new installer over the existing installation.
Your settings and custom models are kept. If an image has already been upscaled, enable
**Overwrite previous upscale** to process it again.

### Check the download

The files are not code-signed. You can compare their SHA-256 with the list below and
open the scan reports from dozens of antivirus engines:

| File | SHA-256 | Scan |
| --- | --- | --- |
| `Upscayl-Next-Installer-2.1.0.exe` | `25d307ddeae2141d0600b315f418c7e12f5dca96b746be19b8310662e51a5963` | [VirusTotal](https://www.virustotal.com/gui/file/25d307ddeae2141d0600b315f418c7e12f5dca96b746be19b8310662e51a5963) |
| `Upscayl-Next-Setup-2.1.0.exe` | `4037df7c4291e3d98ad70cca03419c477a931db52293cdb73aa56f3335eb39e0` | [VirusTotal](https://www.virustotal.com/gui/file/4037df7c4291e3d98ad70cca03419c477a931db52293cdb73aa56f3335eb39e0) |
| `Upscayl-Next-Setup-2.1.0.zip` | `330c05a05c3022f49125a5f7939bede96f5fbc6e0ceca7f6bf1a53c2228e01ea` | [VirusTotal](https://www.virustotal.com/gui/file/330c05a05c3022f49125a5f7939bede96f5fbc6e0ceca7f6bf1a53c2228e01ea) |

## Quick start

1. Select a model. The bundled models cover photos, digital art, text and
   low-end GPUs.
2. Choose an image, a folder (batch mode) or a CBZ comic.
3. Select the output folder and scale.
4. Click **Upscale 🚀**.

### Multi-model comparison

1. Enable **Compare Multiple Models** at the top of the Image tab.
2. Select an input image and choose 2 or more models (bundled or custom) in Step 2.
3. Click **Compare N Models 🚀** to generate each model's result sequentially.
4. Inspect results using **Slider (A/B)**, **Grid (All)** with synchronized zoom, or **Lens (A/B)**.

### Video upscaling

1. Switch to the **Video** tab, or drop a video or GIF into the window.
2. If FFmpeg is missing, click **Install FFmpeg**. You can also use your own copy: put `ffmpeg` and `ffprobe` in `PATH`, or set `UPSCAYL_FFMPEG_PATH` and `UPSCAYL_FFPROBE_PATH`.
3. Choose the model, scale, output folder, format/codec (`MP4 H.264`, `MP4 H.265`, `MKV`, or `WebM VP9`), quality preset, and audio option.
4. Start the upscale. Frames are extracted at constant frame rate, upscaled in bounded chunks, and streamed directly to FFmpeg, then opened in the synchronized before/after comparison player.

## Troubleshooting

| Problem | Fix |
| --- | --- |
| `vkAllocateMemory failed -2` | The automatic tile fallback already ran. Close other GPU apps, update the driver, lower the scale, or use a lighter model. |
| `FFmpeg was not found` | Click **Install FFmpeg** in the Video tab, or add the `bin` folder of your own copy to `PATH`. `ffprobe` is needed too. |
| `No frames were extracted` | Check that the video is readable and that FFmpeg supports its codec. |
| `Invalid GPU` | Set the correct **GPU ID**, disable switchable graphics, or select your discrete GPU. |
| SmartScreen warning | Expected for an unsigned build. Click **More Info → Run Anyway**. |

## Documentation

- [What's different from Upscayl](docs/CHANGES_FROM_UPSTREAM.md)
- [HAT / DAT / SUPIR backend](native/README.md)
- [Command line](docs/CLI.md)
- [Building from source and releasing](docs/DEVELOPMENT.md)
- [Additional custom models](https://github.com/upscayl/custom-models)
- [Upstream Upscayl documentation](https://docs.upscayl.org/)

## FAQ

- **Does this fork work on Linux or macOS?**
  - Releases are currently Windows-only. The source may build on other platforms,
    but only Windows installers are published here. Use upstream Upscayl for
    Linux and macOS.
- **Do I need a GPU?**
  - Yes. The NCNN Vulkan backend needs a Vulkan-compatible GPU. Most integrated
    GPUs will be too slow or unsupported.
- **Why does the installer show a SmartScreen warning?**
  - The build is not code-signed. This is expected.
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
Nayam Amarshe and TGS963. The NCNN backend is
[upscayl/upscayl-ncnn](https://github.com/upscayl/upscayl-ncnn).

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

