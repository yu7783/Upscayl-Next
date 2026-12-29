# Architecture of version 3

How the parts fit together and the rules that every part follows. The reasons
are in [V3_PLAN.md](V3_PLAN.md) (Japanese).

```
renderer/          React page (static export of Next.js). Talks only to window.electron
renderer/lib/      bridge.ts puts window.electron on top of Tauri
src-tauri/         window, dialogs, events, asset protocol, single instance, --cli
crates/upn-core    everything else that the app does; knows neither Tauri nor a window
crates/upn-cli     command line: parser and commands on top of upn-core
crates/upn-media   raw frames between FFmpeg processes and a frame function
crates/upn-engine  Vulkan inference
crates/upn-bench   speed measurement
```

## upn-core

Plain threads and blocking calls, no async runtime.

- `host::Host` is the only way out: `event(channel, Value)`, `taskbar(Option<f64>)`,
  `notify(title, body)`, `log(line)`, `allow_file(path)` (the page may show this
  file), dialogs, opening and revealing paths. Tests use a host that records.
- `App::new(host, Paths)`; `App::invoke(channel, Value) -> Result<Value, String>`
  blocks until the answer is there, `App::send(channel, Value)` starts the work
  and returns. Channels are the strings of `common/electron-commands.ts`. The
  shell calls both and contains no logic of its own.
- `Paths` has the data folder (`%APPDATA%\Upscayl-Next`, or `UPN_DATA_DIR` in
  tests), the resource folder and the temporary folder. Nothing else computes
  these paths.
- Payload types mirror `common/types/types.d.ts`. They are read leniently: null
  or missing fields get the defaults of version 2.
- Errors that reach the page are the texts of version 2 where one existed.

### Jobs

Two kinds that never cancel each other, `Interactive` and `Queue`. A job goes from
running to stopped and never back. Every child process is tracked by its job and
killed when it stops; on Windows all children also belong to a job object, so
that none survives the app. Every command reports exactly one of done, error or
stopped.

### Upscaling

`upscale::Upscalers` owns one thread per GPU, which keeps the opened GPU, the
last models and the pipeline cache. Callers hand over pixels and block. Work is
taken in the order preview, interactive, queue, one frame or picture at a time,
so a preview does not wait for a whole video. After `DeviceLost` or `Timeout`
the job fails, the GPU is closed, and it is opened again for the next job, not
for the same one.

A model runs in the first of these that can do it: PyTorch/ONNX files in Python
(`native/`), ncnn models in upn-engine, ncnn models that upn-engine reports as
`Unsupported` in `upscayl-bin`. The scale comes from the graph, never from the
name. The order of steps is: transparent edges, model (8 times and averaged with
TTA), alpha on its own, resize to the requested size with Lanczos3.

### Automatic model

"Automatic" is an entry of the model list, for pictures and for video. Whoever
picks a model by name always gets exactly that model.

- `content` looks at a small copy of the picture and gives shares that add up to
  1: anime, photo, text. It uses no network and takes a few milliseconds.
- **Video** has a family of models of one shape, fine-tuned from one general
  model: `models/orca-sr-x2.family.json` names the general model and the
  members `real` and `anime`. The family is called "Orca SR": Orca SR Core, Real,
  Anime, and Auto for the automatic mixture. Their weights are mixed by the shares, in steps
  of a quarter, before they are loaded, so a mixture is as fast as one model.
  The mixture changes only at a scene cut, never within a scene, which would
  flicker. It depends only on the decoded frames, so that a resumed video gets
  the same mixtures. Without the member files the general model is used alone.
- **Pictures** choose one of the bundled models. Their weights have different
  origins and cannot be mixed; at the higher efforts their results are.
- The page shows which models were used. A member is only bundled if it beats the
  general model in its own field without more flicker (`training/README.md`).

#### Effort

How much "Automatic" may do: low, medium (default), high, xhigh. It never
touches a model that was chosen by name. Recipes and measurements are in
[V3_EFFORT.md](V3_EFFORT.md).

- `effort` holds the recipes and is the only place that says what runs. Low and
  medium are one model; medium is what "Automatic" did before, with the same
  file names and session hashes.
- **Pictures** (`mix`): at high and xhigh the job keeps the id of "Automatic"
  and each picture is judged on its own. The results of the parts are summed by
  weight (16 bits, weights add up to 256), so only one result is held besides
  the sums. Then half of the blurred difference to the input is given back.
  Picture jobs and both previews use the same function.
- **Videos** (`video::mixer`): every model, and every mirrored run, has its own
  `Frames`, so that each still computes only what changed. Drawn scenes, decided
  at the scene start, get a quarter of `realesr-animevideov3-x2`; other scenes
  run the general model and get the difference back without blur. XHigh also
  runs the mirrored frame. A session stores its effort.
- Results of high and xhigh carry the level in their name.

### Files

Results are written under a temporary name in the target folder and renamed when
they are complete. Existing files are only replaced where version 2 did so. The
index of results (`output-index.json`) is shared with version 2 and the CLI.
Programs are started by absolute path only: Windows would otherwise look in the
current folder first.

### Video

decoder FFmpeg -> frame function -> encoder FFmpeg, as raw frames through pipes.
Resumable jobs write segments of 150 frames that are joined with stream copy; a
segment counts only if all its frames were sent, FFmpeg ended successfully and
the job was not stopped. Resuming decodes from the start and drops the frames of
finished segments, which is exact. Sessions of version 2 cannot be resumed; the
page offers to start them again.

## Settings

`settings.json` in the data folder is the truth. The values of the page are under
`ui`, as the raw strings of localStorage. `bridge.ts` fills localStorage from it
before the page renders and reports every change, so the page keeps using
localStorage. On the first start the values of version 2 are read from a copy of
its LevelDB; the original stays.

## New channels

| Key | Direction | Payload -> result |
| --- | --- | --- |
| `UI_SETTINGS_GET` / `UI_SETTINGS_SET` | invoke | -> `{key: string}` / `{key, value: string or null}`; key null clears |
| `PREVIEW_REGION` | invoke | `{token, imagePath, rect, model, scale, tileSize, ttaMode, gpuId}` -> `{token, path, rect}` or null when a newer token replaced it |
| `ANALYZE_MEDIA` | invoke | `{path, effort}` -> `{kind: "photo"/"anime"/"text", confidence, suggestedModel, models, reason}`; `models` are the ids that will run |
| `ESTIMATE_TIME` | invoke | `{kind: "image"/"video", width, height, count, model, scale, double, tta, gpuId, effort, shares}` -> `{seconds, measured}` or null |
| `VIDEO_SEGMENT` | event | `{sessionId, index, path, startSeconds, durationSeconds, playable}` |
