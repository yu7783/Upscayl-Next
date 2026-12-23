# Upscayl-Next CLI

Upscayl-Next includes a command-line interface for automation, scripting, and headless batch pipelines.

## Running the CLI

From the repository (after `npm run tsc` or `npm run build`):

```bash
node export/cli/upscayl-cli.js --help
# or via npm script
npm run cli -- --help
```

You can also invoke headless CLI mode through the Electron app binary by passing `--cli`:

```bash
Upscayl-Next --cli image -i photo.jpg -o ./out -m high-fidelity-4x -s 4
```

Every option that takes a value needs one, and numbers out of range are errors
(exit code 2). Write a value that starts with `-` as `--option=value`.

Tools are searched in `PATH` by absolute folder only, never in the current
folder. `UPSCAYL_BIN`, `UPSCAYL_PYTHON`, `FFMPEG_PATH` and `FFPROBE_PATH`
override the search.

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
Supports trim ranges (`--start`, `--end`) and FPS interpolation (`--fps-mult 2|4`):
```bash
upscayl-next video -i clip.mp4 -o ./out -m digital-art-4x -s 2 --codec h265 --fps-mult 2 --start 0:05 --end 0:15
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
