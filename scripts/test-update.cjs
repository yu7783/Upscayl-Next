// Checks the packages of target/package and updates copies of a version 2
// folder with them, the way the programs already published do it: the ZIP
// updater of 2.1.2 (its own PowerShell script), its downloader (its own file
// code) and then the first start of version 3. All of it happens below
// target/upgrade-test, with its own data, %APPDATA% and %LOCALAPPDATA%; nothing
// is installed and no registry key is written.
// SPDX-License-Identifier: AGPL-3.0-only
//
//   node scripts/test-update.cjs [folder of an unpacked 2.1.2]
//
// The default folder is a build of the tag v2.1.2 in target/v212: unpack
// `git archive v2.1.2` there, then `npm ci` and `electron-builder --dir`.
// Windows only; needs the git tag v2.1.2 and node_modules (typescript).

const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const { spawn, spawnSync, execFileSync } = require("node:child_process");

const root = path.join(__dirname, "..");
const work = path.join(root, "target", "upgrade-test");
const packages = path.join(root, "target", "package");
const old =
  process.argv[2] ||
  path.join(root, "target", "v212", "dist", "win-unpacked");
const version = JSON.parse(
  fs.readFileSync(path.join(root, "package.json"), "utf8"),
).version;
const system32 = path.join(process.env.SystemRoot, "System32");
const powershell = path.join(
  system32,
  "WindowsPowerShell",
  "v1.0",
  "powershell.exe",
);

const ok = (message) => console.log(`  ok: ${message}`);
const step = (message) => console.log(`=== ${message}`);
const hash = (file, algorithm = "sha256", encoding = "hex") =>
  crypto.createHash(algorithm).update(fs.readFileSync(file)).digest(encoding);

const walk = (dir, relative = "") =>
  fs.existsSync(path.join(dir, relative))
    ? fs
        .readdirSync(path.join(dir, relative), { withFileTypes: true })
        .flatMap((entry) => {
          const name = relative ? `${relative}\\${entry.name}` : entry.name;
          return entry.isDirectory() ? walk(dir, name) : [name];
        })
    : [];
const snapshot = (dir) =>
  Object.fromEntries(
    walk(dir)
      .filter((name) => !name.startsWith(".update\\") && name !== MARKER)
      .map((name) => [name, hash(path.join(dir, name))]),
  );
const write = (dir, name, text = `the user's own file ${name}`) => {
  const file = path.join(dir, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};

// The code of the published version, not of this tree.
const fromTag = (name) =>
  execFileSync("git", ["show", `v2.1.2:${name}`], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 1 << 24,
  });
const loadOld = () => {
  const code = path.join(work, "v2-code");
  write(code, "install-files.js", fromTag("installer/install-files.js"));
  const typescript = require("typescript");
  write(
    code,
    "update-helpers.js",
    typescript.transpileModule(fromTag("common/update-helpers.ts"), {
      compilerOptions: { module: typescript.ModuleKind.CommonJS },
    }).outputText,
  );
  return {
    downloader: require(path.join(code, "install-files.js")),
    updater: require(path.join(code, "update-helpers.js")),
  };
};

/**
 * The script of 2.1.2 writes its "started" marker under this name in the
 * install folder instead of `.update\\started`: a `\\$` in its source. The
 * published app therefore waits in vain for 30 seconds and gives up, unless it
 * is closed before. What is tested here is the script, which works.
 */
const MARKER = ".update${UPDATE_STARTED_NAME}";

const userFiles = [
  "mine.txt",
  "my project\\src\\main.c",
  "日本 é.txt",
  "resources\\my notes.txt",
  "resources\\models\\my own model.bin",
  "resources\\native\\.venv\\pyvenv.cfg",
  "locales\\my own.pak",
];

/** A copy of version 2 with the user's files in it. */
const oldTree = (name) => {
  const dir = path.join(work, name);
  fs.cpSync(old, dir, { recursive: true });
  // Left by this way of building it; a release has neither.
  for (const extra of ["version", "resources\\default_app.asar"]) {
    fs.rmSync(path.join(dir, extra), { force: true });
  }
  for (const file of userFiles) write(dir, file);
  const users = Object.fromEntries(
    userFiles.map((file) => [file, hash(path.join(dir, file))]),
  );
  return { dir, users };
};

const assertUsers = ({ dir, users }) => {
  for (const [file, expected] of Object.entries(users)) {
    assert.equal(hash(path.join(dir, file)), expected, `changed: ${file}`);
  }
};

const extract = (zip, dir) => {
  fs.mkdirSync(dir, { recursive: true });
  execFileSync(path.join(system32, "tar.exe"), ["-xf", zip, "-C", dir]);
};

function checkPackages({ downloader }) {
  step("packages");
  const names = fs.readdirSync(packages);
  const zipName = `Upscayl-Next-Setup-${version}.zip`;
  const setupName = `Upscayl-Next-Setup-${version}.exe`;
  assert.deepEqual(
    names.sort(),
    ["SHA256SUMS.txt", "latest.yml", setupName, zipName].sort(),
  );
  const sums = fs.readFileSync(path.join(packages, "SHA256SUMS.txt"), "ascii");
  for (const name of [setupName, zipName, "latest.yml"]) {
    const expected = `${hash(path.join(packages, name))}  ${name}`;
    assert.ok(sums.split(/\r?\n/).includes(expected), `checksum of ${name}`);
  }
  const yml = fs.readFileSync(path.join(packages, "latest.yml"), "utf8");
  const setup = path.join(packages, setupName);
  assert.match(yml, new RegExp(`^version: ${version}$`, "m"));
  assert.ok(yml.includes(`sha512: ${hash(setup, "sha512", "base64")}`));
  assert.ok(yml.includes(`size: ${fs.statSync(setup).size}`));
  assert.ok(yml.includes(`url: ${setupName}`));
  ok("one ZIP, the Setup, latest.yml and matching checksums");

  const zip = path.join(packages, zipName);
  const entries = downloader.listZipEntries(zip, { fs });
  const listed = entries.map((entry) => entry.name.replace(/\//g, "\\"));
  for (const name of ["Upscayl-Next.exe", "resources\\app.asar"]) {
    assert.ok(listed.includes(name), `missing: ${name}`);
  }
  const forbidden =
    /(^|\\)(Uninstall Upscayl-Next\.exe|uninstall\.exe|install\.json|uninstall-files\.txt|uninstall\.ps1|vcomp140d\.dll)$|(^|\\)(\.venv|__pycache__)\\|\.pyc$/i;
  assert.deepEqual(listed.filter((name) => forbidden.test(name)), []);
  const stage = path.join(work, "extracted");
  extract(zip, stage);
  downloader.assertExtracted(stage, entries, { fs });
  const manifest = fs
    .readFileSync(path.join(stage, "resources", "upn-manifest.txt"), "utf8")
    .split(/\r?\n/)
    .filter(Boolean);
  assert.deepEqual(
    [...listed].sort(),
    manifest.filter((name) => name !== "uninstall.exe").sort(),
  );
  for (const name of [
    "resources\\bin\\upscayl-bin.exe",
    "resources\\bin\\vcomp140.dll",
    "resources\\models\\orca-sr-core-x2.bin",
    "resources\\models\\realesr-animevideov3-x2.bin",
    "resources\\models\\upscayl-standard-4x.bin",
    "resources\\native\\setup-launcher.ps1",
    "resources\\legacy-electron-files.txt",
  ]) {
    assert.ok(listed.includes(name), `missing: ${name}`);
  }
  ok(`${listed.length} entries, the same as the manifest`);
  return { zip, stage, entries, listed };
}

function downloaderInstall({ downloader }, { stage }) {
  step("the downloader of version 2 over version 2");
  const tree = oldTree("downloader");
  const installed = downloader.installTree(stage, tree.dir, { fs });
  installed.commit();
  assertUsers(tree);
  assert.equal(
    hash(path.join(tree.dir, "Upscayl-Next.exe")),
    hash(path.join(stage, "Upscayl-Next.exe")),
  );
  ok("installs, and the user's files are unchanged");
}

/** The steps of electron/commands/auto-update.ts of 2.1.2 after the download. */
function zipUpdate({ downloader, updater }, zip, name, { lock } = {}) {
  const tree = oldTree(name);
  const install = tree.dir;
  const workDir = path.join(install, ".update");
  const stageDir = path.join(workDir, "new");
  extract(zip, stageDir);
  const list = path.join(install, "uninstall-files.txt");
  fs.writeFileSync(
    list,
    "\ufeff" +
      walk(old)
        .filter((file) => file !== "version")
        .join("\r\n") +
      "\r\n",
  );
  write(
    install,
    "install.json",
    JSON.stringify({ version: "2.1.2", backendInstalled: false }),
  );
  fs.writeFileSync(
    list,
    "\ufeff" +
      updater
        .mergeFileLists(fs.readFileSync(list, "utf8"), walk(stageDir))
        .join("\r\n") +
      "\r\n",
  );
  write(
    stageDir,
    "install.json",
    JSON.stringify({ version, backendInstalled: false }),
  );
  const before = snapshot(install);
  const log = path.join(work, `${name}.log`);
  const script = path.join(work, `${name}.ps1`);
  fs.writeFileSync(
    script,
    "\ufeff" +
      updater.buildUpdateScript({
        installDir: install,
        stageDir,
        backupDir: path.join(workDir, "old"),
        workDir,
        exeName: "Upscayl-Next.exe",
        version,
        appPid: spawnSync(powershell, ["-NoProfile", "-Command", "exit"]).pid,
        logPath: log,
        waitSeconds: lock ? 3 : 60,
        launch: false,
      }),
  );
  return { tree, before, log, script };
}

const runScript = (script) =>
  execFileSync(
    powershell,
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
    { stdio: "inherit" },
  );

async function zipUpdates(oldCode, { zip, stage }) {
  step("the ZIP update of version 2 with a file in use");
  const busy = zipUpdate(oldCode, zip, "rollback", { lock: true });
  const locked = path.join(busy.tree.dir, "resources", "app.asar");
  const locker = spawn(powershell, [
    "-NoProfile",
    "-Command",
    `$f=[IO.File]::Open('${locked.replace(/'/g, "''")}','Open','Read','Read'); 'ready'; Start-Sleep 90`,
  ]);
  await new Promise((resolve) => locker.stdout.once("data", resolve));
  try {
    runScript(busy.script);
  } finally {
    const closed = new Promise((resolve) => locker.once("close", resolve));
    locker.kill();
    await closed;
  }
  assert.match(fs.readFileSync(busy.log, "utf8"), /restoring/);
  assert.deepEqual(snapshot(busy.tree.dir), busy.before);
  ok("rolled back: every file is as before");

  step("the ZIP update of version 2");
  const update = zipUpdate(oldCode, zip, "zip-update");
  runScript(update.script);
  assert.match(
    fs.readFileSync(update.log, "utf8"),
    new RegExp(`Updated to ${version.replace(/\./g, "\\.")}`),
  );
  assert.ok(!fs.existsSync(path.join(update.tree.dir, ".update")));
  assert.ok(fs.existsSync(path.join(update.tree.dir, MARKER)), "2.1.2 changed");
  assert.equal(
    hash(path.join(update.tree.dir, "Upscayl-Next.exe")),
    hash(path.join(stage, "Upscayl-Next.exe")),
  );
  assertUsers(update.tree);
  ok("updated; the user's files are unchanged");
  return update.tree;
}

/** Start version 3 from the folder and wait until it has cleaned up. */
async function firstStart(tree, name, { listed }) {
  const data = path.join(work, `${name}-data`);
  const local = path.join(work, `${name}-local`);
  write(
    data,
    "settings.json",
    JSON.stringify({ ui: { autoUpdate: "false" }, "explorer-menu": false }),
  );
  const kept = ["models\\custom.bin", "ffmpeg\\ffmpeg.exe", "queue.json.keep"];
  for (const file of kept) write(data, file);
  write(data, "updates\\old.zip");
  write(local, "upscayl-next-updater\\old.exe");
  const environment = {
    ...process.env,
    UPN_DATA_DIR: data,
    APPDATA: path.join(work, `${name}-appdata`),
    LOCALAPPDATA: local,
  };
  const exe = path.join(tree.dir, "Upscayl-Next.exe");

  const cli = spawnSync(exe, ["--cli", "--version"], {
    env: environment,
    encoding: "utf8",
    timeout: 60000,
  });
  assert.equal(cli.status, 0, cli.stderr);
  assert.equal(cli.stdout.trim(), `upscayl-next v${version} (Orion)`);
  ok(`--cli --version prints ${cli.stdout.trim()}`);

  const app = spawn(exe, [], { env: environment, stdio: "ignore" });
  let exited = null;
  app.once("exit", (code) => (exited = code));
  const settings = path.join(data, "settings.json");
  const done = () =>
    fs.readFileSync(settings, "utf8").includes("cleanup-version");
  const deadline = Date.now() + 90000;
  while (!done() && exited === null && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  const finished = done();
  // The process started above and its WebView2 children, nothing else.
  spawnSync(path.join(system32, "taskkill.exe"), [
    "/PID",
    String(app.pid),
    "/T",
    "/F",
  ]);
  const logs = walk(data)
    .filter((file) => file.endsWith(".log"))
    .map((file) => fs.readFileSync(path.join(data, file), "utf8"))
    .join("\n");
  assert.ok(finished, `no clean up (exit code ${exited})\n${logs}`);

  const rest = new Set(walk(tree.dir));
  const expected = new Set([
    ...listed,
    ...userFiles,
    ...["install.json", "uninstall-files.txt", MARKER].filter((file) =>
      rest.has(file),
    ),
  ]);
  assert.deepEqual(
    [...rest].filter((file) => !expected.has(file)),
    [],
    "files of version 2 are left",
  );
  assert.deepEqual(
    [...expected].filter((file) => !rest.has(file)),
    [],
    "files are missing",
  );
  assertUsers(tree);
  for (const file of kept) assert.ok(fs.existsSync(path.join(data, file)), file);
  assert.ok(!fs.existsSync(path.join(data, "updates")));
  assert.ok(!fs.existsSync(path.join(local, "upscayl-next-updater")));
  ok("only files of version 2 are gone; data and the user's files stay");
}

async function main() {
  assert.ok(
    fs.existsSync(path.join(old, "resources", "app.asar")),
    `no unpacked version 2 in ${old}`,
  );
  fs.rmSync(work, { recursive: true, force: true, maxRetries: 10 });
  fs.mkdirSync(work, { recursive: true });
  const oldCode = loadOld();
  const built = checkPackages(oldCode);
  downloaderInstall(oldCode, built);
  const updated = await zipUpdates(oldCode, built);
  step("first start of version 3 in the updated folder");
  await firstStart(updated, "folder", built);
  step("first start after unpacking the ZIP over version 2 by hand");
  const portable = oldTree("portable");
  extract(built.zip, portable.dir);
  await firstStart(portable, "portable", built);
  console.log("All update tests passed.");
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
