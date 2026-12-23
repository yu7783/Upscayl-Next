const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const sharp = require("sharp");
const isolatedEnv = require("./helpers/isolated-env.js");

const { mapBatchOutputs } = require("../export/common/batch-output-helpers.js");
const { isSafeExternalUrl } = require("../export/common/external-url.js");
const {
  buildVideoEncodeArgs,
} = require("../export/common/video-upscayl-helpers.js");
const { isUpscalerError } = require("../export/common/upscaler-output.js");
const {
  findVideoStream,
  isEmptyTrimRange,
} = require("../export/common/video-upscayl-helpers.js");
const { parseCliArgs } = require("../export/common/cli-parser.js");
const installer = require("../installer/install-files.js");

const makeTemp = (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-hardening-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
};

test("mapBatchOutputs follows the naming of upscayl-bin", () => {
  assert.deepEqual(
    mapBatchOutputs(
      ["b.JPG", "a.png", "a.jpg", "notes.txt", "x.y.webp"],
      "png",
    ),
    [
      { input: "a.jpg", output: "a.png" },
      { input: "a.png", output: "a.png.png" },
      { input: "b.JPG", output: "b.png" },
      { input: "x.y.webp", output: "x.y.png" },
    ],
  );
});

test("names containing error words are not mistaken for errors", () => {
  for (const text of [
    "🚨 Error: Couldn't read the image 'a.png'!",
    "vkAllocateMemory failed -2",
    "RuntimeError: size mismatch",
    "layer load_model 3 conv failed",
  ]) {
    assert.ok(isUpscalerError(text), text);
  }
  for (const text of [
    "Model: C:\\models\\Error\\failed-model.pth",
    "Failed photos\\Error.png -> Error_upscayl.png Successful",
    "12.50%",
  ]) {
    assert.ok(!isUpscalerError(text), text);
  }
});

test("an empty time range is refused instead of processing everything", () => {
  const empty = (startSeconds, endSeconds) =>
    isEmptyTrimRange({ startSeconds, endSeconds, duration: 60 });
  assert.ok(empty(30, 10));
  assert.ok(empty(60, null));
  assert.ok(empty(5, 5));
  assert.ok(!empty(null, null));
  assert.ok(!empty(5, 999));
  assert.ok(!isEmptyTrimRange({ startSeconds: 5, duration: 0 }));
});

test("cover images are not treated as the video", () => {
  const video = { codec_type: "video", width: 1920 };
  assert.equal(
    findVideoStream([
      { codec_type: "video", width: 300, disposition: { attached_pic: 1 } },
      { codec_type: "audio" },
      video,
    ]),
    video,
  );
});

test("the CLI reports invalid values instead of ignoring them", () => {
  const errors = (...args) => parseCliArgs(["video", ...args]).errors.length;
  assert.equal(errors("--quality", "best"), 1);
  assert.equal(errors("--fps-mult", "3"), 1);
  assert.equal(errors("--scale", "big", "--compression", "x"), 2);
  assert.equal(errors("--start", "abc"), 1);
  assert.equal(errors("--quality", "high", "--start", "1:30", "-s", "2"), 0);
});

test("the installer notices a running app", (t) => {
  const dir = makeTemp(t);
  assert.equal(installer.isAppRunning(dir, { fs }), false);
  const exe = path.join(dir, "Upscayl-Next.exe");
  fs.writeFileSync(exe, "");
  assert.equal(installer.isAppRunning(dir, { fs }), false);
  const busy = { closeSync() {}, openSync() { throw Object.assign(new Error(), { code: "EBUSY" }); } };
  assert.equal(installer.isAppRunning(dir, { fs: busy }), true);
});

test("only web and mail links are opened externally", () => {
  assert.ok(isSafeExternalUrl("https://github.com/"));
  assert.ok(isSafeExternalUrl("mailto:a@example.com"));
  for (const url of [
    "file:///C:/Windows/calc.exe",
    "smb://host/x",
    "ms-settings:",
    "nope",
  ]) {
    assert.ok(!isSafeExternalUrl(url), url);
  }
});

test("interpolated encodes request an exact frame count", () => {
  const args = buildVideoEncodeArgs({
    fpsRational: "30/1",
    inputVideo: "in.mp4",
    outputFile: "out.mp4",
    ffmpegInterpolateFps: "60/1",
    interpolatedFrameCount: 300,
  });
  assert.equal(args[args.indexOf("-frames:v") + 1], "300");
  assert.match(args[args.indexOf("-vf") + 1], /tpad=.*,minterpolate=/);
});

test("installer never installs directly into a foreign folder", (t) => {
  const dir = makeTemp(t);
  const resolve = (target) => installer.resolveInstallTarget(target, { fs });
  assert.equal(resolve(dir), path.join(dir, "Upscayl-Next"));
  assert.equal(
    resolve(path.join(dir, "Upscayl-Next")),
    path.join(dir, "Upscayl-Next"),
  );
  fs.mkdirSync(path.join(dir, "resources"));
  fs.writeFileSync(path.join(dir, "Upscayl-Next.exe"), "");
  fs.writeFileSync(path.join(dir, "resources", "app.asar"), "");
  assert.equal(resolve(dir), dir);
});

test("installer records its files and merges earlier lists", (t) => {
  const dir = makeTemp(t);
  fs.mkdirSync(path.join(dir, "resources"));
  fs.writeFileSync(path.join(dir, "app.exe"), "");
  fs.writeFileSync(path.join(dir, "resources", "x.bin"), "");
  const files = installer.listRelativeFiles(dir, { fs });
  assert.deepEqual(files.sort(), ["app.exe", "resources\\x.bin"]);
  assert.deepEqual(
    installer.mergeFileLists("\uFEFFold.dll\r\napp.exe\r\n", files),
    ["app.exe", "old.dll", "resources\\x.bin"],
  );
});

// Windows runs the uninstaller with its built-in "powershell".
for (const powershell of ["pwsh", "powershell"]) {
  const installed =
    spawnSync(powershell, ["-NoProfile", "-Command", "exit 0"]).status === 0;
  test(
    `uninstalling keeps files the user put into the folder (${powershell})`,
    { skip: installed ? false : "not installed" },
    (t) => {
      const dir = path.join(makeTemp(t), "it's my app 日本語");
      const write = (name) => {
        const file = path.join(dir, ...name.split("/"));
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, "x");
      };
      [
        "Upscayl-Next.exe",
        "resources/app.asar",
        "resources/bin/日本.dll",
      ].forEach(write);
      const files = installer.listRelativeFiles(dir, { fs });
      write("precious.txt");
      write("resources/mine/photo.png");
      write("resources/native/.venv/lib/site.py");
      fs.writeFileSync(path.join(dir, "..", "outside.txt"), "x");
      fs.writeFileSync(
        path.join(dir, installer.FILE_LIST_NAME),
        "\uFEFF" + [...files, "..\\outside.txt"].join("\r\n"),
      );

      const run = () => {
        const script = path.join(dir, "..", "remove.ps1");
        fs.writeFileSync(script, "\uFEFF" + installer.buildRemovalScript(dir));
        return spawnSync(
          powershell,
          ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
          { encoding: "utf8" },
        );
      };
      const result = run();
      assert.equal(result.status, 0, result.stderr);
      assert.deepEqual(installer.listRelativeFiles(dir, { fs }).sort(), [
        "precious.txt",
        "resources\\mine\\photo.png",
      ]);
      assert.ok(!fs.existsSync(path.join(dir, "resources", "bin")));
      assert.ok(!fs.existsSync(path.join(dir, "resources", "native", ".venv")));
      assert.ok(fs.existsSync(path.join(dir, "..", "outside.txt")));

      // Without a file list nothing may be deleted.
      assert.equal(run().status, 1);
      assert.ok(fs.existsSync(path.join(dir, "precious.txt")));
    },
  );
}

test(
  "CLI honours --overwrite, --double and --face-restore",
  {
    skip: process.platform === "win32" ? "needs a shell script binary" : false,
  },
  async (t) => {
    const dir = makeTemp(t);
    const log = path.join(dir, "calls.log");
    const bin = path.join(dir, "upscayl-bin");
    const fake = path.join(__dirname, "helpers", "fake-upscayl.js");
    fs.writeFileSync(
      bin,
      `#!/bin/sh\nexec "${process.execPath}" "${fake}" "$@"\n`,
    );
    // Stands in for Python: reports GFPGAN as installed and "restores" a file.
    const python = path.join(dir, "python");
    fs.writeFileSync(
      python,
      '#!/bin/sh\nif [ "$2" = "--check" ]; then echo "{\\"available\\": true}"; exit 0; fi\nprintf restored > "$5"\n',
    );
    fs.chmodSync(bin, 0o755);
    fs.chmodSync(python, 0o755);

    const input = path.join(dir, "in");
    const output = path.join(dir, "out");
    fs.mkdirSync(input);
    for (const name of ["a.jpg", "b.png"]) {
      await sharp({
        create: { width: 8, height: 8, channels: 3, background: "red" },
      }).toFile(path.join(input, name));
    }
    const cli = (...args) => {
      fs.writeFileSync(log, "");
      const result = spawnSync(
        process.execPath,
        [
          path.join(__dirname, "..", "export", "cli", "upscayl-cli.js"),
          ...args,
        ],
        {
          encoding: "utf8",
          env: isolatedEnv(dir, {
            UPSCAYL_BIN: bin,
            UPSCAYL_PYTHON: python,
            FAKE_UPSCAYL_LOG: log,
          }),
        },
      );
      const calls = fs.readFileSync(log, "utf8").split("\n").filter(Boolean);
      return { ...result, calls: calls.length };
    };

    const batch = ["batch", "-i", input, "-o", output];
    assert.equal(cli(...batch, "--double").calls, 2);
    assert.deepEqual(fs.readdirSync(output).sort(), ["a.png", "b.png"]);
    assert.equal(cli(...batch).calls, 0);
    assert.equal(cli(...batch, "--overwrite").calls, 1);

    // Only the missing image is processed; the other result is untouched.
    fs.rmSync(path.join(output, "a.png"));
    fs.writeFileSync(path.join(output, "b.png"), "keep");
    assert.equal(cli(...batch).calls, 1);
    assert.ok(fs.existsSync(path.join(output, "a.png")));
    assert.equal(fs.readFileSync(path.join(output, "b.png"), "utf8"), "keep");

    const image = [
      "image",
      "-i",
      path.join(input, "a.jpg"),
      "-o",
      output,
      "-m",
      "m",
    ];
    const restored = cli(...image, "--face-restore");
    assert.equal(restored.status, 0, restored.stderr);
    const result = path.join(output, "a_upscayl_4x_m.png");
    assert.equal(fs.readFileSync(result, "utf8"), "restored");
    assert.equal(cli(...image).calls, 0);

    const compare = cli(
      "compare",
      "-i",
      path.join(input, "a.jpg"),
      "-o",
      output,
      "--models",
      "x,y",
      "--double",
    );
    assert.equal(compare.calls, 4);
    assert.equal(
      cli("video", "-i", "a", "-o", "b", "--face-restore").status,
      2,
    );
  },
);
