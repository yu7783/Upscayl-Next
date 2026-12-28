# Upscayl-Next 3.0.0 release files

How a release is built and what it holds. `scripts/package-windows.ps1` makes
everything from one staged folder (`target/stage`); the output is in
`target/package`.

## GitHub release assets

These four, with exactly these names. Version 2 builds their addresses from them.

| File | Purpose |
| --- | --- |
| `Upscayl-Next-Setup-3.0.0.exe` | NSIS Setup, per machine; also used by the updater of Setup installs |
| `Upscayl-Next-Setup-3.0.0.zip` | The same files without Setup; used by folder installs of version 2 and by hand |
| `latest.yml` | Version and SHA-512 of Setup, read by the update check |
| `SHA256SUMS.txt` | SHA-256 of the three files above |

Do not add a second ZIP: the downloader of version 2 takes a ZIP from the
latest release. There is no 3.0 downloader and no blockmap.

## In the package

| Path | Content |
| --- | --- |
| `Upscayl-Next.exe` | The app and its command line (`--cli`) |
| `resources\bin` | `upscayl-bin.exe`, `vcomp140.dll` |
| `resources\models` | The bundled models, `orca-sr-core-x2`, `orca-sr-x2.family.json`, `realesr-animevideov3-*` |
| `resources\native` | The optional Python backend |
| `resources\LICENSE`, `Real-ESRGAN_LICENSE.txt`, `THIRD_PARTY_NOTICES.txt` | Licenses |
| `resources\128x128.png`, `512x512.png` | Icons |
| `resources\legacy-electron-files.txt` | Files of version 2 that may be removed |
| `resources\upn-manifest.txt` | Every file of this version |
| `resources\app.asar` | A small text file. Version 2 refuses a package without it. Keep it |

Setup also writes `uninstall.exe`.

## Build and release

```powershell
npm ci
npm test
pwsh -File scripts/package-windows.ps1
```

1. Set the same version in `Cargo.toml` (`[workspace.package]`), `package.json`
   and `package-lock.json`, then run `cargo update --workspace` so that
   `Cargo.lock` follows. The packaging script stops if they differ.
2. Refresh the licenses when dependencies changed:
   `node scripts/list-licenses.cjs` (`--check` only compares).
3. Write `RELEASE_NOTES_v<version>.md` and update the READMEs.
4. Push the tag `v<version>`. The workflow **Build for Windows** tests, builds,
   runs `scripts/test-nsis.ps1`, `scripts/test-update.cjs` and
   `scripts/test-setup.ps1`, and creates a **draft** release with the four
   assets. Run by hand on a branch, it tests and keeps the files as an artifact
   only.
5. Check the draft, then publish it.

A version with a suffix (`3.0.0-beta.1`) becomes a pre-release. Version 2 does
not see pre-releases.
