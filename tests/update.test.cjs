const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");

const {
  buildUpdateLauncherArgs,
  buildUpdateScript,
  detectInstallKind,
  findChecksum,
  getUpdatePackage,
  mergeFileLists,
} = require("../export/common/update-helpers.js");
const installer = require("../installer/install-files.js");

test("only installations made by Setup.exe are updated with Setup.exe", () => {
  assert.equal(
    detectInstallKind(["Upscayl-Next.exe", "Uninstall Upscayl-Next.exe"]),
    "nsis",
  );
  assert.equal(
    detectInstallKind([
      "upscayl-next.exe",
      "install.json",
      "uninstall-files.txt",
    ]),
    "folder",
  );
  // v2.0.0 recorded no files, so nothing is known about its folder.
  assert.equal(
    detectInstallKind(["Upscayl-Next.exe", "install.json"]),
    "portable",
  );
  assert.equal(detectInstallKind(["Upscayl-Next.exe"]), "portable");
});

test("the app and the installer use the same file names", () => {
  assert.equal(
    detectInstallKind([installer.INSTALL_INFO_NAME, installer.FILE_LIST_NAME]),
    "folder",
  );
  const text = "\uFEFFold.dll\r\napp.exe\r\n";
  const files = ["app.exe", "resources\\x.bin"];
  assert.deepEqual(
    mergeFileLists(text, files),
    installer.mergeFileLists(text, files),
  );
});

test("the update package is verified against the published checksums", () => {
  const { zipName, zipUrl, tag } = getUpdatePackage("v2.0.3");
  assert.equal(tag, "v2.0.3");
  assert.equal(
    zipUrl,
    `https://github.com/yu7783/Upscayl-Next/releases/download/v2.0.3/${zipName}`,
  );
  const hash = "A".repeat(64);
  const sums = `${"b".repeat(64)}  other-${zipName}\r\n${hash}  ${zipName}\r\n`;
  assert.equal(findChecksum(sums, zipName), hash.toLowerCase());
  assert.equal(findChecksum(sums, "missing.zip"), null);
});

const installed =
  process.platform === "win32" &&
  spawnSync("powershell", ["-NoProfile", "-Command", "exit 0"]).status === 0;

test(
  "the update script really runs and survives the app",
  { skip: !installed && "needs Windows PowerShell" },
  async (t) => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "it's a 起動 test-"));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    const script = path.join(root, "update script.ps1");
    const marker = path.join(root, "done.txt");
    fs.writeFileSync(
      script,
      "\uFEFFStart-Sleep 1\nSet-Content -LiteralPath (Join-Path $PSScriptRoot 'done.txt') -Value ok\n",
    );
    const powershell = path.join(
      process.env.SystemRoot,
      "System32/WindowsPowerShell/v1.0/powershell.exe",
    );
    // Stands in for the app: it exits as soon as the launcher is done.
    const app = `require("child_process").spawn(process.argv[1], JSON.parse(process.argv[2]), { stdio: "ignore", windowsHide: true }).on("close", (code) => process.exit(code));`;
    const result = spawnSync(process.execPath, [
      "-e",
      app,
      powershell,
      JSON.stringify(buildUpdateLauncherArgs(powershell, script)),
    ]);
    assert.equal(result.status, 0);
    assert.ok(!fs.existsSync(marker));
    for (let i = 0; i < 100 && !fs.existsSync(marker); i++) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    assert.ok(fs.existsSync(marker));
    await new Promise((resolve) => setTimeout(resolve, 500));
  },
);

const runUpdate = (t, { lock }) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-update-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const installDir = path.join(root, "it's my app 日本語");
  const workDir = path.join(installDir, ".update");
  const write = (dir, name, text) => {
    const file = path.join(dir, ...name.split("/"));
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text);
  };
  write(installDir, "app.txt", "old");
  write(installDir, "resources/z.asar", "old");
  write(installDir, "resources/native/.venv/keep.txt", "mine");
  write(workDir, "new/app.txt", "new");
  write(workDir, "new/resources/z.asar", "new");
  write(workDir, "new/resources/added [1].bin", "new");

  const script = path.join(root, "update.ps1");
  const logPath = path.join(root, "update.log");
  fs.writeFileSync(
    script,
    "\uFEFF" +
      buildUpdateScript({
        installDir,
        stageDir: path.join(workDir, "new"),
        backupDir: path.join(workDir, "old"),
        workDir,
        exeName: "app.txt",
        version: "9.9.9",
        appPid: 2147483600,
        logPath,
        waitSeconds: 2,
        launch: false,
      }),
  );
  const locker = lock
    ? spawn("powershell", [
        "-NoProfile",
        "-Command",
        `$f=[IO.File]::Open('${path.join(installDir, lock).replace(/'/g, "''")}','Open','Read','Read'); 'ready'; Start-Sleep 60`,
      ])
    : null;
  return new Promise((resolve) => {
    const run = () => {
      const result = spawnSync(
        "powershell",
        ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
        { encoding: "utf8" },
      );
      const read = (name) => {
        const file = path.join(installDir, ...name.split("/"));
        return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : null;
      };
      const done = () =>
        resolve({
          result,
          read,
          log: fs.readFileSync(logPath, "utf8"),
          workDir,
        });
      if (!locker) return done();
      locker.once("close", done);
      locker.kill();
    };
    if (locker) locker.stdout.once("data", run);
    else run();
  });
};

test(
  "updating replaces the app files and keeps everything else",
  { skip: !installed && "needs Windows PowerShell" },
  async (t) => {
    const { read, log, workDir, result } = await runUpdate(t, {});
    assert.match(log, /Updated to 9\.9\.9/, result.stderr);
    assert.equal(read("app.txt"), "new");
    assert.equal(read("resources/z.asar"), "new");
    assert.equal(read("resources/added [1].bin"), "new");
    assert.equal(read("resources/native/.venv/keep.txt"), "mine");
    assert.ok(!fs.existsSync(workDir));
  },
);

test(
  "a failed update restores the previous version completely",
  { skip: !installed && "needs Windows PowerShell" },
  async (t) => {
    const { read, log, workDir } = await runUpdate(t, {
      lock: path.join("resources", "z.asar"),
    });
    assert.match(log, /Update failed/);
    assert.equal(read("app.txt"), "old");
    assert.equal(read("resources/z.asar"), "old");
    assert.equal(read("resources/added [1].bin"), null);
    assert.ok(!fs.existsSync(workDir));
  },
);
