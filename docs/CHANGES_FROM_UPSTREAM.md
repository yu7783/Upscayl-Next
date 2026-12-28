# What is changed from upstream?

Upscayl-Next is based on upstream **Upscayl 2.15.0**. The fork uses its own
versioning and starts at **1.0.0** (current version: **3.0.0**). It is
Windows-only.

## Version 3

| Area | Change | Where |
| --- | --- | --- |
| App | Tauri and Rust instead of Electron | `src-tauri/`, `crates/upn-core` |
| Engine | Own Vulkan engine; `upscayl-bin` only for custom models it cannot run | `crates/upn-engine` |
| Video | Frames in memory instead of image files, reuse of unchanged parts, watching while processing | `crates/upn-media`, `crates/upn-core/src/video` |
| Models | Own 2x video model Orca SR Core, "Automatic" for pictures | `models/`, `training/` |
| Comfort | Live preview, time estimate | `crates/upn-core` |
| Installer | One NSIS Setup from Tauri's template | `src-tauri/nsis/` |

## Added by the fork before version 3, and kept

- Comparison of several models on one image (slider, grid, lens)
- Video upscaling with audio, subtitles, trimming, frame interpolation and resume
- Retry with smaller tiles when GPU memory runs out
- Batches with subfolders, CBZ comics and animated GIF
- FFmpeg installer with a SHA-256 check
- Right-click entry in File Explorer, opening files in the running window
- Clean transparent edges
- Optional HAT / DAT / SUPIR backend in Python
- Model catalog, job queue, recipes, blending of two images, command line

## Other changes

- Renamed to Upscayl-Next; app id `org.upscaylnext.UpscaylNext`
- Removed PostHog telemetry and the contributions toggle
- Replaced the icon library and the upstream demo media
