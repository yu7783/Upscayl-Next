const test = require("node:test");
const assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const sharp = require("sharp");
const yazl = require("yazl");
const { root, events, load } = require("./helpers/main-process.js");

const { ELECTRON_COMMANDS } = load("common/electron-commands.js");
const batchUpscayl = load("electron/commands/batch-upscayl.js").default;
const queue = load("electron/commands/job-queue.js");
const helpers = load("common/batch-folder-helpers.js");
const { bleedTransparentPixels } = load("common/alpha-bleed.js");
const { extractComicPages } = load("electron/utils/comic-archive.js");
const { extractFfmpeg } = load("electron/commands/ffmpeg-install.js");
const media = load("common/media-streams.js");
const gif = load("common/gif-helpers.js");
const { resolveOpenedPaths } = load("common/open-paths.js");
const { buildExplorerMenuFile, UNINSTALL_CLEANUP, upgradeUninstaller } = load("common/explorer-menu.js");
const { runVideoUpscaylJob } = load("electron/commands/video-upscayl.js");
const { startJob, finishJob } = load("electron/utils/job-context.js");

const { buildUninstallerScript } = require("../installer/install-files.js");

const makeDir = (...parts) => {
  const dir = path.join(root, ...parts);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
};
const makeImage = (file, background = "red") =>
  sharp({ create: { width: 8, height: 8, channels: 3, background } }).toFile(file);
const zip = async (file, entries) => {
  const archive = new yazl.ZipFile();
  for (const [name, data] of entries) archive.addBuffer(data, name);
  archive.end();
  const chunks = [];
  for await (const chunk of archive.outputStream) chunks.push(chunk);
  fs.writeFileSync(file, Buffer.concat(chunks));
};
const payload = (extra) => ({
  model: "fake",
  gpuId: "",
  saveImageAs: "png",
  scale: "4",
  compression: "0",
  customWidth: "",
  useCustomWidth: false,
  tileSize: 0,
  ttaMode: false,
  copyMetadata: false,
  ...extra,
});
const listAll = (dir) =>
  fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) =>
      path
        .relative(dir, path.join(entry.parentPath ?? entry.path, entry.name))
        .replace(/\\/g, "/"),
    )
    .sort();
const errorsSince = (start) =>
  events
    .slice(start)
    .filter(({ channel }) => channel === ELECTRON_COMMANDS.UPSCAYL_ERROR);

test("a batch keeps the folder structure and skips earlier results", async () => {
  const input = makeDir("tree");
  makeDir("tree", "a", "深い");
  makeDir("tree", "upscayl_png_old_4x");
  await makeImage(path.join(input, "root.png"));
  await makeImage(path.join(input, "a", "one.jpg"));
  await makeImage(path.join(input, "a", "深い", "two.png"));
  await makeImage(path.join(input, "upscayl_png_old_4x", "old.png"));
  const result = path.join(input, "upscayl_png_fake_4x");

  const start = events.length;
  await batchUpscayl(null, payload({ batchFolderPath: input, outputPath: input }));
  assert.deepEqual(errorsSince(start), []);
  assert.deepEqual(listAll(result), ["root.png"]);

  for (let run = 0; run < 2; run += 1) {
    await batchUpscayl(
      null,
      payload({
        batchFolderPath: input,
        outputPath: input,
        includeSubfolders: true,
        doubleUpscale: true,
      }),
    );
    assert.deepEqual(listAll(result), ["a/one.png", "a/深い/two.png", "root.png"]);
  }
  assert.equal(fs.existsSync(path.join(input, ".upscayl-tmp")), false);
  const progress = events
    .filter(({ channel }) => channel === ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS_INFO)
    .at(-1).payload;
  assert.equal(progress.total, 3);
  assert.equal(progress.fraction, 1);
});

test("only the selected images of a folder are upscaled", async () => {
  const input = makeDir("selection");
  for (const name of ["a.png", "b.png", "c.png"]) {
    await makeImage(path.join(input, name));
  }
  await batchUpscayl(
    null,
    payload({
      batchFolderPath: input,
      outputPath: input,
      files: ["a.png", "c.png"],
      includeSubfolders: true,
    }),
  );
  assert.deepEqual(listAll(path.join(input, "upscayl_png_fake_4x")), [
    "a.png",
    "c.png",
  ]);
});

test("a batch without images explains what is missing", async () => {
  const input = makeDir("nothing");
  const start = events.length;
  await batchUpscayl(null, payload({ batchFolderPath: input, outputPath: input }));
  assert.match(errorsSince(start)[0].payload, /No PNG, JPG or WebP images/);
});

test("a comic keeps its page names and other files, also in the queue", async () => {
  const dir = makeDir("comic");
  const page = await sharp({
    create: { width: 8, height: 8, channels: 3, background: "blue" },
  })
    .jpeg()
    .toBuffer();
  const file = path.join(dir, "vol 1.cbz");
  await zip(file, [
    ["ch1/001.jpg", page],
    ["ch1/001.png", await sharp(page).png().toBuffer()],
    ["__MACOSX/ch1/._001.jpg", Buffer.from("x")],
    ["ComicInfo.xml", Buffer.from("<ComicInfo/>")],
  ]);
  await queue.handleQueueAdd(null, {
    type: "batch",
    label: "vol 1",
    payload: payload({ batchFolderPath: file, outputPath: dir }),
  });
  await queue.handleQueueStart();
  let job;
  for (let i = 0; i < 500; i += 1) {
    job = (await queue.handleQueueGet()).jobs.at(-1);
    if (job.status === "done" || job.status === "error") break;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.equal(job.error, undefined);
  const result = path.join(dir, "upscayl_png_fake_4x", "vol 1.cbz");
  assert.deepEqual(listAll(path.dirname(result)), ["vol 1.cbz"]);
  const out = makeDir("comic-out");
  const pages = await extractComicPages(result, out);
  assert.deepEqual([...pages.keys()], ["ch1/001.png", "ch1/001.png.png"]);
  assert.equal(
    (await sharp(path.join(out, "00001.png")).metadata()).format,
    "png",
  );
});

test("a damaged comic does not end a batch", async () => {
  const input = makeDir("mixed");
  await makeImage(path.join(input, "a.png"));
  fs.writeFileSync(path.join(input, "broken.cbz"), "not a zip");
  const start = events.length;
  await batchUpscayl(null, payload({ batchFolderPath: input, outputPath: input }));
  assert.deepEqual(errorsSince(start), []);
  assert.ok(
    events
      .slice(start)
      .some(
        ({ channel, payload: text }) =>
          channel === ELECTRON_COMMANDS.UPSCAYL_WARNING && /broken\.cbz/.test(text),
      ),
  );
});

test("archive names are decoded and stay inside the archive", () => {
  const shiftJis = Buffer.from([0x91, 0xe6, 0x31, 0x98, 0x62]);
  assert.equal(helpers.decodeArchiveName(shiftJis, false), "第1話");
  assert.equal(helpers.decodeArchiveName(Buffer.from("第1話"), true), "第1話");
  assert.equal(helpers.sanitizeArchivePath("C:\\..\\..\\a/./b.jpg"), "a/b.jpg");
  assert.equal(helpers.isGeneratedFolder("upscayl_png_remacri-4x_4x"), true);
  assert.equal(helpers.isGeneratedFolder("upscayl_photos"), false);
});

test("transparent pixels take the colour of the edge, opacity stays", () => {
  const width = 9;
  const pixels = Buffer.alloc(width * width * 4);
  for (let y = 0; y < width; y += 1) {
    for (let x = 0; x < width; x += 1) {
      if (x >= 3 && x < 6 && y >= 3 && y < 6) {
        pixels.set([200, 40, 60, 255], (y * width + x) * 4);
      }
    }
  }
  assert.equal(bleedTransparentPixels(pixels, width, width), true);
  for (let i = 0; i < pixels.length; i += 4) {
    assert.deepEqual([...pixels.subarray(i, i + 3)], [200, 40, 60]);
  }
  assert.equal(pixels.filter((v, i) => i % 4 === 3 && v === 255).length, 9);
  assert.equal(bleedTransparentPixels(Buffer.alloc(16), 2, 2), false);
  assert.equal(bleedTransparentPixels(Buffer.alloc(16, 255), 2, 2), false);
});

test("sound and subtitles are copied whenever the container allows it", () => {
  const args = (container, extra = {}) =>
    media
      .buildSourceStreamArgs({
        source: {
          audio: ["aac", "flac", null],
          subtitles: ["ass", "hdmv_pgs_subtitle"],
          attachments: 1,
        },
        container,
        keepAudio: true,
        startsLater: false,
        audioEncoder: "aac",
        audioBitrate: "192k",
        ...extra,
      })
      .join(" ");
  assert.match(args("mkv"), /-c:a:0 copy -c:a:1 copy -c:s:0 copy -c:s:1 copy -c:t copy/);
  assert.match(args("mp4"), /-c:a:0 copy -c:a:1 aac -b:a:1 192k -c:s:0 mov_text$/);
  assert.match(args("mp4", { startsLater: true }), /-c:a:0 aac .*-bsf:s setts/);
  assert.doesNotMatch(args("mkv", { keepAudio: false }), /:a:/);
  assert.equal(
    media.losesSubtitles(
      { audio: [], subtitles: ["hdmv_pgs_subtitle"], attachments: 0 },
      "mp4",
    ),
    true,
  );
});

test("GIF frames keep their own timing", () => {
  const frames = gif.pairGifDelays(
    ["a", "b", "c"],
    [{ duration_time: "0.07" }, { duration_time: "0.13" }, {}],
  );
  assert.deepEqual(frames.map((f) => f.delay), [7, 13, 10]);
  assert.deepEqual(gif.trimGifFrames(frames, 0.05, 0.1), [
    { name: "a", delay: 2 },
    { name: "b", delay: 3 },
  ]);
  assert.deepEqual(
    gif.mergeRepeatedFrames(frames, (name) => (name === "c" ? "x" : "y")),
    [
      { name: "a", delay: 20 },
      { name: "c", delay: 10 },
    ],
  );
});

const hasFfmpeg = spawnSync("ffmpeg", ["-version"]).status === 0;

test("a GIF stays an animated GIF", { skip: !hasFfmpeg }, async () => {
  const dir = makeDir("gif");
  const input = path.join(dir, "in.gif");
  const colors = [
    [255, 0, 0],
    [0, 0, 255],
    [0, 255, 0],
  ];
  const raw = Buffer.concat(
    colors.map((color) => {
      const frame = Buffer.alloc(16 * 16 * 4);
      for (let i = 0; i < 128; i += 1) frame.set([...color, 255], i * 4);
      return frame;
    }),
  );
  await sharp(raw, { raw: { width: 16, height: 48, channels: 4, pageHeight: 16 } })
    .gif({ delay: [70, 200, 500], loop: 0 })
    .toFile(input);
  const job = startJob("interactive");
  const done = await runVideoUpscaylJob(
    job,
    payload({ videoPath: input, outputPath: dir }),
  );
  finishJob(job);
  assert.equal(done.container, "gif");
  const meta = await sharp(done.outputPath, { animated: true }).metadata();
  assert.deepEqual(meta.delay, [70, 200, 500]);
  assert.equal(meta.loop, 0);
  const { data } = await sharp(done.outputPath)
    .ensureAlpha()
    .raw()
    .toBuffer({ resolveWithObject: true });
  assert.equal(data[3], 255);
  assert.equal(data[data.length - 1], 0);
});

test("a video keeps its sound untouched and its subtitles", { skip: !hasFfmpeg }, async () => {
  const dir = makeDir("streams");
  const subtitles = path.join(dir, "s.srt");
  fs.writeFileSync(subtitles, "1\n00:00:00,100 --> 00:00:00,900\nHi\n");
  const input = path.join(dir, "in.mkv");
  const run = (args) =>
    execFileSync("ffmpeg", ["-v", "error", "-y", ...args], { encoding: "utf8" });
  run([
    ..."-f lavfi -i testsrc=s=16x16:r=5:d=1 -f lavfi -i sine=440:d=1 -i".split(" "),
    subtitles,
    ..."-map 0 -map 1 -map 2 -c:v libx264 -pix_fmt yuv420p -c:a aac -c:s srt -metadata:s:a:0 language=jpn".split(" "),
    input,
  ]);
  const soundHash = (file) =>
    run(["-i", file, "-map", "0:a:0", "-c", "copy", "-f", "md5", "-"]);
  for (const resumable of [true, false]) {
    const job = startJob("interactive");
    const done = await runVideoUpscaylJob(
      job,
      payload({
        videoPath: input,
        outputPath: dir,
        resumable,
        useHardwareEncoding: false,
      }),
    );
    finishJob(job);
    assert.equal(soundHash(done.outputPath), soundHash(input));
    const { streams } = JSON.parse(
      execFileSync("ffprobe", [
        ..."-v error -show_streams -of json".split(" "),
        done.outputPath,
      ]),
    );
    assert.equal(streams.find((s) => s.codec_type === "audio").tags.language, "jpn");
    assert.equal(
      streams.find((s) => s.codec_type === "subtitle").codec_name,
      "mov_text",
    );
  }
});

test("only the needed programs are unpacked from the FFmpeg package", async () => {
  const dir = makeDir("ffmpeg");
  const file = path.join(dir, "pack.zip");
  const data = Buffer.from("program");
  await zip(file, [
    ["ffmpeg-9/bin/ffmpeg.exe", data],
    ["ffmpeg-9/bin/ffprobe.exe", data],
    ["ffmpeg-9/bin/ffplay.exe", data],
    ["ffmpeg-9/LICENSE", data],
    ["ffmpeg-9/doc/ffmpeg.html", data],
  ]);
  const target = makeDir("ffmpeg", "out");
  await extractFfmpeg(file, target);
  assert.deepEqual(listAll(target), ["LICENSE", "ffmpeg.exe", "ffprobe.exe"]);
  await zip(file, [["ffmpeg-9/bin/ffmpeg.exe", data]]);
  await assert.rejects(
    extractFfmpeg(file, makeDir("ffmpeg", "incomplete")),
    /ffprobe\.exe/,
  );
});

test("opened files choose the right mode", () => {
  const files = (...paths) => paths.map((p) => ({ path: p, isFolder: false }));
  assert.deepEqual(resolveOpenedPaths(files("C:\\a\\x.PNG")), {
    kind: "image",
    path: "C:\\a\\x.PNG",
  });
  assert.deepEqual(resolveOpenedPaths(files("C:\\a\\x.png", "C:\\a\\y.jpg", "D:\\z.png")), {
    kind: "batch",
    folder: "C:\\a",
    files: ["x.png", "y.jpg"],
  });
  assert.equal(resolveOpenedPaths(files("/a/x.gif")).kind, "videos");
  assert.equal(resolveOpenedPaths(files("/a/x.cbz")).folder, "/a/x.cbz");
  assert.equal(resolveOpenedPaths([{ path: "/a/b.png", isFolder: true }]).kind, "batch");
  assert.equal(resolveOpenedPaths(files("/a/x.txt")).kind, "invalid");
});

test("the Explorer menu is added and removed with the same keys", () => {
  const added = buildExplorerMenuFile({ exePath: "C:\\App Dir\\a.exe", label: "高画質化" });
  assert.match(added, /@="\\"C:\\\\App Dir\\\\a\.exe\\" \\"%1\\""/);
  const keys = (text) => text.match(/^\[-HKEY_CURRENT_USER.*\]$/gm);
  assert.deepEqual(keys(buildExplorerMenuFile(null)), keys(added));

  // New installations and upgraded uninstallers must do the same.
  const cleanup = UNINSTALL_CLEANUP.join("\r\n");
  const current = buildUninstallerScript("C:\\App Dir");
  assert.ok(current.includes(cleanup));
  assert.equal(upgradeUninstaller(current), null);
  const old = current.replace(`${cleanup}\r\n`, "");
  assert.notEqual(old, current);
  assert.equal(upgradeUninstaller(old), current);
});
