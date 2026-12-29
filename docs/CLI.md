# Upscayl-Next CLI

Upscayl-Next includes a command-line interface for automation, scripting, and headless batch pipelines.

## Running the CLI

The command line is part of the app. `--version` prints the version and
`(Orion)`.

```bash
Upscayl-Next.exe --cli image -i photo.jpg -o ./out -m high-fidelity-4x -s 4
```

From the repository, the same commands are a program of their own:

```bash
cargo run --release -p upn-cli -- --help
```

It is called `upscayl-next-cli`; the examples below write `upscayl-next`.

On Windows the app is not a console program, so a shell does not wait for it on
its own:

- cmd: at the prompt use `start /wait "" Upscayl-Next.exe --cli ...`. Batch
  files wait anyway.
- PowerShell: pipe the output, for example `... | Out-Host` or
  `... | Out-File log.txt`. That waits and sets `$LASTEXITCODE`. A plain
  `> log.txt` leaves the file empty.

Ctrl+C stops the run, ends the programs it started and removes half written
files.

Every option that takes a value needs one, and numbers out of range are errors
(exit code 2). Write a value that starts with `-` as `--option=value`.

Exit codes: 0 done, 1 the run failed or was stopped, 2 wrong usage.

Tools are searched in `PATH` by absolute folder only, never in the current
folder. `UPSCAYL_BIN`, `UPSCAYL_PYTHON`, `FFMPEG_PATH` and `FFPROBE_PATH`
override the search. upscayl-bin is only needed for models that the built-in
engine cannot run.

## Models

`-m` takes the id of a bundled or downloaded model (default
`upscayl-standard-4x`). Our own 2x video model is `orca-sr-core-x2`; give
`-s 2` with it, because the default scale is 4. `models` lists the bundled
picture models and the catalog.

With `-m orca-sr-auto-x2`, `image`, `batch` and `compare` look at each picture
and print the bundled model they take as `Automatic model: X`.

`--effort low|medium|high|xhigh` says how much that automatic choice may do, for
pictures and videos. It is only accepted with `orca-sr-auto-x2`; with another
model or with `blend` it is wrong usage (exit code 2). A level that does not
exist is wrong usage too.

| Level | Pictures | Videos |
| --- | --- | --- |
| `low` | always `upscayl-lite-4x` | the general model |
| `medium` (default) | one model chosen by the content | the general model |
| `high` | a recipe chosen for each picture (below) | drawn scenes: the general model mixed with `realesr-animevideov3-x2` (a quarter); other scenes: the general model, colours brought closer to the input |
| `xhigh` | photos as `high`; drawings and text get more work | as `high`, and each frame is also upscaled mirrored and the two results averaged |

The picture recipes of `high` and `xhigh` start from the model that `medium`
takes. "TTA" averages over the eight turned and mirrored inputs.

| Content | `high` | `xhigh` |
| --- | --- | --- |
| photos | `upscayl-standard-4x` | the same as `high` |
| drawings | half `digital-art-4x`, half `upscayl-standard-4x` | the same, `digital-art-4x` with TTA |
| text | half `upscayl-lite-4x`, half `upscayl-standard-4x` | 40% `upscayl-lite-4x` with TTA, 40% `upscayl-standard-4x`, 20% `digital-art-4x` |

All of these, photos too, then get half of their difference in colour and
brightness to the input back (blurred for pictures, not blurred for video
frames). Drawn video scenes do not, because the noise of the compression would
come back with it. Videos that only the external upscaler programs can run get
neither mixture nor this correction.

`high` and `xhigh` name the results of `image`, `compare` and `video` after the
level (`..._orca-sr-auto-x2-high.png`), so that the levels do not take each
other's files for their own. `batch` names results after the input only: another
level (or model) into the same folder keeps the old results, so add
`--overwrite` or give another `-o`. For one picture the models of the mixture are printed
(`Automatic model: A + B`); for a folder or a CBZ file each picture is judged on
its own. A GIF that stays a GIF is upscaled as `medium`.

```bash
upscayl-next batch -i ./photos -o ./out -m orca-sr-auto-x2 --effort high
upscayl-next video -i clip.mp4 -o ./out -m orca-sr-auto-x2 -s 2 --effort xhigh
```

## Commands

### 1. Single Image (`image`)
```bash
upscayl-next image -i photo.jpg -o ./out -m high-fidelity-4x -s 4 -f webp -c 10
```

### 2. Batch Folder (`batch`)
```bash
upscayl-next batch -i ./photos -o ./upscaled -m upscayl-standard-4x -s 2 -j 2:2:4
# Include subfolders and keep their structure
upscayl-next batch -i ./photos -o ./upscaled --recursive
# Upscale the pages of a comic
upscayl-next batch -i "volume 1.cbz" -o ./upscaled -f jpg
```
CBZ files in the folder are processed as well. For comics with a lot of screentone,
try `-m remacri-4x` (non-commercial use only).

### 3. Multi-Model Comparison (`compare`)
```bash
upscayl-next compare -i art.png -o ./compare --models upscayl-standard-4x,digital-art-4x,ultrasharp-4x
```

### 4. Video Upscaling (`video`)
The command line encodes in software and cannot resume.
Supports trim ranges (`--start`, `--end`) and FPS interpolation (`--fps-mult 2|4`):
```bash
upscayl-next video -i clip.mp4 -o ./out -m orca-sr-core-x2 -s 2 --codec h265 --fps-mult 2 --start 0:05 --end 0:15
```

Audio, subtitles and chapters are preserved. Animated GIFs are saved as GIFs unless
you pass `--container`. The CLI uses FFmpeg from `PATH` or the copy installed by the app.
```bash
upscayl-next video -i animation.gif -o ./out
```

### 5. Image Blending (`blend`)
Blend two images pixel-accurately (e.g. Original + AI output or Model A + Model B):
```bash
upscayl-next blend --a original.jpg --b upscaled.png -o ./out --alpha 75 -f png
```

### 6. Model Catalog (`models`)
```bash
upscayl-next models --search anime
```

## Existing files and extra passes

- `image`, `batch` and `compare` skip results that already exist. Add
  `--overwrite` to create them again.
- `image`, `batch`, `compare` and `blend` remember which source each result came from. A
  different source with the same name is saved as `name (1).ext` instead of
  being skipped.
- Results appear under their final name only after every step succeeded. A
  failed or interrupted run does not leave a file that a later run would skip.
- `batch` refuses an output folder that is also a source folder. Images whose
  results would share one file name (`a.jpg` and `A.png`, for example) get
  different names.
- `--double --width` resizes to the width in the second pass only.
- `video` fails instead of encoding when a frame could not be upscaled.
- `--double` (two passes) and `--face-restore` work with `image`, `batch` and
  `compare`. `video` and `blend` reject both options with exit code 2.
- `--face-restore` needs GFPGAN from the optional Python backend. See
  [native/README.md](../native/README.md).
