const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");

const root = path.join(__dirname, "..");
const installer = require("../installer/install-files.js");
const afterPack = require("../build/after-pack.js");
const { buildUpdateScript } = require("../export/common/update-helpers.js");

const windows = process.platform === "win32";
const read = (file) => fs.readFileSync(path.join(root, file), "utf8");

// Everything that is deleted here lies in a folder made for the test.
const sandbox = (t) => {
  const base = process.env.UPN_TEST_DIR || os.tmpdir();
  const dir = fs.mkdtempSync(path.join(base, "upn fixes "));
  t.after(() =>
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10 }),
  );
  return dir;
};
const write = (dir, name, text = name) => {
  const file = path.join(dir, ...name.split(/[\\/]/));
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};
const files = (dir) =>
  fs.existsSync(dir) ? installer.listRelativeFiles(dir, { fs }).sort() : [];

const findMakensis = () => {
  const cache = path.join(
    process.env.LOCALAPPDATA ?? "",
    "electron-builder",
    "Cache",
  );
  if (!windows || !fs.existsSync(cache)) return null;
  const found = fs
    .readdirSync(cache, { recursive: true })
    .find((name) => /nsis[^\\]*\\makensis\.exe$/i.test(name));
  return found ? path.join(cache, found) : null;
};
const makensis = findMakensis();

const compileHarness = (dir, listed) => {
  write(dir, "list.nsh", afterPack.buildFileList(listed));
  write(dir, "new-uninstaller.bin", "new uninstaller");
  write(
    dir,
    "harness.nsi",
    `
Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "${dir}\\harness.exe"
!define UPN_EXE "App.exe"
!define UPN_UNINSTALLER "Uninstall App.exe"
!define UPN_SUBDIR "App"
!define UNINSTALLER_OUT_FILE "${dir}\\new-uninstaller.bin"
!include "${root}\\build\\upn-files.nsh"
!include "${dir}\\list.nsh"
!insertmacro upnInstallerFunctions
!insertmacro upnUninstallerFunctions

Section
  \${GetParameters} $R0
  ClearErrors
  \${GetOptions} $R0 "/check=" $R1
  \${IfNot} \${Errors}
    StrCpy $INSTDIR $R1
    Call UpnMakeSafeDir
    Pop $1
    FileOpen $2 "$EXEDIR\\result.txt" w
    FileWrite $2 "$1|$INSTDIR"
    FileClose $2
    Return
  \${EndIf}
  ClearErrors
  \${GetOptions} $R0 "/old=" $R1
  \${IfNot} \${Errors}
    Push $R1
    Call UpnReplaceOldUninstaller
    Return
  \${EndIf}
  WriteUninstaller "$EXEDIR\\remove.exe"
SectionEnd

Section "un.Uninstall"
  \${GetParameters} $R0
  ClearErrors
  \${GetOptions} $R0 "/BLOCK" $R1
  \${IfNot} \${Errors}
    ; A backup that cannot be made half way through the update.
    InitPluginsDir
    CreateDirectory "$PLUGINSDIR\\old-install"
    FileOpen $2 "$PLUGINSDIR\\old-install\\z.dat" w
    FileClose $2
  \${EndIf}
  ClearErrors
  \${GetOptions} $R0 "/UPDATE" $R1
  \${If} \${Errors}
    !insertmacro upnRemoveAll
  \${Else}
    !insertmacro upnRemoveForUpdate
  \${EndIf}
  !insertmacro upnRemoveFolders
SectionEnd
`,
  );
  const result = spawnSync(
    makensis,
    ["/WX", "/V2", "/INPUTCHARSET", "UTF8", path.join(dir, "harness.nsi")],
    { encoding: "utf8" },
  );
  assert.equal(result.status, 0, result.stdout + result.stderr);
  return path.join(dir, "harness.exe");
};

// NSIS wants _?= unquoted and last, /check= takes the rest of the line.
const runNsis = (exe, args) =>
  spawnSync(exe, args, { windowsVerbatimArguments: true }).status;

const listed = [
  "App.exe",
  "Uninstall App.exe",
  "resources\\app.asar",
  "resources\\native\\upscayl_native\\main.py",
  "resources\\$odd [1].txt",
  "z.dat",
  "gone.dll",
];
const foreign = [
  "mine.txt",
  "project\\code.c",
  "resources\\models\\my-model.bin",
];
const makeInstall = (dir) => {
  for (const name of listed) if (name !== "gone.dll") write(dir, name);
  for (const name of foreign) write(dir, name);
  write(dir, "resources\\native\\upscayl_native\\__pycache__\\main.pyc");
  write(dir, "resources\\native\\.venv\\pyvenv.cfg");
  write(dir, "resources\\native\\.venv\\Lib\\x.py");
};

const nsisSkip = !makensis && "needs makensis from the electron-builder cache";

test(
  "NSIS only installs into new, empty or own folders",
  { skip: nsisSkip },
  (t) => {
    const dir = sandbox(t);
    const exe = compileHarness(dir, listed);
    const check = (target) => {
      assert.equal(runNsis(exe, ["/S", `/check=${target}`]), 0);
      return fs.readFileSync(path.join(dir, "result.txt"), "latin1");
    };
    const at = (name) => path.join(dir, name);

    assert.equal(check(at("new")), `0|${at("new")}`);
    fs.mkdirSync(at("empty"));
    assert.equal(check(at("empty")), `0|${at("empty")}`);
    write(at("own"), "App.exe");
    write(at("own"), "Uninstall App.exe");
    write(at("own"), "mine.txt");
    assert.equal(check(at("own")), `0|${at("own")}`);
    // The reported case: a folder of that name full of the user's files.
    write(at("git\\App"), "App.exe");
    assert.equal(check(at("git\\App")), `0|${at("git\\App\\App")}`);
    write(at("taken"), "x");
    write(at("taken\\App"), "y");
    assert.equal(check(at("taken") + "\\"), `1|${at("taken\\App")}`);
});

test(
  "NSIS update removes nothing when a file is busy",
  { skip: nsisSkip },
  async (t) => {
    const dir = sandbox(t);
    const exe = compileHarness(dir, listed);
    assert.equal(runNsis(exe, ["/S"]), 0);
    const remove = path.join(dir, "remove.exe");
    const install = path.join(dir, "install");
    makeInstall(install);
    const before = files(install);

    const locked = path.join(install, "z.dat");
    const locker = spawn(installer.powershellPath(), [
      "-NoProfile",
      "-Command",
      `$f=[IO.File]::Open(${"'"}${installer.escapePowerShell(locked)}','Open','Read','Read'); 'ready'; Start-Sleep 60`,
    ]);
    await new Promise((resolve) => locker.stdout.once("data", resolve));
    const busy = runNsis(remove, ["/S", "/UPDATE", `_?=${install}`]);
    const closed = new Promise((resolve) => locker.once("close", resolve));
    locker.kill();
    await closed;
    assert.notEqual(busy, 0);
    assert.deepEqual(files(install), before);

    // Failing after most files were moved away: they all come back.
    assert.notEqual(
      runNsis(remove, ["/S", "/BLOCK", "/UPDATE", `_?=${install}`]),
      0,
    );
    assert.deepEqual(files(install), before);
  },
);

test(
  "old whole-folder uninstallers are replaced before an update",
  { skip: nsisSkip },
  (t) => {
    const dir = sandbox(t);
    const exe = compileHarness(dir, listed);
    const uninstaller = (name) =>
      fs.readFileSync(path.join(dir, name, "Uninstall App.exe"), "utf8");
    write(path.join(dir, "old"), "Uninstall App.exe", "old");
    write(path.join(dir, "current"), "Uninstall App.exe", "current");
    write(path.join(dir, "current"), "resources\\uninstall-manifest.txt");
    for (const name of ["old", "current"]) {
      assert.equal(runNsis(exe, ["/S", `/old=${path.join(dir, name)}`]), 0);
    }
    assert.equal(uninstaller("old"), "new uninstaller");
    assert.equal(uninstaller("current"), "current");
  },
);

test("the packed file list covers the app and what is added later", async (t) => {
  const dir = sandbox(t);
  const appOutDir = path.join(dir, "app");
  write(appOutDir, "Upscayl-Next.exe");
  write(appOutDir, "resources\\app.asar");
  await afterPack.default({
    electronPlatformName: "win32",
    appOutDir,
    packager: {
      buildResourcesDir: dir,
      appInfo: { productFilename: "Upscayl-Next" },
    },
  });
  const nsh = fs.readFileSync(path.join(dir, "uninstall-files.nsh"), "utf8");
  for (const name of [
    "Upscayl-Next.exe",
    "resources\\app.asar",
    "resources\\elevate.exe",
    "resources\\app-update.yml",
    "Uninstall Upscayl-Next.exe",
    afterPack.MANIFEST,
  ]) {
    assert.ok(nsh.includes(`\${OP} "${name}"`), name);
  }
  assert.ok(fs.existsSync(path.join(appOutDir, afterPack.MANIFEST)));
  assert.equal(
    require("../package.json").build.afterPack,
    "./build/after-pack.js",
  );
});

test("Setup runs the backend as the user, never silently or elevated", () => {
  const nsh = read("build/installer.nsh");
  assert.match(nsh, /ExecShellAsUser\} \$2 "\$0"/);
  assert.doesNotMatch(nsh, /nsExec|RMDir \/r|"powershell\.exe"/);
  assert.match(
    nsh,
    /\$\{IfNot\} \$\{Silent\}\s+\$\{AndIf\} \$InstallNativeBackend/,
  );
  for (const file of ["native/setup.ps1", "native/setup-launcher.ps1"]) {
    assert.doesNotMatch(read(file), /RunAs/);
  }
});

test(
  "junctions on the way are followed and never deleted",
  { skip: !windows },
  (t) => {
    const dir = sandbox(t);
    const real = path.join(dir, "real");
    write(real, "keep.txt");
    const link = path.join(dir, "link");
    fs.symlinkSync(real, link, "junction");

    installer.ensureDirectory(path.join(link, "sub"), { fs });
    installer.ensureDirectory(link, { fs });
    assert.ok(fs.lstatSync(link).isSymbolicLink());

    const source = path.join(dir, "source");
    write(source, "sub\\new.txt");
    installer.installTree(source, link, { fs }).commit();
    assert.ok(fs.lstatSync(link).isSymbolicLink());
    assert.deepEqual(files(real), ["keep.txt", "sub\\new.txt"]);

    // A file of the package where the installation has a link to a folder.
    const other = path.join(dir, "other");
    write(other, "link");
    assert.throws(
      () => installer.installTree(other, dir, { fs }),
      /link to a folder/,
    );
    assert.ok(fs.lstatSync(link).isSymbolicLink());

    const dangling = path.join(dir, "dangling");
    fs.symlinkSync(path.join(dir, "missing"), dangling, "junction");
    assert.throws(
      () => installer.ensureDirectory(dangling, { fs }),
      /broken link/,
    );
    write(dir, "file");
    assert.throws(() =>
      installer.ensureDirectory(path.join(dir, "file", "x"), { fs }),
    );
  },
);

test("only folders made for a failed installation are removed", (t) => {
  const dir = sandbox(t);
  const target = path.join(dir, "new", "App");
  const created = installer.ensureDirectory(target, { fs });
  assert.deepEqual(created, [path.join(dir, "new"), target]);
  installer.removeCreatedFolders(created, { fs });
  assert.ok(!fs.existsSync(path.join(dir, "new")));
  assert.ok(fs.existsSync(dir));

  // Already there, or filled by somebody else in the meantime: stays.
  assert.deepEqual(installer.ensureDirectory(dir, { fs }), []);
  const again = installer.ensureDirectory(target, { fs });
  write(path.join(dir, "new"), "mine.txt");
  installer.removeCreatedFolders(again, { fs });
  assert.deepEqual(files(path.join(dir, "new")), ["mine.txt"]);
  assert.ok(!fs.existsSync(target));

  const main = read("installer/main.js");
  assert.match(main, /const created = ensureDirectory\(installDir\);/);
  assert.match(main, /removeCreatedFolders\(created, \{ fs \}\)/);
});

test("a failed overwrite restores the previous installation", (t) => {
  const dir = sandbox(t);
  const install = path.join(dir, "install");
  write(install, "a.txt", "old");
  write(install, "mine.txt", "mine");
  write(install, "was-file", "old");
  const source = path.join(dir, "source");
  write(source, "a.txt", "new");
  write(source, "added\\b.txt", "new");
  write(source, "was-file\\c.txt", "new");
  write(source, "z.txt", "new");
  const before = files(install);
  const failing = {
    ...fs,
    copyFileSync(from, to) {
      if (to.endsWith("z.txt")) throw new Error("disk full");
      fs.copyFileSync(from, to);
    },
  };
  assert.throws(
    () => installer.installTree(source, install, { fs: failing }),
    /disk full/,
  );
  assert.deepEqual(files(install), before);
  assert.equal(fs.readFileSync(path.join(install, "a.txt"), "utf8"), "old");
  assert.ok(!fs.existsSync(path.join(install, "added")));

  const tree = installer.installTree(source, install, { fs });
  assert.deepEqual(tree.rollback(), []);
  assert.deepEqual(files(install), before);
});

test("extracted files are compared with the ZIP's list", async (t) => {
  const yazl = require("yazl");
  const dir = sandbox(t);
  const zipPath = path.join(dir, "p.zip");
  const zip = new yazl.ZipFile();
  zip.addBuffer(Buffer.from("12345"), "resources/app.asar");
  zip.addBuffer(Buffer.from("x"), "日本.txt");
  zip.end();
  await new Promise((resolve) =>
    zip.outputStream.pipe(fs.createWriteStream(zipPath)).on("close", resolve),
  );
  const entries = installer.listZipEntries(zipPath, { fs });
  assert.deepEqual(entries, [
    { name: "resources/app.asar", size: 5 },
    { name: "日本.txt", size: 1 },
  ]);
  const out = path.join(dir, "out");
  write(out, "resources\\app.asar", "12345");
  write(out, "日本.txt", "x");
  installer.assertExtracted(out, entries, { fs });
  write(out, "resources\\app.asar", "123");
  assert.throws(
    () => installer.assertExtracted(out, entries, { fs }),
    /incomplete/,
  );
  // A failed tool is not accepted however complete its folder looks.
  assert.doesNotMatch(read("installer/main.js"), /reported an error, but/);
});

test("the installer notices running tools of the folder", (t) => {
  const dir = sandbox(t);
  write(dir, "resources\\bin\\upscayl-bin.exe");
  write(dir, "resources\\native\\.venv\\Scripts\\python.exe");
  assert.equal(installer.isAppRunning(dir, { fs }), false);
  for (const tool of ["upscayl-bin.exe", "python.exe"]) {
    const busy = {
      ...fs,
      openSync(file, flags) {
        if (file.endsWith(tool)) {
          throw Object.assign(new Error("busy"), { code: "EBUSY" });
        }
        return fs.openSync(file, flags);
      },
    };
    assert.equal(installer.isAppRunning(dir, { fs: busy }), true, tool);
  }
});

test(
  "typographic quotes stay inside PowerShell strings",
  { skip: !windows },
  (t) => {
    const odd = "a'b\u2018c\u2019d\u201Ae\u201Bf";
    const dir = sandbox(t);
    const script = buildUpdateScript({
      installDir: odd,
      stageDir: odd,
      backupDir: odd,
      workDir: odd,
      exeName: odd,
      version: odd,
      appPid: 1,
      logPath: odd,
      failureMessage: odd,
    });
    write(dir, "update.ps1", "\ufeff" + script);
    write(
      dir,
      "uninstall.ps1",
      "\ufeff" + installer.buildUninstallerScript(odd),
    );
    write(
      dir,
      "echo.ps1",
      `\ufeff[IO.File]::WriteAllText((Join-Path $PSScriptRoot 'out.txt'), '${installer.escapePowerShell(odd)}')`,
    );
    const powershell = (...args) =>
      spawnSync(installer.powershellPath(), ["-NoProfile", ...args], {
        encoding: "utf8",
      });
    powershell(
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      path.join(dir, "echo.ps1"),
    );
    assert.equal(fs.readFileSync(path.join(dir, "out.txt"), "utf8"), odd);

    const scripts = [
      path.join(dir, "update.ps1"),
      path.join(dir, "uninstall.ps1"),
      path.join(root, "native", "setup.ps1"),
      path.join(root, "native", "setup-launcher.ps1"),
    ];
    for (const file of scripts) {
      const result = powershell(
        "-Command",
        `$e=$null; [void][System.Management.Automation.Language.Parser]::ParseFile('${installer.escapePowerShell(file)}',[ref]$null,[ref]$e); $e | Out-String; exit $e.Count`,
      );
      assert.equal(result.status, 0, `${file}\n${result.stdout}`);
    }
  },
);

test("a failed update starts the old version and says so", () => {
  const script = buildUpdateScript({
    installDir: "i",
    stageDir: "s",
    backupDir: "b",
    workDir: "w",
    exeName: "e",
    version: "1",
    appPid: 1,
    logPath: "l",
    failureMessage: "did not work",
  });
  assert.ok(script.indexOf("\\started'") < script.indexOf("Wait-Process"));
  assert.match(script, /if \(\$failed\).*did not work/);
  const update = read("electron/commands/auto-update.ts");
  assert.match(
    update,
    /await ensurePackage\([^)]*\);\s+await runTool\(systemTool\("tar\.exe"\)/,
  );
  assert.match(update, /await waitForFile\(/);
});

test("weights are only used with their SHA-256", (t) => {
  const python = require("../export/electron/utils/find-executable.js");
  const exe = python.findExecutable(windows ? "python" : "python3");
  if (!exe || spawnSync(exe, ["--version"]).status !== 0)
    return t.skip("no python");
  const dir = sandbox(t);
  const code = `
import hashlib, sys, urllib.request
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import face_restore as f
f.CACHE_DIR = Path(sys.argv[2])
weight = ("w/model.pth", "https://example.invalid/m", hashlib.sha256(b"good").hexdigest())
served = [b"evil"]
urllib.request.urlretrieve = lambda url, path: Path(path).write_bytes(served[0])
try:
    f.ensure_weight(weight)
    raise SystemExit("accepted a wrong download")
except RuntimeError:
    pass
assert list((f.CACHE_DIR / "w").iterdir()) == []
served[0] = b"good"
assert f.ensure_weight(weight).read_bytes() == b"good"
(f.CACHE_DIR / "w" / "model.pth").write_bytes(b"evil")
assert f.ensure_weight(weight).read_bytes() == b"good"
`;
  const result = spawnSync(
    exe,
    ["-B", "-c", code, path.join(root, "native", "upscayl_native"), dir],
    { encoding: "utf8" },
  );
  assert.equal(result.status, 0, result.stderr);
});

test("Python packages are pinned", () => {
  for (const file of [
    "native/requirements.txt",
    "native/requirements-face.txt",
  ]) {
    for (const line of read(file).split(/\r?\n/)) {
      if (line && !line.startsWith("#")) assert.match(line, /^[\w-]+==[\d.]+$/);
    }
  }
});

test("releases are version checked and built without write access", () => {
  const workflow = read(".github/workflows/build-windows.yml");
  const [build, release] = workflow.split(/\r?\n  release:\r?\n/);
  assert.doesNotMatch(build, /contents: write/);
  assert.match(build, /-cne \$tag/);
  assert.doesNotMatch(release, /npm |checkout/);
  assert.match(release, /REPLACE_PUBLISHED -ne "true"/);
  for (const name of ["build-windows", "engine", "stale"]) {
    for (const [, ref] of read(`.github/workflows/${name}.yml`).matchAll(
      /uses: (\S+)/g,
    )) {
      assert.match(ref, /@[0-9a-f]{40}$/);
    }
  }
});

test("Windows tools are started by their full path", () => {
  for (const file of [
    "electron/commands/explorer-menu.ts",
    "electron/commands/auto-update.ts",
    "installer/main.js",
  ]) {
    assert.doesNotMatch(read(file), /["'](reg|powershell|tar)\.exe["'],?\s*\[/);
  }
});
