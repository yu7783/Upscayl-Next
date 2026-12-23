const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const sharp = require("sharp");
const {
  root,
  events,
  waitFor,
  load,
  upscaylCalls,
} = require("./helpers/main-process.js");
const isolatedEnv = require("./helpers/isolated-env.js");

const { ELECTRON_COMMANDS } = load("common/electron-commands.js");
const { mapBatchOutputs, stagedInputNames } = load("common/batch-output-helpers.js");
const getDirectoryFromPath = load("common/get-directory-from-path.js").default;
const decodePath = load("common/decode-path.js").default;
const { buildBlendOutputPath } = load("common/blend-helpers.js");
const { parseCliArgs } = load("common/cli-parser.js");
const resolveOutput = (...args) =>
  load("electron/utils/output-index.js").resolveOutput(...args);
const comic = load("electron/utils/comic-archive.js");
const batchUpscayl = load("electron/commands/batch-upscayl.js").default;
const imageUpscayl = load("electron/commands/image-upscayl.js").default;
const multiModel = load("electron/commands/multi-model-upscayl.js").default;
const queue = load("electron/commands/job-queue.js");
const doubleUpscayl = load("electron/commands/double-upscayl.js").default;

const makeDir = (...parts) => {
  const dir = path.join(root, ...parts);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
};
const makeImage = async (file, red = 200, size = 8) => {
  const format = /\.jpe?g$/i.test(file) ? "jpeg" : "png";
  await sharp({
    create: { width: size, height: size, channels: 3, background: { r: red, g: 0, b: 0 } },
  })
    .toFormat(format)
    .toFile(file);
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
  overwrite: false,
  ...extra,
});
const roiPayload = { models: ["fake"], roi: { x: 0, y: 0, width: 100, height: 100 } };
const count = (channel) => events.filter((e) => e.channel === channel).length;
const last = (channel) =>
  events.filter((e) => e.channel === channel).at(-1)?.payload;

test("decodePath keeps percent sequences and roots are not cut off", () => {
  assert.equal(path.basename(decodePath("x/a%20b.png")), "a%20b.png");
  assert.equal(getDirectoryFromPath("D:\\a.png"), "D:\\");
  assert.equal(getDirectoryFromPath("/a.png"), "/");
  assert.equal(getDirectoryFromPath("\\\\server\\share\\a.png"), "\\\\server\\share");
  assert.equal(getDirectoryFromPath(""), "");
  assert.equal(getDirectoryFromPath("a.png"), "");
});

test("no two inputs of a folder map to one output", () => {
  for (const names of [
    ["a.jpg", "a.k.jpg", "a.png"],
    ["A.jpg", "a.png"],
    ["a.jpg", "a.png", "a.png.jpg"],
  ]) {
    const outputs = mapBatchOutputs(names, "png").map((o) => o.output.toLowerCase());
    assert.equal(new Set(outputs).size, names.length, names.join());
    const staged = stagedInputNames(names, "png");
    // The staged stems are what the binary names the results after.
    assert.deepEqual(
      mapBatchOutputs(names, "png").map((o) => o.output),
      mapBatchOutputs(names, "png").map(
        (o) => `${path.parse(staged.get(o.input)).name}.png`,
      ),
    );
  }
  // Folders without a problem keep their names and are not staged.
  assert.equal(stagedInputNames(["a.jpg", "a.png", "b.png"], "png"), null);
});

test("a batch with colliding names writes one result per input", async () => {
  for (const names of [
    ["a.jpg", "a.k.jpg", "a.png"],
    ["B.jpg", "b.png"],
  ]) {
    const input = makeDir("collide", names.join("_"), "in");
    const out = makeDir("collide", names.join("_"), "out");
    for (const [i, name] of names.entries()) {
      await makeImage(path.join(input, name), 40 + i * 80);
    }
    await batchUpscayl(null, payload({ batchFolderPath: input, outputPath: out }));
    const result = path.join(out, "upscayl_png_fake_4x");
    const outputs = mapBatchOutputs(names, "png");
    assert.equal(fs.readdirSync(result).length, names.length);
    for (const { input: name, output } of outputs) {
      const red = async (file) => (await sharp(file).stats()).channels[0].mean;
      assert.ok(
        Math.abs((await red(path.join(result, output))) - (await red(path.join(input, name)))) < 8,
        `${name} -> ${output}`,
      );
    }
  }
});

test("a batch never writes into its source folder", async () => {
  const out = makeDir("overwrite");
  const input = makeDir("overwrite", "upscayl_png_fake_4x");
  await makeImage(path.join(input, "a.png"));
  const errors = count(ELECTRON_COMMANDS.UPSCAYL_ERROR);
  const calls = upscaylCalls().length;
  await batchUpscayl(null, payload({ batchFolderPath: input, outputPath: out }));
  assert.equal(count(ELECTRON_COMMANDS.UPSCAYL_ERROR), errors + 1);
  assert.match(last(ELECTRON_COMMANDS.UPSCAYL_ERROR), /source folder/);
  assert.equal(upscaylCalls().length, calls);
});

test("another source with the same name does not get the old result", async () => {
  const out = makeDir("index", "out");
  const first = await makeImage(path.join(makeDir("index", "1"), "p.png"), 10);
  const second = await makeImage(path.join(makeDir("index", "2"), "p.png"), 250);
  const run = async (imagePath) => {
    const done = count(ELECTRON_COMMANDS.UPSCAYL_DONE);
    await imageUpscayl(null, payload({ imagePath, outputPath: out }));
    await waitFor(() => count(ELECTRON_COMMANDS.UPSCAYL_DONE) > done);
    return last(ELECTRON_COMMANDS.UPSCAYL_DONE);
  };
  const a = await run(first);
  const b = await run(second);
  assert.equal(path.basename(b), "p_upscayl_4x_fake (1).png");
  const calls = upscaylCalls().length;
  assert.equal(await run(first), a);
  assert.equal(await run(second), b);
  assert.equal(upscaylCalls().length, calls);

  // The other two commands follow the same record.
  await multiModel(null, payload({ imagePath: second, outputPath: out, models: ["fake"] }));
  assert.equal(last(ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_DONE).results[0].outputPath, b);
  await queue.handleQueueAdd(null, {
    type: "image",
    label: "p",
    payload: payload({ imagePath: second, outputPath: out }),
  });
  await queue.handleQueueStart();
  let job;
  await waitFor(() => {
    queue.handleQueueGet().then((s) => (job = s.jobs.at(-1)));
    return job?.status === "done";
  });
  assert.equal(job.outputPath, b);
});

test("output index: results without a record and damaged files", () => {
  const dir = makeDir("index-unit");
  const source = path.join(dir, "s.png");
  const base = path.join(dir, "r.png");
  fs.writeFileSync(source, "s");
  fs.writeFileSync(base, "old");
  fs.writeFileSync(path.join(dir, "output-index.json"), "{broken");
  assert.deepEqual(
    [resolveOutput(dir, base, source, false).file, resolveOutput(dir, base, source, false).reuse],
    [base, true],
  );
  assert.equal(
    resolveOutput(dir, base, source, false, { reuseUnrecorded: false }).file,
    path.join(dir, "r (1).png"),
  );
  assert.equal(resolveOutput(dir, base, source, true).reuse, false);
});

test("queued jobs keep warnings and stay done", async () => {
  const input = makeDir("warn");
  await makeImage(path.join(input, "a.png"));
  fs.writeFileSync(path.join(input, "broken.cbz"), "not a zip");
  await queue.handleQueueAdd(null, {
    type: "batch",
    label: "warn",
    payload: payload({ batchFolderPath: input, outputPath: makeDir("warn-out") }),
  });
  await queue.handleQueueStart();
  let job;
  await waitFor(() => {
    queue.handleQueueGet().then((s) => (job = s.jobs.at(-1)));
    return job?.label === "warn" && job.status === "done";
  });
  assert.match(job.warnings.join("\n"), /broken\.cbz/);
});

test("blend names keep Japanese labels apart", () => {
  const name = (labelA) =>
    buildBlendOutputPath({
      outputDir: "o",
      separator: "/",
      baseName: "写真",
      labelA,
      labelB: 'x<y>:"z. ',
      alphaPercent: 50,
      saveImageAs: "png",
    });
  assert.notEqual(name("元画像"), name("拡大"));
  assert.equal(name("元画像"), "o/写真_blend_元画像_50_x-y-z_50.png");
});

test("the parser rejects missing and out of range values", () => {
  const errors = (...args) => parseCliArgs(["image", ...args]).errors.length;
  for (const flag of ["-i", "-m", "--models-dir", "-j", "-g", "--width", "--search", "--a"]) {
    assert.equal(errors(flag), 1, flag);
    assert.equal(errors(flag, "--tta"), 1, flag);
  }
  assert.equal(errors("--model="), 1);
  for (const args of [
    ["-c", "101"],
    ["-c", "x"],
    ["-t", "8"],
    ["--alpha", "-5"],
    ["--face-strength", "200"],
    ["--width", "1.5"],
    ["-j", "fast"],
  ]) {
    assert.equal(errors(...args), 1, args.join(" "));
  }
  assert.equal(parseCliArgs(["image", "-g", "-1"]).gpuId, "-1");
});

test("comic archives are limited and leave no half written file", async () => {
  const yazl = require("yazl");
  const dir = makeDir("cbz");
  const source = path.join(dir, "book.cbz");
  const zip = new yazl.ZipFile();
  zip.addBuffer(await sharp({ create: { width: 4, height: 4, channels: 3, background: "red" } }).png().toBuffer(), "1.png");
  zip.addBuffer(Buffer.alloc(100000), "extra.bin");
  zip.end();
  await require("node:stream/promises").pipeline(zip.outputStream, fs.createWriteStream(source));

  const target = path.join(dir, "out.cbz");
  const write = (upscaled) =>
    comic.writeUpscaledComic({ source, target, upscaled, format: "png" });
  await assert.rejects(write(new Map([["1.png", path.join(dir, "missing.png")]])));
  assert.ok(!fs.existsSync(`${target}.part`) && !fs.existsSync(target));

  const limit = comic.COMIC_LIMITS.entryBytes;
  comic.COMIC_LIMITS.entryBytes = 1000;
  try {
    await assert.rejects(write(new Map()), /too much data/);
    assert.ok(!fs.existsSync(`${target}.part`) && !fs.existsSync(target));
  } finally {
    comic.COMIC_LIMITS.entryBytes = limit;
  }
  await write(new Map());
  assert.ok(fs.statSync(target).size > 0);
});

// The command line, with the stand-in for upscayl-bin.
const cliFixture = () => {
  const dir = makeDir(`cli-${Math.random().toString(36).slice(2)}`);
  // Models without NCNN files go to the Python worker, so the fake models get
  // files to stay with the binary.
  const native = path.join(__dirname, "helpers", "fake-upscayl.js");
  const preload = path.join(dir, "preload.cjs");
  // Redirect the spawn of upscayl-bin to the stand-in.
  fs.writeFileSync(
    preload,
    `const cp = require("node:child_process");
const spawn = cp.spawn;
cp.spawn = (bin, args, options) =>
  String(bin).endsWith("fake-bin")
    ? spawn(process.execPath, [${JSON.stringify(native)}, ...args], options)
    : spawn(bin, args, options);
`,
  );
  const bin = path.join(dir, "fake-bin");
  fs.writeFileSync(bin, "");
  const models = makeDir(path.relative(root, dir), "models");
  for (const model of ["fake", "crash", "partial-crash"]) {
    fs.writeFileSync(path.join(models, `${model}.param`), "");
    fs.writeFileSync(path.join(models, `${model}.bin`), "");
  }
  const log = path.join(dir, "calls.log");
  const run = (...args) => {
    fs.writeFileSync(log, "");
    const result = spawnSync(
      process.execPath,
      [
        "-r",
        preload,
        path.join(__dirname, "..", "export", "cli", "upscayl-cli.js"),
        ...args,
        "--models-dir",
        models,
      ],
      {
        encoding: "utf8",
        env: isolatedEnv(dir, { UPSCAYL_BIN: bin, FAKE_UPSCAYL_LOG: log }),
      },
    );
    const calls = fs
      .readFileSync(log, "utf8")
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line));
    return { ...result, calls };
  };
  return { dir, run };
};

test("CLI: failed runs leave nothing that would be skipped", async () => {
  const { dir, run } = cliFixture();
  const input = await makeImage(path.join(dir, "a.png"));
  const out = path.join(dir, "out");
  for (const model of ["partial-crash", "crash"]) {
    const result = run("image", "-i", input, "-o", out, "-m", model);
    assert.equal(result.status, 1, result.stderr);
    assert.deepEqual(fs.readdirSync(out), []);
  }
  // An old result must not count as the new one.
  assert.equal(run("batch", "-i", dir, "-o", out, "-m", "fake").status, 0);
  const failed = run("batch", "-i", dir, "-o", out, "-m", "partial-crash", "--overwrite");
  assert.equal(failed.status, 1);
  assert.deepEqual(fs.readdirSync(out), ["a.png"]);
  assert.ok((await sharp(path.join(out, "a.png")).metadata()).width);
});

test("CLI: --double --width, own name per source and the source folder", async () => {
  const { dir, run } = cliFixture();
  const one = await makeImage(path.join(makeDir(path.relative(root, dir), "1"), "p.png"), 10);
  const two = await makeImage(path.join(makeDir(path.relative(root, dir), "2"), "p.png"), 250);
  const out = path.join(dir, "out");
  const args = (input) => ["image", "-i", input, "-o", out, "-m", "fake", "--double", "--width", "64"];
  const first = run(...args(one));
  assert.equal(first.status, 0, first.stderr);
  assert.deepEqual(first.calls.map((c) => c.includes("-w")), [false, true]);
  assert.equal(run(...args(two)).calls.length, 2);
  assert.equal(run(...args(one)).calls.length, 0);
  assert.deepEqual(fs.readdirSync(out).sort(), [
    "p_upscayl_64px_x2_fake (1).png",
    "p_upscayl_64px_x2_fake.png",
  ]);
  const same = run("batch", "-i", out, "-o", out, "-m", "fake");
  assert.equal(same.status, 1);
  assert.match(same.stderr, /source folder/);
});

test("CLI blend keeps the EXIF orientation of the photo", async () => {
  const { dir, run } = cliFixture();
  const photo = path.join(dir, "photo.jpg");
  await sharp({ create: { width: 16, height: 8, channels: 3, background: "red" } })
    .jpeg()
    .withMetadata({ orientation: 6 })
    .toFile(photo);
  const out = path.join(dir, "out");
  const result = run("blend", "--a", photo, "--b", photo, "-o", out, "-f", "jpg");
  assert.equal(result.status, 0, result.stderr);
  const [file] = fs.readdirSync(out);
  assert.equal((await sharp(path.join(out, file)).metadata()).orientation, 6);
});

test("16-bit greyscale is not clipped to white by the Python backend", (t) => {
  const script = `
import sys, types, importlib.util, os
sys.modules["torch"] = types.ModuleType("torch")
sys.modules["torch"].Tensor = object
import numpy as np
from PIL import Image
spec = importlib.util.spec_from_file_location("image_ops", sys.argv[1])
ops = importlib.util.module_from_spec(spec); spec.loader.exec_module(ops)
path = os.path.join(sys.argv[2], "g.png")
Image.fromarray(np.full((4, 4), 32896, dtype=np.uint16)).save(path)
print(ops.load_image(path)[0].getpixel((0, 0)))
`;
  const result = spawnSync(
    "python",
    ["-c", script, path.join(__dirname, "..", "native", "upscayl_native", "image_ops.py"), makeDir("py")],
    { encoding: "utf8" },
  );
  if (result.error || /No module named/.test(result.stderr)) {
    t.skip("Python with Pillow and numpy is not available");
    return;
  }
  assert.equal(result.stdout.trim(), "(128, 128, 128)", result.stderr);
});

test("a command that cannot prepare its image reports one error and ends its job", async () => {
  const dir = makeDir("prepare");
  // Big enough for a preview region.
  const imagePath = await makeImage(path.join(dir, "a.png"), 200, 32);
  const roi = load("electron/commands/roi-upscayl.js").default;
  const { hasActiveJobs } = load("electron/utils/job-context.js");
  const make = fs.mkdtempSync;
  fs.mkdtempSync = (prefix, ...rest) => {
    if (/upscayl-(alpha|roi)-/.test(prefix)) throw new Error("disk full");
    return make(prefix, ...rest);
  };
  try {
    for (const run of [imageUpscayl, doubleUpscayl, multiModel, roi]) {
      const errors = count(ELECTRON_COMMANDS.UPSCAYL_ERROR);
      await run(null, payload({ ...roiPayload, imagePath, outputPath: dir, overwrite: true })).catch(() => {});
      assert.equal(count(ELECTRON_COMMANDS.UPSCAYL_ERROR), errors + 1, run.name);
      assert.equal(hasActiveJobs(), false, run.name);
    }
  } finally {
    fs.mkdtempSync = make;
  }
});

test("a synchronous spawn exception ends the job with one error", async () => {
  const dir = makeDir("spawn");
  const imagePath = await makeImage(path.join(dir, "a.png"));
  const { hasActiveJobs } = load("electron/utils/job-context.js");
  // Relative, so that the stub of the helper is returned.
  const spawner = require("../export/electron/utils/spawn-upscayl.js");
  const original = spawner.spawnUpscayl;
  spawner.spawnUpscayl = () => {
    throw new Error("spawn EINVAL");
  };
  try {
    for (const run of [imageUpscayl, doubleUpscayl]) {
      const errors = count(ELECTRON_COMMANDS.UPSCAYL_ERROR);
      await run(null, payload({ imagePath, outputPath: dir, overwrite: true })).catch(() => {});
      assert.equal(count(ELECTRON_COMMANDS.UPSCAYL_ERROR), errors + 1, run.name);
      assert.match(last(ELECTRON_COMMANDS.UPSCAYL_ERROR), /EINVAL/);
      assert.equal(hasActiveJobs(), false, run.name);
    }
  } finally {
    spawner.spawnUpscayl = original;
  }
});

test("results for a closed window are dropped", async () => {
  const dir = makeDir("destroyed");
  // Big enough for a preview region.
  const imagePath = await makeImage(path.join(dir, "a.png"), 200, 32);
  const roi = load("electron/commands/roi-upscayl.js").default;
  const { hasActiveJobs } = load("electron/utils/job-context.js");
  const window = require("../export/electron/main-window.js").getMainWindow();
  const { send } = window.webContents;
  let closed = false;
  let late = 0;
  window.isDestroyed = () => closed;
  window.webContents.send = (...args) => {
    if (!closed) return send(...args);
    late += 1;
    throw new TypeError("Object has been destroyed");
  };
  try {
    for (const run of [imageUpscayl, doubleUpscayl, multiModel, roi]) {
      closed = false;
      const calls = upscaylCalls().length;
      const running = run(null, payload({ ...roiPayload, imagePath, outputPath: dir, model: "slow", models: ["slow"], overwrite: true }));
      await waitFor(() => upscaylCalls().length > calls);
      closed = true;
      await running;
      await waitFor(() => !hasActiveJobs());
      await new Promise((resolve) => setTimeout(resolve, 200));
      assert.equal(late, 0, run.name);
    }
  } finally {
    window.isDestroyed = () => false;
    window.webContents.send = send;
  }
});

test("a new ROI preview removes the folder of the previous one", async () => {
  const dir = makeDir("roi");
  const imagePath = await makeImage(path.join(dir, "a.png"), 200, 32);
  const roi = load("electron/commands/roi-upscayl.js").default;
  const run = async () => {
    await roi(null, payload({ ...roiPayload, imagePath }));
    return path.dirname(last(ELECTRON_COMMANDS.ROI_UPSCAYL_DONE).cropInputPath);
  };
  const first = await run();
  assert.ok(fs.existsSync(first));
  const second = await run();
  await waitFor(() => !fs.existsSync(first), 3000);
  assert.ok(fs.existsSync(second));
});

test("unread output of the worker does not block it", async () => {
  const native = makeDir("native", "upscayl_native");
  // Node stands in for Python and is far chattier than a pipe can hold. It
  // writes synchronously, as Python does.
  fs.writeFileSync(
    path.join(native, "__main__.py"),
    "const b = Buffer.alloc(65536, 120); for (let i = 0; i < 128; i++) require('fs').writeSync(1, b);",
  );
  process.env.UPSCAYL_PYTHON = process.execPath;
  // Absolute, so that the real module is loaded and not the stub.
  const { spawnUpscayl } = load("electron/utils/spawn-upscayl.js");
  const child = spawnUpscayl(["-n", "model.pth", "-m", root], () => {});
  let timer;
  try {
    const code = await new Promise((resolve) => {
      child.process.on("close", resolve);
      timer = setTimeout(() => resolve("blocked"), 8000);
    });
    assert.equal(code, 0);
  } finally {
    clearTimeout(timer);
    child.kill();
    delete process.env.UPSCAYL_PYTHON;
  }
});

test("a batch double upscale applies the width in the last pass only", async () => {
  const input = makeDir("batch-width", "in");
  await makeImage(path.join(input, "a.png"));
  const calls = upscaylCalls().length;
  await batchUpscayl(null, payload({ batchFolderPath: input, outputPath: makeDir("batch-width", "out"), doubleUpscale: true, useCustomWidth: true, customWidth: "64", scale: "2" }));
  const passes = upscaylCalls().slice(calls);
  assert.deepEqual(passes.map((args) => args.includes("-w")), [false, true]);
  assert.ok(!passes[0].includes("-s"));
});

test("CLI batch: same names from another folder get their own results", async () => {
  const { dir, run } = cliFixture();
  const folder = (name) => makeDir(path.relative(root, dir), name);
  const one = folder("one");
  const two = folder("two");
  await makeImage(path.join(one, "p.png"), 10);
  await makeImage(path.join(two, "p.png"), 250);
  // Its own result must not be taken by the numbered name of "p".
  await makeImage(path.join(two, "p (1).png"), 120);
  const out = path.join(dir, "out");
  const batch = (input) => run("batch", "-i", input, "-o", out, "-m", "fake");
  assert.equal(batch(one).status, 0);
  const second = batch(two);
  assert.equal(second.status, 0, second.stderr);
  assert.deepEqual(fs.readdirSync(out).sort(), ["p (1).png", "p (2).png", "p.png"]);
  const red = async (name) => (await sharp(path.join(out, name)).stats()).channels[0].mean;
  assert.ok((await red("p.png")) < 40);
  assert.ok(Math.abs((await red("p (1).png")) - 120) < 8);
  assert.ok((await red("p (2).png")) > 220);
  assert.equal(batch(two).calls.length, 0);
  assert.equal(batch(one).calls.length, 0);
});

/** A CLI run with stand-ins for every program it starts. */
const stubbedCli = (args, { env = {}, preload }) => {
  const dir = makeDir(`stub-${Math.random().toString(36).slice(2)}`);
  const file = path.join(dir, "preload.cjs");
  fs.writeFileSync(file, preload(dir));
  const result = spawnSync(
    process.execPath,
    ["-r", file, path.join(__dirname, "..", "export", "cli", "upscayl-cli.js"), ...args],
    { encoding: "utf8", timeout: 60000, env: isolatedEnv(dir, env) },
  );
  return { ...result, dir };
};

test("CLI video fails when a frame was not upscaled", () => {
  const dir = makeDir("video-frames");
  const video = path.join(dir, "v.mp4");
  const out = path.join(dir, "out");
  const tools = ["fake-ffmpeg", "fake-ffprobe", "fake-bin"].map((name) => path.join(dir, name));
  for (const file of [video, ...tools]) fs.writeFileSync(file, "x");
  // Extracts two frames or writes the video; upscales only the first frame.
  const ffmpeg = path.join(dir, "ffmpeg.cjs");
  fs.writeFileSync(ffmpeg, `const fs=require("fs");const out=process.argv.at(-1);
if(out.includes("%08d")) for(const n of [1,2]) fs.writeFileSync(out.replace("%08d","0000000"+n),"frame");
else fs.writeFileSync(out,"video");`);
  const upscaler = path.join(dir, "upscaler.cjs");
  fs.writeFileSync(upscaler, `const fs=require("fs"),path=require("path");const a=process.argv;
const out=a[a.indexOf("-o")+1];fs.writeFileSync(path.join(out,"frame_00000001.jpg"),"up");`);
  const result = stubbedCli(["video", "-i", video, "-o", out, "-m", "digital-art-4x"], {
    env: { FFMPEG_PATH: tools[0], FFPROBE_PATH: tools[1], UPSCAYL_BIN: tools[2] },
    preload: () => `const cp=require("node:child_process");const {spawn,spawnSync}=cp;
const scripts={"fake-ffmpeg":${JSON.stringify(ffmpeg)},"fake-bin":${JSON.stringify(upscaler)}};
cp.spawn=(bin,args,o)=>{const k=Object.keys(scripts).find((n)=>String(bin).endsWith(n));
return k?spawn(process.execPath,[scripts[k],...args],o):spawn(bin,args,o);};
cp.spawnSync=(bin,args,o)=>String(bin).endsWith("fake-ffprobe")?{status:0,stdout:JSON.stringify({streams:[{codec_type:"video",avg_frame_rate:"5/1",width:8,height:8}],format:{duration:"0.4"}})}:spawnSync(bin,args,o);`,
  });
  assert.equal(result.status, 1, result.stdout);
  assert.match(result.stderr, /1 of 2 frames/);
  assert.deepEqual(fs.readdirSync(out), []);
});

test("CLI looks for Python in the documented order", { skip: process.platform !== "win32" }, async () => {
  const dir = makeDir("python-order");
  const input = await makeImage(path.join(dir, "a.png"));
  const file = (...parts) => {
    const target = path.join(dir, ...parts);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, "");
    return target;
  };
  const explicit = file("explicit", "python.exe");
  const venv = file("resources", "native", ".venv", "Scripts", "python.exe");
  const local = file("local", "Upscayl-Next", "native", ".venv", "Scripts", "python.exe");
  const inPath = file("path", "python.exe");
  const bin = file("fake-bin");
  const used = (env) => {
    const result = stubbedCli(["image", "-i", input, "-o", path.join(dir, "out"), "-m", "model.pth"], {
      env: { UPSCAYL_BIN: bin, UPSCAYL_PYTHON: "", LOCALAPPDATA: path.join(dir, "local"), Path: path.dirname(inPath), PATH: path.dirname(inPath), ...env },
      preload: (stubDir) => `const cp=require("node:child_process");const fs=require("fs");const {spawn,spawnSync}=cp;
process.resourcesPath=${JSON.stringify(path.join(dir, "resources"))};
const isPython=(b)=>/python|^py/i.test(require("path").basename(String(b)));
cp.spawnSync=(b,a,o)=>isPython(b)?{status:0,stdout:""}:spawnSync(b,a,o);
cp.spawn=(b,a,o)=>{if(!isPython(b))return spawn(b,a,o);fs.writeFileSync(${JSON.stringify(path.join(stubDir, "used"))},String(b));return spawn(process.execPath,["-e","process.exit(1)"],o);};`,
    });
    const log = path.join(result.dir, "used");
    assert.ok(fs.existsSync(log), result.stderr);
    return fs.readFileSync(log, "utf8").toLowerCase();
  };
  assert.equal(used({ UPSCAYL_PYTHON: explicit }), explicit.toLowerCase());
  assert.equal(used({}), venv.toLowerCase());
  fs.rmSync(venv);
  assert.equal(used({}), local.toLowerCase());
  fs.rmSync(local);
  assert.equal(used({}), inPath.toLowerCase());
});

test("a transparent colour of a 16-bit image stays transparent", (t) => {
  const script = `
import sys, types, importlib.util, os, struct, zlib
sys.modules["torch"] = types.ModuleType("torch")
sys.modules["torch"].Tensor = object
import numpy as np
from PIL import Image
spec = importlib.util.spec_from_file_location("image_ops", sys.argv[1])
ops = importlib.util.module_from_spec(spec); spec.loader.exec_module(ops)
path = os.path.join(sys.argv[2], "t.png")
# Written by hand: not every Pillow can save a tRNS colour with 16 bits.
def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
rows = [(1000, 32896), (32896, 32896)]
pixels = b"".join(b"\\0" + struct.pack(">2H", *row) for row in rows)
open(path, "wb").write(b"\\x89PNG\\r\\n\\x1a\\n" + chunk(b"IHDR", struct.pack(">2I5B", 2, 2, 16, 0, 0, 0, 0))
    + chunk(b"tRNS", struct.pack(">H", 1000)) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
rgb, alpha = ops.load_image(path)
print(rgb.getpixel((1, 1)), alpha.getpixel((0, 0)), alpha.getpixel((1, 1)))
`;
  const result = spawnSync(
    "python",
    ["-c", script, path.join(__dirname, "..", "native", "upscayl_native", "image_ops.py"), makeDir("py-trns")],
    { encoding: "utf8" },
  );
  if (result.error || /No module named/.test(result.stderr)) {
    t.skip("Python with Pillow and numpy is not available");
    return;
  }
  assert.equal(result.stdout.trim(), "(128, 128, 128) 0 255", result.stderr);
});
