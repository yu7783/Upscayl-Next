const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawn } = require("node:child_process");
const sharp = require("sharp");
const {
  root,
  events,
  waitFor,
  load,
  upscaylCalls,
} = require("./helpers/main-process.js");

const { ELECTRON_COMMANDS } = load("common/electron-commands.js");
const imageUpscayl = load("electron/commands/image-upscayl.js").default;
const doubleUpscayl = load("electron/commands/double-upscayl.js").default;
const batchUpscayl = load("electron/commands/batch-upscayl.js").default;
const multiModel = load("electron/commands/multi-model-upscayl.js").default;
const stop = load("electron/commands/stop.js").default;
const queue = load("electron/commands/job-queue.js");
const { writeBufferToStream } = load("electron/utils/stream-write.js");

const makeDir = (name) => {
  const dir = path.join(root, name);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
};
const makeImage = async (file) => {
  await sharp({
    create: { width: 8, height: 8, channels: 3, background: "red" },
  }).toFile(file);
  return file;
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
  overwrite: true,
  ...extra,
});
const count = (channel) => events.filter((e) => e.channel === channel).length;
const last = (channel) =>
  events.filter((e) => e.channel === channel).at(-1)?.payload;
const waitForQueue = async () => {
  let snapshot;
  do {
    await new Promise((resolve) => setTimeout(resolve, 20));
    snapshot = await queue.handleQueueGet();
  } while (snapshot.isRunning);
  return snapshot;
};
const runQueued = async (type, jobPayload) => {
  await queue.handleQueueAdd(null, { type, label: type, payload: jobPayload });
  await queue.handleQueueStart();
  return (await waitForQueue()).jobs.at(-1);
};

test("a silent crash of the upscaler is reported as an error", async () => {
  const dir = makeDir("crash");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  for (const run of [imageUpscayl, doubleUpscayl]) {
    const errors = count(ELECTRON_COMMANDS.UPSCAYL_ERROR);
    await run(null, payload({ imagePath, outputPath: dir, model: "crash" }));
    await waitFor(() => count(ELECTRON_COMMANDS.UPSCAYL_ERROR) > errors);
  }
  const errors = count(ELECTRON_COMMANDS.UPSCAYL_ERROR);
  await batchUpscayl(
    null,
    payload({ batchFolderPath: dir, outputPath: dir, model: "crash" }),
  );
  await waitFor(() => count(ELECTRON_COMMANDS.UPSCAYL_ERROR) > errors);
  assert.match(last(ELECTRON_COMMANDS.UPSCAYL_ERROR), /exit 3/);
  assert.equal(count(ELECTRON_COMMANDS.UPSCAYL_DONE), 0);
  assert.equal(count(ELECTRON_COMMANDS.DOUBLE_UPSCAYL_DONE), 0);
  assert.equal(count(ELECTRON_COMMANDS.FOLDER_UPSCAYL_DONE), 0);
});

test("a stopped job stays stopped when a new one starts at once", async () => {
  const dir = makeDir("restart");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  const errors = count(ELECTRON_COMMANDS.UPSCAYL_ERROR);
  const oldRun = multiModel(
    null,
    payload({ imagePath, outputPath: dir, models: ["slow", "second"] }),
  );
  await waitFor(() => upscaylCalls().some((args) => args.includes("slow")));
  await stop();
  await multiModel(
    null,
    payload({ imagePath, outputPath: dir, models: ["new-a", "new-b"] }),
  );
  await oldRun;

  assert.ok(!upscaylCalls().some((args) => args.includes("second")));
  assert.equal(count(ELECTRON_COMMANDS.UPSCAYL_ERROR), errors);
  assert.equal(count(ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_DONE), 1);
  const done = last(ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_DONE);
  assert.deepEqual(
    done.results.map((r) => [r.modelId, r.status]),
    [
      ["new-a", "done"],
      ["new-b", "done"],
    ],
  );
});

test("Stop leaves the queue alone and Cancel stops only the queue job", async () => {
  const dir = makeDir("queue-stop");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  const slow = payload({ imagePath, outputPath: dir, model: "slow" });
  await queue.handleQueueAdd(null, {
    type: "image",
    label: "1",
    payload: slow,
  });
  await queue.handleQueueStart();
  await stop();
  assert.equal((await waitForQueue()).jobs.at(-1).status, "done");

  await queue.handleQueueAdd(null, {
    type: "image",
    label: "2",
    payload: slow,
  });
  await queue.handleQueueAdd(null, {
    type: "image",
    label: "3",
    payload: payload({ imagePath, outputPath: dir, model: "after-cancel" }),
  });
  await queue.handleQueueStart();
  await queue.handleQueueCancel();
  let snapshot = await waitForQueue();
  assert.deepEqual(
    snapshot.jobs.slice(-2).map((j) => j.status),
    ["cancelled", "pending"],
  );
  await queue.handleQueueStart();
  snapshot = await waitForQueue();
  assert.equal(snapshot.jobs.at(-1).status, "done");
});

test("queued images respect the overwrite setting", async () => {
  const dir = makeDir("overwrite");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  const output = path.join(dir, "a_upscayl_4x_keep.png");
  fs.writeFileSync(output, "existing");
  const job = payload({ imagePath, outputPath: dir, model: "keep" });

  const kept = await runQueued("image", { ...job, overwrite: false });
  assert.equal(kept.status, "done");
  assert.equal(fs.readFileSync(output, "utf8"), "existing");

  await runQueued("image", job);
  assert.notEqual(fs.readFileSync(output, "utf8"), "existing");
});

test("queued folders run twice for double upscale and clean up", async () => {
  const input = makeDir("folder-in");
  const output = makeDir("folder-out");
  await makeImage(path.join(input, "a.png"));
  const job = await runQueued(
    "batch",
    payload({
      batchFolderPath: input,
      outputPath: output,
      model: "twice",
      doubleUpscale: true,
    }),
  );
  assert.equal(job.status, "done", job.error);
  const calls = upscaylCalls().filter((args) => args.includes("twice"));
  assert.equal(calls.length, 2);
  assert.equal(
    calls[1][calls[1].indexOf("-i") + 1],
    calls[0][calls[0].indexOf("-o") + 1],
  );
  assert.ok(fs.existsSync(path.join(job.outputPath, "a.png")));
  assert.ok(!fs.existsSync(path.join(output, ".upscayl-tmp")));
});

test("folder upscale copies metadata across formats, only to new files", async () => {
  const input = makeDir("meta-in");
  const output = makeDir("meta-out");
  const { exiftool } = await import("exiftool-vendored");
  const source = path.join(input, "photo.jpg");
  await makeImage(source);
  await exiftool.write(
    source,
    { Artist: "Tester" },
    {
      writeArgs: ["-overwrite_original"],
    },
  );
  const resultDir = path.join(output, "upscayl_png_meta_4x");
  fs.mkdirSync(resultDir);
  const old = await makeImage(path.join(resultDir, "older.png"));
  const oldBytes = fs.readFileSync(old);

  // Rewrites the image as a real PNG so the result carries no metadata.
  await batchUpscayl(
    null,
    payload({
      batchFolderPath: input,
      outputPath: output,
      model: "meta",
      copyMetadata: true,
    }),
  );
  await waitFor(() => count(ELECTRON_COMMANDS.FOLDER_UPSCAYL_DONE) > 0);
  assert.equal(count(ELECTRON_COMMANDS.METADATA_ERROR), 0);
  const tags = await exiftool.read(path.join(resultDir, "photo.png"));
  assert.equal(tags.Artist, "Tester");
  assert.deepEqual(fs.readFileSync(old), oldBytes);
});

test("writing to a finished encoder rejects instead of waiting forever", async () => {
  const child = spawn(process.execPath, ["-e", ""]);
  child.stdin.on("error", () => {});
  await new Promise((resolve) => child.on("close", resolve));
  await assert.rejects(writeBufferToStream(child.stdin, Buffer.alloc(5000)));

  const blocked = spawn(process.execPath, ["-e", "setTimeout(()=>{},9000)"]);
  blocked.stdin.on("error", () => {});
  const pending = writeBufferToStream(blocked.stdin, Buffer.alloc(5e6));
  blocked.kill();
  await assert.rejects(pending);
});

test("a stopped or failed run leaves no half finished image behind", async () => {
  const dir = makeDir("partial");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  for (const [run, name] of [
    [imageUpscayl, "a_upscayl_4x_partial.png"],
    [doubleUpscayl, "a_upscayl_4x2_partial.png"],
  ]) {
    const output = path.join(dir, name);
    await run(null, payload({ imagePath, outputPath: dir, model: "partial" }));
    await waitFor(() => fs.existsSync(output));
    await stop();
    await waitFor(() => !fs.existsSync(output));
  }
  const job = await runQueued(
    "image",
    payload({ imagePath, outputPath: dir, model: "partial-crash" }),
  );
  assert.equal(job.status, "error");
  assert.ok(!fs.existsSync(path.join(dir, "a_upscayl_4x_partial-crash.png")));
});

test("a double upscale is never mistaken for a single one", async () => {
  const dir = makeDir("double-name");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  const job = payload({ imagePath, outputPath: dir, model: "named" });
  const twice = await runQueued("double", job);
  const once = await runQueued("image", { ...job, overwrite: false });
  assert.equal(twice.status, "done", twice.error);
  assert.notEqual(once.outputPath, twice.outputPath);
  const calls = upscaylCalls().filter((args) => args.includes("named"));
  assert.equal(calls.length, 3);
});

test("rotated photos stay upright without copying other metadata", async () => {
  const dir = makeDir("rotated");
  const imagePath = path.join(dir, "phone.jpg");
  await sharp({
    create: { width: 40, height: 20, channels: 3, background: "red" },
  })
    .withMetadata({ orientation: 6 })
    .toFile(imagePath);
  for (const saveImageAs of ["png", "jpg", "webp"]) {
    const job = await runQueued(
      "image",
      payload({ imagePath, outputPath: dir, model: "turn", saveImageAs }),
    );
    assert.equal(job.status, "done", job.error);
    const { orientation } = await sharp(job.outputPath).metadata();
    assert.equal(orientation, 6, saveImageAs);
  }
});

test("no metadata process is left running", async () => {
  await load("electron/utils/copy-metadata.js").closeMetadataTool();
});
