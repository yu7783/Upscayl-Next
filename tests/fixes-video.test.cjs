const test = require("node:test");
const assert = require("node:assert/strict");
const childProcess = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { root, load } = require("./helpers/main-process.js");

const { spawnSync } = childProcess;
const hasFfmpeg =
  spawnSync("ffmpeg", ["-version"]).status === 0 &&
  spawnSync("ffprobe", ["-version"]).status === 0;
const options = { skip: hasFfmpeg ? false : "FFmpeg is not installed" };

const { startJob } = load("electron/utils/job-context.js");
const { runVideoUpscaylJob } = load("electron/commands/video-upscayl.js");
const sessions = load("electron/commands/video-sessions.js");
const videoInfo = load("electron/commands/video-info.js");
const { ELECTRON_COMMANDS } = load("common/electron-commands.js");

const ffmpeg = (...args) => {
  const made = spawnSync("ffmpeg", ["-v", "error", "-y", ...args], {
    maxBuffer: 1 << 26,
  });
  assert.equal(made.status, 0, String(made.stderr));
  return made.stdout;
};
const stream = (file) =>
  JSON.parse(
    spawnSync("ffprobe", [
      "-v",
      "error",
      "-count_frames",
      "-select_streams",
      "v:0",
      "-show_streams",
      "-of",
      "json",
      file,
    ]).stdout,
  ).streams[0];

// 9 s at 20 fps = 180 frames: two chunks of the resumable pipeline.
const source = path.join(root, "source.mp4");
if (hasFfmpeg) {
  ffmpeg("-f", "lavfi", "-i", "testsrc=s=64x48:r=20:d=9", "-pix_fmt", "yuv420p", source);
}

let folders = 0;
const setup = () => {
  const dir = path.join(root, `case${(folders += 1)}`);
  fs.mkdirSync(dir);
  const video = path.join(dir, "in.mp4");
  fs.copyFileSync(source, video);
  return { dir, video };
};
const payload = ({ dir, video }, extra) => ({
  videoPath: video,
  outputPath: dir,
  model: "video",
  scale: "1",
  gpuId: "",
  customWidth: "",
  useCustomWidth: false,
  tileSize: 0,
  ttaMode: false,
  useHardwareEncoding: false,
  intermediateFormat: "jpg",
  ...extra,
});

/** Change how FFmpeg is started for the duration of `run`. */
const withSpawn = async (replace, run) => {
  const original = childProcess.spawn;
  childProcess.spawn = (command, args, opts) => replace(original, command, args, opts);
  try {
    return await run();
  } finally {
    childProcess.spawn = original;
  }
};
const isSegment = (args, index) =>
  String(args.at(-1)).includes(`seg_${String(index).padStart(5, "0")}`);

const sessionDir = (id) => sessions.getVideoSessionDir(id);
const leftovers = (dir) =>
  fs.readdirSync(dir).filter((name) => name.includes("part"));

/** Stop exactly while the encoder of the second segment is finishing. */
const stopWhileFinalising = async (files, extra) => {
  const job = startJob("interactive");
  let sessionId;
  await withSpawn(
    (spawn, command, args, opts) => {
      const child = spawn(command, args, opts);
      if (isSegment(args, 2)) child.stdin.end = () => job.stop();
      return child;
    },
    async () => {
      const done = await runVideoUpscaylJob(job, payload(files, extra), {
        onProgress: (info) => (sessionId = info.sessionId),
      });
      assert.equal(done, null);
    },
  );
  return sessions.loadVideoSessionManifest(sessionId);
};
const resume = (files, id, callbacks) =>
  runVideoUpscaylJob(
    startJob("interactive"),
    payload(files, { resumeSessionId: id }),
    callbacks,
  );

test("session ids that name other folders are rejected", async () => {
  const keep = path.join(sessions.getVideoSessionsRoot(), "vid_1_abcdef");
  fs.mkdirSync(keep, { recursive: true });
  for (const id of ["..", "", ".", "../x", "vid_1_abc/.."]) {
    assert.throws(() => sessions.getVideoSessionDir(id), /Invalid/);
    assert.equal(sessions.discardVideoSession(id), false);
    assert.equal(sessions.loadVideoSessionManifest(id), null);
  }
  assert.ok(fs.existsSync(keep));
  fs.writeFileSync(
    path.join(keep, "manifest.json"),
    JSON.stringify({ sessionId: "vid_1_abcdef", inputVideo: 5 }),
  );
  assert.deepEqual(sessions.listVideoSessions(), []);
  sessions.discardVideoSession("vid_1_abcdef");
});

test("a segment cut off by Stop is not accepted", options, async () => {
  const files = setup();
  const manifest = await stopWhileFinalising(files);
  assert.deepEqual(manifest.completedChunks, [1]);
  const dir = sessionDir(manifest.sessionId);
  assert.deepEqual(fs.readdirSync(path.join(dir, "segments")), ["seg_00001.mp4"]);
  assert.equal(fs.readdirSync(path.join(dir, "input")).length, 30);

  // A file that took the name in the meantime stays as it is.
  fs.writeFileSync(manifest.outputFile, "mine");
  const done = await resume(files, manifest.sessionId);
  assert.notEqual(done.outputPath, manifest.outputFile);
  assert.equal(fs.readFileSync(manifest.outputFile, "utf8"), "mine");
  assert.equal(Number(stream(done.outputPath).nb_read_frames), 180);
  assert.deepEqual(leftovers(files.dir), []);
});

test("missing segments and frames are made again on resume", options, async () => {
  const files = setup();
  const manifest = await stopWhileFinalising(files);
  const dir = sessionDir(manifest.sessionId);
  fs.writeFileSync(path.join(dir, "segments", "seg_00001.mp4"), "");
  fs.rmSync(path.join(dir, "input", "frame_00000170.jpg"));
  // Sessions of older versions have none of these fields.
  for (const key of ["sourceSize", "sourceMtimeMs", "usedEncoder", "colorPipeline"]) {
    delete manifest[key];
  }
  sessions.saveVideoSessionManifest(manifest);
  const done = await resume(files, manifest.sessionId);
  assert.equal(Number(stream(done.outputPath).nb_read_frames), 180);
});

test("a replaced source is not resumed", options, async () => {
  const files = setup();
  const manifest = await stopWhileFinalising(files);
  ffmpeg("-f", "lavfi", "-i", "color=s=64x48:r=20:d=9", files.video);
  await assert.rejects(resume(files, manifest.sessionId), /changed or replaced/);
  assert.ok(fs.existsSync(sessionDir(manifest.sessionId)));
});

test("a failed or stopped finalisation leaves no video", options, async () => {
  for (const resumable of [true, false]) {
    const files = setup();
    await assert.rejects(
      withSpawn(
        (spawn, command, args, opts) => {
          const output = String(args.at(-1));
          if (!output.includes("upscayl-part-")) return spawn(command, args, opts);
          // Like a full disk: something is written, then FFmpeg fails.
          return spawn(
            process.execPath,
            ["-e", "require('fs').writeFileSync(process.argv[1],'half');process.exit(1)", output],
            opts,
          );
        },
        async () => {
          const job = startJob("interactive");
          const run = runVideoUpscaylJob(job, payload(files, { resumable }));
          return run;
        },
      ),
      /FFmpeg failed/,
    );
    assert.deepEqual(fs.readdirSync(files.dir), ["in.mp4"]);
  }
});

test("a hardware encoder that cannot do the size is replaced", options, async () => {
  const originalStatus = videoInfo.checkFfmpegStatus;
  const originalFits = videoInfo.canEncodeAtSize;
  const asked = [];
  videoInfo.checkFfmpegStatus = () => ({
    ...originalStatus(),
    hwEncoders: ["h264_nvenc"],
  });
  videoInfo.canEncodeAtSize = (_bin, encoder, width, height) => {
    asked.push([encoder, width, height]);
    return false;
  };
  try {
    const warnings = [];
    const done = await runVideoUpscaylJob(
      startJob("interactive"),
      payload(setup(), { useHardwareEncoding: true, scale: "4" }),
      { onWarning: (message) => warnings.push(message) },
    );
    assert.equal(done.usedEncoder, "libx264");
    assert.deepEqual(asked[0], ["h264_nvenc", 256, 192]);
    assert.match(warnings.join(), /cannot encode 256x192/);
  } finally {
    videoInfo.checkFfmpegStatus = originalStatus;
    videoInfo.canEncodeAtSize = originalFits;
  }
});

test("segments of an unavailable encoder are not mixed in", options, async () => {
  const files = setup();
  const manifest = await stopWhileFinalising(files);
  assert.equal(manifest.usedEncoder, "libx264");
  manifest.usedEncoder = "h264_qsv";
  sessions.saveVideoSessionManifest(manifest);
  const segments = [];
  const warnings = [];
  const originalStatus = videoInfo.checkFfmpegStatus;
  videoInfo.checkFfmpegStatus = () => ({ ...originalStatus(), hwEncoders: [] });
  try {
    await withSpawn(
      (spawn, command, args, opts) => {
        if (String(args.at(-1)).includes("seg_")) segments.push(args.at(-1));
        return spawn(command, args, opts);
      },
      () =>
        resume(files, manifest.sessionId, {
          onWarning: (message) => warnings.push(message),
        }),
    );
  } finally {
    videoInfo.checkFfmpegStatus = originalStatus;
  }
  assert.equal(segments.length, 2);
  assert.match(warnings.join(), /h264_qsv/);
});

/** Decode the centre pixel the way a player would, following the tags. */
const centre = (file) => {
  const info = stream(file);
  const matrix = info.color_space === "bt709" ? "bt709" : info.color_space ? "bt601" : info.height >= 720 ? "bt709" : "bt601";
  const raw = ffmpeg("-i", file, "-frames:v", "1", "-vf", `scale=in_color_matrix=${matrix}:in_range=${info.color_range === "pc" ? "pc" : "tv"}:flags=accurate_rnd+full_chroma_int,format=rgb24`, "-f", "rawvideo", "-");
  const at = (Math.floor(info.height / 2) * info.width + Math.floor(info.width / 2)) * 3;
  return [...raw.subarray(at, at + 3)];
};

test("HD colours survive and the result says it is BT.709", options, async () => {
  for (const [intermediateFormat, resumable, extra] of [
    ["jpg", true, {}],
    ["png", true, {}],
    ["jpg", false, { frameInterpolation: 2, interpolationEngine: "ffmpeg" }],
    ["png", true, { videoCodec: "vp9", videoContainer: "webm" }],
  ]) {
    const files = setup();
    ffmpeg("-f", "lavfi", "-i", "color=c=0x00FF00:s=1280x720:r=5:d=0.6,format=rgb24", "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-c:v", "libx264", files.video);
    const done = await runVideoUpscaylJob(
      startJob("interactive"),
      payload(files, { intermediateFormat, resumable, ...extra }),
    );
    const [r, g, b] = centre(done.outputPath);
    assert.ok(r < 6 && g > 250 && b < 6, `${intermediateFormat} ${[r, g, b]}`);
    const info = stream(done.outputPath);
    assert.equal(info.color_space, "bt709");
    assert.equal(info.color_range, "tv");
    if (!extra.videoCodec) {
      assert.equal(info.color_primaries, "bt709");
      assert.equal(info.color_transfer, "bt709");
    }
  }
});

test("HDR video is tone-mapped, or reported when that is impossible", options, async (t) => {
  if (!videoInfo.hasToneMapFilters(videoInfo.resolveMediaBinary("ffmpeg"))) {
    return t.skip("no zscale");
  }
  const files = setup();
  ffmpeg("-f", "lavfi", "-i", "color=c=0x808080:s=64x48:r=5:d=0.6", "-vf", "format=yuv420p10le,setparams=colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084:range=tv", "-c:v", "libx264", files.video);
  for (const intermediateFormat of ["jpg", "png"]) {
    const args = [];
    const done = await withSpawn(
      (spawn, command, spawned, opts) => {
        args.push(spawned.join(" "));
        return spawn(command, spawned, opts);
      },
      () =>
        runVideoUpscaylJob(
          startJob("interactive"),
          payload(files, { intermediateFormat }),
        ),
    );
    assert.ok(args.some((line) => line.includes("tonemap=")));
    assert.equal(stream(done.outputPath).color_transfer, "bt709");
  }
  const original = videoInfo.hasToneMapFilters;
  videoInfo.hasToneMapFilters = () => false;
  try {
    const warnings = [];
    await runVideoUpscaylJob(startJob("interactive"), payload(files), {
      onWarning: (message) => warnings.push(message),
    });
    assert.match(warnings.join(), /HDR/);
  } finally {
    videoInfo.hasToneMapFilters = original;
  }
});

test("tools are never started by their bare name", () => {
  const saved = process.env.PATH;
  process.env.PATH = "";
  try {
    for (const tool of ["ffmpeg", "ffprobe"]) {
      const found = videoInfo.resolveMediaBinary(tool);
      assert.ok(found === null || path.isAbsolute(found), String(found));
    }
    const rife = videoInfo.resolveRifeBinary();
    assert.ok(rife === null || path.isAbsolute(rife), String(rife));
  } finally {
    process.env.PATH = saved;
  }
});

test("IPC handlers report every failure and survive a closed window", options, async () => {
  // Requiring it the way the commands do yields the stub of the test helper.
  const { getMainWindow } = require("node:module").createRequire(
    require.resolve("../export/electron/commands/video-upscayl.js"),
  )("../main-window");
  const videoUpscayl = load("electron/commands/video-upscayl.js").default;
  const batch = load("electron/commands/batch-video-upscayl.js").default;
  const window = getMainWindow();
  const { send } = window.webContents;
  const { isDestroyed, setProgressBar } = window;
  try {
    const sent = [];
    window.webContents.send = (channel) => sent.push(channel);
    await batch(null, undefined);
    await videoUpscayl(null, undefined);
    assert.equal(sent.filter((c) => c === ELECTRON_COMMANDS.UPSCAYL_ERROR).length, 2);

    // Closed window: every access would throw in Electron.
    const gone = () => {
      throw new TypeError("Object has been destroyed");
    };
    window.isDestroyed = () => true;
    window.webContents.send = gone;
    window.setProgressBar = gone;
    const files = setup();
    await videoUpscayl(null, payload(files));
    await videoUpscayl(null, payload(files, { videoPath: "missing.mp4" }));
    await batch(null, { ...payload(files), videoPaths: [files.video, "missing.mp4"] });
    await batch(null, { videoPaths: [] });
  } finally {
    window.webContents.send = send;
    window.isDestroyed = isDestroyed;
    window.setProgressBar = setProgressBar;
  }
});
