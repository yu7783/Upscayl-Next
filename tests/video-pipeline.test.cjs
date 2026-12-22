const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { root, waitFor, load } = require("./helpers/main-process.js");

const hasFfmpeg =
  spawnSync("ffmpeg", ["-version"]).status === 0 &&
  spawnSync("ffprobe", ["-version"]).status === 0;
const options = { skip: hasFfmpeg ? false : "FFmpeg is not installed" };

const { startJob } = load("electron/utils/job-context.js");
const { runVideoUpscaylJob } = load("electron/commands/video-upscayl.js");
const sessions = load("electron/commands/video-sessions.js");
const videoInfo = load("electron/commands/video-info.js");

const video = path.join(root, "in.mp4");
const outputPath = path.join(root, "out");
fs.mkdirSync(outputPath);

const payload = (extra) => ({
  videoPath: video,
  outputPath,
  model: "video",
  scale: "4",
  gpuId: "",
  customWidth: "",
  useCustomWidth: false,
  tileSize: 0,
  ttaMode: false,
  useHardwareEncoding: false,
  intermediateFormat: "jpg",
  ...extra,
});

const probe = (file) => {
  const result = spawnSync(
    "ffprobe",
    [
      "-v",
      "error",
      "-count_frames",
      "-show_entries",
      "stream=codec_type,nb_read_frames,duration",
      "-of",
      "json",
      file,
    ],
    { encoding: "utf8" },
  );
  const { streams } = JSON.parse(result.stdout);
  const stream = streams.find((s) => s.codec_type === "video");
  return {
    frames: Number(stream.nb_read_frames),
    duration: Number(stream.duration),
    audio: streams.some((s) => s.codec_type === "audio"),
  };
};

const sessionFolders = () => {
  const dir = path.join(root, "video-sessions");
  return fs.existsSync(dir) ? fs.readdirSync(dir) : [];
};

test("video pipeline", options, async (t) => {
  // 12 s at 15 fps = 180 frames: two chunks of the resumable pipeline.
  const made = spawnSync("ffmpeg", [
    "-v",
    "error",
    "-y",
    "-f",
    "lavfi",
    "-i",
    "testsrc=s=320x192:r=15:d=12",
    "-f",
    "lavfi",
    "-i",
    "sine=d=12",
    "-pix_fmt",
    "yuv420p",
    video,
  ]);
  assert.equal(made.status, 0, String(made.stderr));

  await t.test(
    "2x interpolation keeps the exact length across chunks",
    async () => {
      const done = await runVideoUpscaylJob(
        startJob("interactive"),
        payload({ frameInterpolation: 2, interpolationEngine: "ffmpeg" }),
      );
      const result = probe(done.outputPath);
      assert.equal(result.frames, 360);
      assert.ok(Math.abs(result.duration - 12) < 0.05, String(result.duration));
      assert.ok(result.audio);
      assert.deepEqual(sessionFolders(), []);
    },
  );

  await t.test(
    "RIFE runs for non-resumable jobs, keeping the speed",
    async () => {
      // Stand-in for rife-ncnn-vulkan: repeats frames up to the target count.
      const rife = path.join(root, "rife.js");
      fs.writeFileSync(
        rife,
        `
      const fs=require("fs"),path=require("path"),a=process.argv;
      const f=(n)=>a[a.indexOf(n)+1];const inputs=fs.readdirSync(f("-i")).sort();
      const n=Number(f("-n"));
      for(let i=0;i<n;i++)fs.copyFileSync(path.join(f("-i"),inputs[Math.floor(i*inputs.length/n)]),
        path.join(f("-o"),"frame_"+String(i+1).padStart(8,"0")+".jpg"));`,
      );
      const childProcess = require("node:child_process");
      const originalSpawn = childProcess.spawn;
      childProcess.spawn = (command, args, opts) =>
        command === "fake-rife"
          ? originalSpawn(process.execPath, [rife, ...args], opts)
          : originalSpawn(command, args, opts);
      const originalStatus = videoInfo.checkFfmpegStatus;
      videoInfo.checkFfmpegStatus = () => ({
        ...originalStatus(),
        hasRife: true,
        rifePath: "fake-rife",
      });
      try {
        const done = await runVideoUpscaylJob(
          startJob("interactive"),
          payload({
            frameInterpolation: 2,
            resumable: false,
            trimStartSeconds: 0,
            trimEndSeconds: 5,
          }),
        );
        assert.equal(done.interpolationEngineUsed, "rife");
        const result = probe(done.outputPath);
        assert.equal(result.frames, 150);
        assert.ok(
          Math.abs(result.duration - 5) < 0.05,
          String(result.duration),
        );
      } finally {
        childProcess.spawn = originalSpawn;
        videoInfo.checkFfmpegStatus = originalStatus;
      }
    },
  );

  await t.test(
    "stopping during extraction leaves no folder behind",
    async () => {
      const job = startJob("interactive");
      const run = runVideoUpscaylJob(job, payload(), {
        onProgress: (info) => {
          if (info.stage === "extracting") setImmediate(() => job.stop());
        },
      });
      assert.equal(await run, null);
      assert.deepEqual(sessionFolders(), []);
    },
  );

  await t.test("a stopped session can be resumed at once", async () => {
    const job = startJob("interactive");
    let sessionId;
    const stoppedRun = runVideoUpscaylJob(job, payload({ model: "resume" }), {
      onProgress: (info) => {
        sessionId = info.sessionId;
        if (info.completedFrames >= 150 && !job.stopped) job.stop();
      },
    });
    await waitFor(() => job.stopped, 30000);
    const done = await runVideoUpscaylJob(
      startJob("interactive"),
      payload({ resumeSessionId: sessionId }),
    );
    assert.equal(await stoppedRun, null);
    assert.equal(probe(done.outputPath).frames, 180);
    assert.deepEqual(sessionFolders(), []);
  });

  await t.test("a failing upscaler ends the job with its error", async () => {
    await assert.rejects(
      runVideoUpscaylJob(startJob("interactive"), payload({ model: "crash" })),
      /code 3/,
    );
  });

  await t.test(
    "a failing encoder ends the job with FFmpeg's error",
    async () => {
      const childProcess = require("node:child_process");
      const originalSpawn = childProcess.spawn;
      childProcess.spawn = (command, args, opts) =>
        originalSpawn(
          command,
          args.map((arg) => (arg === "libx264" ? "no_such_encoder" : arg)),
          opts,
        );
      try {
        for (const resumable of [true, false]) {
          await assert.rejects(
            runVideoUpscaylJob(startJob("interactive"), payload({ resumable })),
            /FFmpeg .*\(exit \d+\).*encoder/,
          );
        }
      } finally {
        childProcess.spawn = originalSpawn;
      }
    },
  );
});

test("only old session folders without a manifest are removed", () => {
  const dir = sessions.getVideoSessionsRoot();
  const day = 24 * 60 * 60 * 1000;
  const now = Date.now();
  const make = (name, manifest) => {
    fs.mkdirSync(path.join(dir, name), { recursive: true });
    if (manifest) fs.writeFileSync(path.join(dir, name, "manifest.json"), "{}");
  };
  make(`vid_${now - 2 * day}_aaaaaa`, false);
  make(`vid_${now - 2 * day}_bbbbbb`, true);
  make(`vid_${now}_cccccc`, false);
  make("something-else", false);
  sessions.removeOrphanedVideoSessions(now);
  assert.ok(!fs.existsSync(path.join(dir, `vid_${now - 2 * day}_aaaaaa`)));
  assert.ok(fs.existsSync(path.join(dir, `vid_${now - 2 * day}_bbbbbb`)));
  assert.ok(fs.existsSync(path.join(dir, `vid_${now}_cccccc`)));
  assert.ok(fs.existsSync(path.join(dir, "something-else")));
});
