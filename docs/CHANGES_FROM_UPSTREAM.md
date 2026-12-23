# ✨ What's changed from upstream?

Upscayl-Next is based on upstream **Upscayl 2.15.0**. The fork uses its own
versioning and starts at **1.0.0** (current release: **2.1.2**).

Compared with the upstream tree, this release contains **more than 200 changed
files**, including Multi-Model Sequential Comparison, production Video
Upscaling, a complete Windows installer overhaul with animated pages, optional
AI backend setup and packaged license notices.

## Added

| Area | Change | Main files |
| --- | --- | --- |
| Multi-model compare | Upscale a single image with multiple models in succession and compare outputs via Slider (A/B), synchronized-zoom Grid (All), or Lens (A/B) | `electron/commands/multi-model-upscayl.ts`, `common/multi-model-helpers.ts`, `main-content/multi-model-compare-view.tsx` |
| Official video upscaling | Production CFR extraction, chunked upscaling piped to FFmpeg (`image2pipe`), odd-dimension padding, H.264/H.265/VP9 + quality/audio options, metadata probe, and synced before/after video comparison player | `electron/commands/video-upscayl.ts`, `video-info.ts`, `common/video-upscayl-helpers.ts`, `main-content/video-workspace.tsx` |
| VRAM recovery | Detect `vkAllocateMemory failed` / `vk Allocated memory failed` and retry at `512→256→128→64→32` tile sizes | `common/vulkan-memory.ts`, all upscale commands |
| Batch + double | Process a whole folder twice; batch takes priority over double (fixes #1405) | `common/resolve-upscayl-mode.ts`, `batch-upscayl.ts` |
| Model profiles | Recommended scale, tile size, TTA, compression and threads per bundled model | `common/model-profiles.ts`, `auto-optimize-toggle.tsx` |
| Thread tuning | Auto or manual `load:process:save` split (`-j`) based on CPU cores | `common/thread-count.ts`, `input-threads.tsx`, `get-arguments.ts` |
| Model compatibility | Detect NCNN `.param/.bin` plus ONNX / PyTorch extensions and label them in the UI | `common/model-compatibility.ts`, `get-models.ts` |
| Model guidance | Model picker explains bundled vs custom models, shows engine badges, optional AI backend requirements, supported formats and an empty-state guide | `select-model-dialog.tsx`, `select-custom-models-folder.tsx`, locales |
| Native HAT / DAT / SUPIR | Run transformer and diffusion upscalers in a bundled Python backend (spandrel, ONNX Runtime, official SUPIR), routed automatically by model name/extension | `native/`, `common/model-runtime.ts`, `electron/utils/spawn-upscayl.ts` |
| Structured progress | Pass number, total passes, completed and total counts for batch, multi-model, and video jobs | `electron-commands.ts`, `batch-upscayl.ts`, `video-upscayl.ts`, `progress-bar.tsx` |
| Video tab & workspace | Dedicated video workflow with FFmpeg status check, metadata preview, encoding controls, drag-and-drop, and before/after video player | `sidebar/video-tab/index.tsx`, `main-content/video-workspace.tsx`, `tabs.tsx` |
| Custom modern installer | Electron downloader in Japanese, English, Chinese and Korean, download progress with speed/ETA, SHA-256 verification, per-user install, shortcuts, uninstaller and optional AI backend | `installer/`, `package.json` |
| Legacy NSIS installer | Dark animated NSIS wizard (welcome, credits, options and finish pages) kept for auto-update and fallback | `build/installer.nsh`, `build/anim/`, `scripts/generate-installer-assets.ps1`, `native/setup-launcher.ps1` |
| Folder trees and comics | Batch jobs with subfolders, selected files or CBZ archives, shared by the main button and the queue | `electron/utils/run-batch.ts`, `batch-folders.ts`, `comic-archive.ts` |
| Animated GIF | GIF-to-GIF upscaling with per-frame timing, transparency and loops | `electron/commands/gif-upscayl.ts`, `electron/utils/gif-upscale.ts` |
| FFmpeg installer | Optional, pinned and SHA-256 verified download from the Video tab | `electron/commands/ffmpeg-install.ts`, `video/ffmpeg-notice.tsx` |
| Original sound and subtitles | Copies every track the container supports and keeps subtitles, chapters and tags | `common/media-streams.ts` |
| Explorer integration | Opens files in the running window, with an optional right-click entry | `electron/utils/opened-paths.ts`, `electron/commands/explorer-menu.ts` |
| Clean transparent edges | Hidden colors no longer bleed into the edges of cut-out images | `common/alpha-bleed.ts`, `electron/utils/transparent-input.ts` |
| Release manifest | Asset list, SHA-256 checksums and v2.1.2 release notes | `RELEASE_FILES.md`, `RELEASE_NOTES_v2.1.2.md` |

## Improved and fixed

- **Windows paths containing `%`** no longer crash `decodeURIComponent`; the raw path is used as a fallback.
- **Progress parsing** no longer allocates a match array for every log line (`count-occurrences.ts`).
- **Batch input validation** prevents the cryptic "both must be a file or a directory" error.
- **Batch double-upscale** uses a temporary folder and falls back to the OS temp directory.
- **Batch metadata copy** runs in chunks of 8 to avoid opening thousands of handles.
- **Double upscale progress** now reports the overall two-pass progress instead of restarting at 100%.
- **Image input validation** checks the input file, output folder and Windows path length.
- **Video pipeline reliability** normalizes VFR inputs to CFR, chunks frames to cap temp disk usage, pads odd dimensions for `yuv420p`, verifies exit codes, and cleans up temp folders on stop/failure/exit.
- **Stop handling** cleanly terminates child processes and resets UI progress immediately across all pipelines.
- **Auto-update** now opens fork release notes under `yu7783/Upscayl-Next`.
- **Custom model folder** accepts NCNN, ONNX and PyTorch checkpoint extensions.

## UI and UX

- Rebranded the UI from Upscayl to Upscayl-Next (header, footer, logo, version badge and locales).
- Header and footer links point to the fork repository.
- Added Multi-Model Compare mode with Slider (A/B), synchronized-zoom Grid (All), and Lens (A/B) comparison views.
- Promoted Video Upscaling to a full official workspace with preview, metadata cards, encoding controls, and synced before/after playback.
- Reworked the progress overlay with batch/pass/model/video-stage progress, elapsed time and ETA.
- Added Auto-optimize settings and thread-split controls.
- Replaced `lucide-react` icons with a bundled icon set.
- Replaced upstream model-comparison images with `original-placeholder.svg`.
- Removed PostHog telemetry and the contributions toggle.

## Build and release

- `name`: `upscayl` → `upscayl-next`
- `productName`: `Upscayl` → `Upscayl-Next`
- `appId`: `org.upscayl.Upscayl` → `org.upscaylnext.UpscaylNext`
- `publisherName`: `Upscayl Team` → `Upscayl-Next Team`
- Versioning starts at `1.0.0` instead of upstream `2.15.0`.
- Artifacts are named `Upscayl-Next-Setup-<version>.exe` / `.zip` (currently `2.1.2`).
- GitHub publish target is `yu7783/Upscayl-Next`.
- Installer shortcuts, run-after-finish, custom sidebar/header and animated welcome page.
- macOS config uses PNG icons instead of `.icns`.
- Added `npm test` (`tsc && node --test "tests/*.test.cjs"`).

## Removed

- Upstream demo media: `1080p_banner.jpg`, `1080p_explainer.jpg`, `download.jpg`,
  `screen1.png`, `to_upscale.jpeg`, `ups/to_upscale.jpeg`, `upscayl.mp4`.
- Upstream model-comparison WebP images.
- Sample images `scripts/baboon.png` and `scripts/baboon_upscaled.png`.
- PostHog integration and the "Enable contributions" toggle.
- macOS `.icns` icons.

## Tests and docs

- Added tests for model compatibility, model profiles, thread/performance helpers,
  mode resolution and Vulkan memory handling.
- Rewrote the README for the Windows-only fork.
- Updated `scripts/test.py` to generate a synthetic test image instead of using bundled photos.
- Removed the deleted macOS screenshot reference from the troubleshooting docs.
- Added installer artwork generation and Windows build/release instructions.

## Native HAT / DAT / SUPIR support

Transformer and diffusion upscalers cannot run in the NCNN Vulkan binary, so the
fork ships a small Python worker in `native/` that speaks the same command-line
interface as `upscayl-bin`:

| Family | Checkpoints | Engine |
| --- | --- | --- |
| HAT (Hybrid Attention Transformer) | `*.pth`, `*.safetensors` | [spandrel](https://github.com/chaiNNer-org/spandrel) |
| DAT / DAT2 (Dual Aggregation Transformer) | `*.pth`, `*.safetensors` | spandrel |
| SUPIR (Super-Scale Image Restoration) | `SUPIR-v0Q.ckpt`, `SUPIR-v0F.ckpt` | official SUPIR pipeline + SDXL |
| Any other SR model | `*.onnx` | ONNX Runtime |

Routing is automatic: `.param`/`.bin` pairs keep using the bundled Vulkan binary,
while `.pth`/`.pt`/`.ckpt`/`.safetensors`/`.onnx` files and HAT/DAT/SUPIR model
names run in the native worker. Tiling (`-t`), TTA (`-x`), custom width (`-w`),
compression (`-c`) and the output format are all supported for native models.

### Enable the native backend

The Windows installer offers an **optional AI backend** checkbox on its options
page. When selected, setup runs automatically during installation. If you skip
it, open **Start Menu → Upscayl-Next – Set up AI backend** at any time; the
launcher asks for administrator permission and runs the same setup script.

For source builds you can still run it manually:

```powershell
cd upscayl
npm run native:setup
```

This creates `native/.venv` with Python 3.10/3.11 and installs PyTorch, spandrel
and ONNX Runtime. Packaged builds copy `native/` into the app resources; point
`UPSCAYL_PYTHON` at a compatible interpreter if you prefer an existing venv.

### Using the models

1. Download HAT/DAT/SUPIR weights into a folder of their own.
2. In Upscayl-Next open **Settings → Custom models folder** and select it.
3. Pick the model in the model selector. The badge shows the engine
   (`HAT`, `DAT / DAT2`, `SUPIR`, `ONNX`, `PyTorch`).

SUPIR additionally needs a clone of
[Fanghua-Yu/SUPIR](https://github.com/Fanghua-Yu/SUPIR) and an SDXL base
checkpoint; set `UPSCAYL_SUPIR_REPO` and `UPSCAYL_SUPIR_SDXL_CKPT`, or edit the
repository's `options/SUPIR_v0.yaml`. SUPIR is diffusion-based and requires CUDA,
so expect minutes rather than seconds per image. See
[`native/README.md`](../native/README.md) for every environment variable and for
troubleshooting.

## Not changed

- The bundled NCNN models and the core upscaling quality.
- Existing upstream workflows such as single image, batch and double upscale.
