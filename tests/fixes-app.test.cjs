const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const Module = require("node:module");
const os = require("node:os");
const path = require("node:path");

const root = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-fixes-app-"));
const startDirectory = process.cwd();
process.on("exit", () => {
  process.chdir(startDirectory);
  try {
    fs.rmSync(root, { recursive: true, force: true });
  } catch {}
});

const compiled = path.join(__dirname, "..", "export");
const sent = [];
const opened = [];
const ipcCalls = [];
let exposed;
let trashError;
const window = {
  destroyed: false,
  isDestroyed() {
    return this.destroyed;
  },
  get webContents() {
    if (this.destroyed) throw new TypeError("Object has been destroyed");
    return { send: (channel, payload) => sent.push({ channel, payload }) };
  },
};

const electron = {
  app: { getPath: () => root, getAppPath: () => root, on() {} },
  shell: {
    openPath: async (value) => opened.push(value),
    showItemInFolder() {},
    trashItem: async (file) => {
      if (trashError) throw new Error(trashError);
      fs.renameSync(file, `${file}.trashed`);
    },
  },
  contextBridge: { exposeInMainWorld: (_name, api) => (exposed = api) },
  ipcRenderer: {
    send: (channel) => ipcCalls.push(channel),
    invoke: async (channel) => ipcCalls.push(channel),
    on: (channel) => ipcCalls.push(channel),
    removeListener() {},
  },
  webUtils: {},
};
const log = { log() {}, warn() {}, error() {}, info() {} };

const originalLoad = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === "electron") return electron;
  if (request === "electron-log") return log;
  if (request.endsWith("/main-window")) {
    return { getMainWindow: () => window };
  }
  return originalLoad.call(this, request, parent, isMain);
};

const load = (file) => require(path.join(compiled, file));
const { findExecutable, systemTool } = load("electron/utils/find-executable.js");
const logit = load("electron/utils/logit.js").default;
const jobs = load("electron/utils/job-context.js");
const runAll = load("common/run-all.js").default;
const openFolder = load("electron/commands/open-folder.js").default;
const pasteImage = load("electron/commands/paste-image.js").default;
const { handleTrashMultiModelFiles } = load(
  "electron/commands/multi-model-manage.js",
);
const { useSafeWorkingDirectory } = load("electron/utils/opened-paths.js");
const { parseFrontMatter } = load("common/front-matter.js");
const addToAverage = load("common/average-duration.js").default;
const recipes = load("common/recipe-helpers.js");
const { ELECTRON_COMMANDS } = load("common/electron-commands.js");

const folder = (name) => {
  const directory = path.join(root, name);
  fs.mkdirSync(directory, { recursive: true });
  return directory;
};
const withPath = (value, run) => {
  const before = process.env.PATH;
  process.env.PATH = value;
  try {
    return run();
  } finally {
    process.env.PATH = before;
  }
};

test("findExecutable only uses absolute PATH entries", () => {
  const bin = folder("bin dir");
  const planted = folder("planted");
  const file = process.platform === "win32" ? "tool.exe" : "tool";
  for (const directory of [bin, planted]) {
    fs.writeFileSync(path.join(directory, file), "x", { mode: 0o755 });
  }
  process.chdir(planted);
  try {
    const relative = ["", ".", "..", path.relative(planted, bin)];
    assert.equal(
      withPath(relative.join(path.delimiter), () => findExecutable("tool")),
      null,
    );
    // Quotes around an entry are stripped.
    assert.equal(
      withPath(`.${path.delimiter}"${bin}"`, () => findExecutable("tool")),
      path.join(bin, file),
    );
  } finally {
    process.chdir(startDirectory);
  }
  assert.equal(findExecutable(path.join(bin, file)), path.join(bin, file));
  assert.equal(findExecutable(path.join(bin, "missing")), null);
  assert.match(systemTool("taskkill.exe"), /\\System32\\taskkill\.exe$/);
});

test("logging never throws once the window is destroyed", () => {
  sent.length = 0;
  logit("alive");
  assert.equal(sent.length, 1);
  window.destroyed = true;
  try {
    assert.doesNotThrow(() => logit("quitting"));
  } finally {
    window.destroyed = false;
  }
  assert.equal(sent.length, 1);
});

test("quitting kills every child and runs every step", () => {
  const originalLog = log.log;
  log.log = () => {
    throw new Error("log failed");
  };
  let killed = 0;
  const job = jobs.startJob("interactive");
  const child = () => ({
    process: { once() {} },
    kill: () => Boolean((killed += 1)),
  });
  job.track(child());
  job.track(child());
  job.onFinish(() => {
    throw new Error("clean up failed");
  });
  const other = jobs.startJob("queue");
  other.track(child());
  const errors = [];
  let ran = 0;
  try {
    runAll(
      [
        jobs.stopAllJobs,
        () => {
          throw new Error("step failed");
        },
        () => (ran += 1),
      ],
      (error) => errors.push(error.message),
    );
  } finally {
    log.log = originalLog;
  }
  assert.equal(killed, 3);
  assert.equal(ran, 1);
  assert.deepEqual(errors, ["step failed"]);
});

test("only existing folders are opened", async () => {
  const file = path.join(folder("open"), "program.bat");
  fs.writeFileSync(file, "x");
  await openFolder(null, file);
  await openFolder(null, path.join(root, "nothing"));
  await openFolder(null, { path: root });
  await openFolder(null, path.dirname(file));
  assert.deepEqual(opened, [path.dirname(file)]);
});

test("a pasted image stays in the output folder and replaces nothing", async () => {
  const output = folder("paste");
  const paste = async (name) => {
    sent.length = 0;
    await pasteImage(null, {
      name,
      path: output,
      extension: "png",
      encodedBuffer: Buffer.from("new").toString("base64"),
    });
    return sent.filter((event) => event.channel !== ELECTRON_COMMANDS.LOG)[0];
  };
  fs.writeFileSync(path.join(output, "a.png"), "old");
  const saved = await paste("..\\..\\a.png");
  assert.equal(saved.channel, ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_SUCCESS);
  assert.equal(saved.payload, path.join(output, "a-2.png"));
  assert.equal(fs.readFileSync(path.join(output, "a.png"), "utf8"), "old");
  assert.equal(
    (await paste("../evil.bat")).channel,
    ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_ERROR,
  );
  assert.equal(
    (await paste("x.exe:y.png")).payload,
    path.join(output, "x.exe_y.png"),
  );
});

test("discarding never deletes for good and takes names literally", async () => {
  const output = folder("trash");
  const literal = path.join(output, "a%20b.png");
  fs.writeFileSync(literal, "x");
  fs.writeFileSync(path.join(output, "a b.png"), "other");
  const directory = folder("trash/sub.png");

  trashError = "file is in use";
  let result = await handleTrashMultiModelFiles(null, {
    filePaths: [literal],
  });
  assert.deepEqual(result.failed, [{ path: literal, error: "file is in use" }]);
  assert.equal(fs.existsSync(literal), true);

  trashError = undefined;
  result = await handleTrashMultiModelFiles(null, {
    filePaths: [literal, directory],
  });
  assert.deepEqual(result.trashed, [literal]);
  assert.equal(result.failed[0].path, directory);
  assert.equal(fs.existsSync(path.join(output, "a b.png")), true);
});

test("the page can only use the channels of the app", () => {
  load("electron/preload.js");
  ipcCalls.length = 0;
  assert.throws(() => exposed.send("other", 1), /Unknown channel/);
  assert.throws(() => exposed.invoke("other"), /Unknown channel/);
  assert.throws(() => exposed.on("other", () => {}), /Unknown channel/);
  exposed.send(ELECTRON_COMMANDS.STOP);
  exposed.invoke("get-app-version");
  assert.deepEqual(ipcCalls, [ELECTRON_COMMANDS.STOP, "get-app-version"]);
});

test("the safe working directory is created and entered", () => {
  const directory = path.join(root, "user", "data");
  try {
    useSafeWorkingDirectory(directory);
    assert.equal(fs.realpathSync(process.cwd()), fs.realpathSync(directory));
  } finally {
    process.chdir(startDirectory);
  }
});

test("news front matter is read without running anything", () => {
  globalThis.newsRan = false;
  const evil = '---js\n{ version: (globalThis.newsRan = true) }\n---\nbody';
  assert.deepEqual(parseFrontMatter(evil), { data: {}, content: evil });
  assert.equal(globalThis.newsRan, false);
  assert.deepEqual(
    parseFrontMatter(
      '---\r\ntitle: "News"\r\nversion: 2.1.1\r\ndontShow: true\r\n---\r\nText',
    ),
    {
      data: { title: "News", version: "2.1.1", dontShow: true },
      content: "Text",
    },
  );
});

test("the average counts the finished job once", () => {
  assert.equal(addToAverage(0, 1, 100), 100);
  assert.equal(addToAverage(100, 2, 200), 150);
  assert.equal(addToAverage(100, 0, 200), 200);
});

test("imported recipes get ids that can be selected and deleted", () => {
  const exported = recipes.serializeRecipes(recipes.BUILTIN_RECIPES);
  const parsed = recipes.parseRecipesJson(exported);
  const own = { ...parsed[0], id: "custom-1" };
  const result = recipes.assignRecipeIds([...parsed, own, own], []);
  const ids = result.map((r) => r.id);
  assert.equal(new Set(ids).size, ids.length);
  assert.ok(ids.every((id) => !id.startsWith("builtin-")));
  assert.equal(ids[3], "custom-1");
});

test("recipe values outside their range are replaced", () => {
  const { settings } = recipes.sanitizeRecipe({
    name: "bad",
    settings: {
      model: "..\\..\\evil",
      compareModels: ["ok-4x", "-o", "a/b"],
      scale: "400",
      tileSize: -5,
      threads: "1:1:1 -o x",
      customWidth: 1e9,
      blendSecondModel: "a|b",
      videoCodec: "x",
    },
  });
  assert.equal(settings.model, "upscayl-standard-4x");
  assert.deepEqual(settings.compareModels, ["ok-4x"]);
  assert.equal(settings.scale, "4");
  assert.equal(settings.tileSize, null);
  assert.equal(settings.threads, null);
  assert.equal(settings.customWidth, 0);
  assert.equal(settings.blendSecondModel, null);
  assert.equal(settings.videoCodec, "h264");
});

test("translations use the same placeholders as English", () => {
  const directory = path.join(__dirname, "..", "renderer", "locales");
  const flatten = (value, prefix = "") =>
    Object.entries(value).flatMap(([key, child]) =>
      typeof child === "object"
        ? flatten(child, `${prefix}${key}.`)
        : [[`${prefix}${key}`, (child.match(/\{\w+\}/g) ?? []).sort().join()]],
    );
  const read = (name) =>
    Object.fromEntries(
      flatten(JSON.parse(fs.readFileSync(path.join(directory, name), "utf8"))),
    );
  const english = read("en.json");
  for (const name of fs.readdirSync(directory)) {
    for (const [key, placeholders] of Object.entries(read(name))) {
      if (key in english) {
        assert.equal(placeholders, english[key], `${name} ${key}`);
      }
    }
  }
});
