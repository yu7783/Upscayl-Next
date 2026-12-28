# Development

## Requirements

- Windows 10 or 11 to build and run the app
- Node.js 22.12.0 or newer, npm
- Rust, the version in `rust-toolchain.toml` (installed by rustup), with the
  MSVC build tools
- A Vulkan driver for the engine tests
- FFmpeg for the video tests

## Layout

| Folder | Content |
| --- | --- |
| `renderer/` | The React page (static export of Next.js); `renderer/lib/bridge.ts` connects it to Tauri |
| `src-tauri/` | Window, dialogs, events, `--cli`, Setup template |
| `crates/upn-core` | Everything the app does; knows no window |
| `crates/upn-cli` | The command line on top of `upn-core` |
| `crates/upn-media` | Frames between FFmpeg processes and the engine |
| `crates/upn-engine` | Vulkan inference |
| `crates/upn-bench` | Speed measurement |
| `common/` | Code and types of the page; `electron-commands.ts` holds the channel names (the name is from version 2) |
| `models/`, `resources/` | Models and files that are packaged |
| `native/` | Optional Python backend |
| `training/` | Training of Orca SR ([training/README.md](../training/README.md)) |

How the parts fit together: [V3_ARCHITECTURE.md](V3_ARCHITECTURE.md).

## Build and run

```powershell
npm ci
npm run build                                   # TypeScript, schema check, page (renderer/out)
cargo run --release -p upscayl-next-shell       # the app
cargo run --release -p upn-cli -- --help        # the command line alone
```

`UPN_DATA_DIR` moves the data folder (default `%APPDATA%\Upscayl-Next`), so
that a development copy does not touch your real settings. `UPN_RESOURCES`
moves the resource folder.

## Tests

```powershell
npm test                                        # tsc and tests/*.test.cjs
cargo fmt --check
cargo clippy --release --workspace --all-targets -- -D warnings
cargo test --release --workspace                # build the page first
cargo test --release -p upn-engine -- --ignored # a whole 720p frame
```

- A plain `cargo test` covers `crates/*` only; the window needs Windows and the
  built page.
- The comparison with `upscayl-bin` in the engine tests only runs on Linux.
- After changing a shader, run `crates/upn-engine/shaders/compile.sh` (needs
  `glslang-tools` and `spirv-tools`) and commit `spv/` with it.

CI (`.github/workflows/engine.yml`) runs the crates on Linux with a software
Vulkan driver, and the page and the app tests on Windows. Runners have no GPU,
so CI says nothing about speed.

## Speed

```powershell
cargo run --release -p upn-bench                # add --quick to only test the program
```

`upn-bench` ends at the first failure of the GPU and notes the place under
`stopped` in its result file. `scripts/package-bench.sh` builds the Windows ZIP
on Linux.

## Packages

```powershell
pwsh -File scripts/package-windows.ps1          # add -SkipPage to reuse renderer/out
```

It builds the Tauri CLI into `target/tools` when missing and writes Setup, ZIP,
`latest.yml` and `SHA256SUMS.txt` to `target/package`. Nothing is installed.
Setup is NSIS: `src-tauri/nsis/installer.nsi` is a changed copy of Tauri's
template, `hooks.nsh` holds the rules (safe folder, files in use, rollback,
removal of version 2 files). Re-apply the `; UPN` changes when the Tauri CLI is
upgraded.

| Script | What it tests | Where |
| --- | --- | --- |
| `scripts/test-nsis.ps1` | File logic of `hooks.nsh`, without rights or registry | Any Windows PC with `makensis` |
| `scripts/test-update.cjs <folder of 2.1.2>` | Updating copies of 2.1.2 with the built ZIP | Windows, needs the tag `v2.1.2` |
| `scripts/test-setup.ps1` | The real Setup over 2.1.1 and 2.1.2, update, uninstall, fresh installs | GitHub-hosted runner only; it installs for all users |

Licenses of the packaged crates and npm packages:
`node scripts/list-licenses.cjs`. It rewrites the lower part of
`build/THIRD_PARTY_NOTICES.txt` and stops on a license it does not know.

Releasing: [RELEASE_FILES.md](../RELEASE_FILES.md).
