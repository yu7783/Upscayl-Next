# Upscayl-Next v2.1.2 Release Manifest

This file lists every artifact and source file required for the GitHub `v2.1.2`
release. App artifacts are generated into `dist/`; the custom installer is
generated into `installer/dist/`.

## GitHub Release assets

| File | Purpose |
| --- | --- |
| `Upscayl-Next-Installer-2.1.2.exe` | Custom modern Electron downloader (recommended) |
| `Upscayl-Next-Setup-2.1.2.exe` | Legacy NSIS installer / auto-update fallback |
| `Upscayl-Next-Setup-2.1.2.exe.blockmap` | Electron auto-update block map |
| `Upscayl-Next-Setup-2.1.2.zip` | Portable ZIP package downloaded by the custom installer |
| `latest.yml` | electron-updater feed metadata |
| `SHA256SUMS.txt` | Checksums for the assets above |

## Source files required to reproduce the build

### Root configuration
- `package.json`
- `package-lock.json`
- `tsconfig.json`
- `next.config.js`
- `postcss.config.js`
- `tailwind.config.js`
- `components.json`
- `notarize.js`

### Electron main process
- `electron/index.ts`
- `electron/main-window.ts`
- `electron/preload.ts`
- `electron/commands/batch-upscayl.ts`
- `electron/commands/double-upscayl.ts`
- `electron/commands/image-upscayl.ts`
- `electron/commands/multi-model-upscayl.ts`
- `electron/commands/video-upscayl.ts`
- `electron/commands/video-info.ts`
- `electron/commands/stop.ts`
- `electron/commands/select-file.ts`
- `electron/commands/select-folder.ts`
- `electron/commands/select-video.ts`
- `electron/commands/paste-image.ts`
- `electron/commands/open-folder.ts`
- `electron/commands/get-models-list.ts`
- `electron/commands/custom-models-select.ts`
- `electron/commands/auto-update.ts`
- `electron/types/`
- `electron/utils/`

### Shared logic
- `common/`
- `tests/`

### Native HAT/DAT/SUPIR backend
- `native/upscayl_native/`
- `native/requirements.txt`
- `native/setup.ps1`
- `native/setup-launcher.ps1`
- `native/setup.sh`
- `native/make_test_checkpoint.py`
- `native/README.md`

### Renderer (Next.js UI)
- `renderer/`

### Installer assets and scripts
- `build/icon.png`
- `build/installer.nsh`
- `build/upn-files.nsh`
- `build/after-pack.js` (writes `build/uninstall-files.nsh`)
- `build/THIRD_PARTY_NOTICES.txt`
- `build/anim/welcome.avi`
- `build/anim/credits.avi`
- `build/anim/options.avi`
- `build/anim/finish.avi`
- `build/anim/banner.avi` (legacy fallback)
- `build/anim/installerHeader.bmp`
- `build/anim/installerSidebar.bmp`
- `scripts/generate-installer-assets.ps1`
- `scripts/test-setup.ps1` (Setup.exe test, runs in the workflow)
- `scripts/validate-schema.js`
- `scripts/generate-schema.js`

### Custom modern downloader (installer/)
- `installer/package.json`
- `installer/package-lock.json`
- `installer/main.js`
- `installer/install-files.js`
- `installer/preload.js`
- `installer/renderer/index.html`
- `installer/renderer/styles.css`
- `installer/renderer/app.js`
- `installer/assets/icon.png`
- `installer/assets/hero.svg`
- `installer/renderer/i18n.js`
- `installer/README.md`

### Runtime binaries and models
- `resources/win/bin/upscayl-bin.exe`
- `resources/win/bin/vcomp140.dll`
- `resources/win/bin/vcomp140d.dll`
- `models/`
- `resources/icons/`

### Documentation and licenses
- `README.md`
- `LICENSE`
- `Real-ESRGAN_LICENSE.txt`
- `COMPARISONS.MD`
- `RELEASE_FILES.md`
- `RELEASE_NOTES_v1.0.0.md`
- `RELEASE_NOTES_v1.1.0.md`
- `RELEASE_NOTES_v1.2.0.md`
- `RELEASE_NOTES_v1.2.1.md`
- `RELEASE_NOTES_v1.2.2.md`
- `RELEASE_NOTES_v1.2.3.md`
- `RELEASE_NOTES_v1.2.4.md`
- `RELEASE_NOTES_v1.2.5.md`
- `RELEASE_NOTES_v1.2.6.md`
- `RELEASE_NOTES_v1.3.0.md`
- `RELEASE_NOTES_v1.3.1.md`
- `RELEASE_NOTES_v2.0.1.md`
- `RELEASE_NOTES_v2.0.2.md`
- `RELEASE_NOTES_v2.0.3.md`
- `RELEASE_NOTES_v2.1.0.md`
- `RELEASE_NOTES_v2.1.1.md`
- `RELEASE_NOTES_v2.1.2.md`

## Build and verification

```powershell
# 1. Run tests
npm test

# 2. Build the app package and legacy NSIS installer
npm run dist:win

# 3. Build the custom modern downloader
npm run installer-app

# 4. Verify checksums
Get-Content dist/SHA256SUMS.txt
Get-FileHash dist/Upscayl-Next-Setup-2.1.2.exe -Algorithm SHA256
Get-FileHash installer/dist/Upscayl-Next-Installer-2.1.2.exe -Algorithm SHA256
```

## Release steps

1. Set the version in `package.json`, `package-lock.json`, `installer/package.json`
   and `installer/package-lock.json`.
2. Run `npm test` and `npm run build`, and update `README.md` and the release notes.
3. Run the workflow **Build for Windows** on the release branch. The tag is
   `v<version>` from `package.json` (another tag is refused). It tests, builds, installs,
   updates and removes the result on the runner (`scripts/test-setup.ps1`) and
   writes `SHA256SUMS.txt`; a second job creates a **draft** release from
   `RELEASE_NOTES_<tag>.md` if there is none, and uploads the assets. Assets of a
   published release are only replaced with `replace_published`. A draft stays
   invisible to the updater and the downloader.
4. Check the assets, then publish the draft.
