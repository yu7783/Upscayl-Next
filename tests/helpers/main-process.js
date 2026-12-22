// Loads compiled main-process modules in plain Node with a stubbed Electron.
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const Module = require("node:module");
const os = require("node:os");
const path = require("node:path");

const root = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-main-test-"));
process.on("exit", () => {
  try {
    fs.rmSync(root, { recursive: true, force: true });
  } catch {
    // Windows may still hold a file of a child process that was just killed.
  }
});
process.env.ELECTRON_IS_DEV = "1";
process.env.FAKE_UPSCAYL_LOG = path.join(root, "calls.log");

const events = [];
const mainWindow = {
  isDestroyed: () => false,
  setProgressBar: () => {},
  webContents: {
    send: (channel, payload) => events.push({ channel, payload }),
  },
};

const electron = {
  app: {
    isPackaged: false,
    getAppPath: () => root,
    getPath: () => root,
    on: () => {},
  },
  shell: {},
  dialog: {},
  ipcMain: { on: () => {}, handle: () => {} },
  BrowserWindow: class {},
  Notification: class {
    show() {}
  },
};

const compiled = path.join(__dirname, "..", "..", "export");
const stubs = {
  electron,
  "electron/main": electron,
};
const stubbedFiles = {
  [path.join(compiled, "electron", "main-window.js")]: {
    getMainWindow: () => mainWindow,
  },
  [path.join(compiled, "electron", "utils", "logit.js")]: {
    __esModule: true,
    default: () => {},
  },
  [path.join(compiled, "electron", "utils", "spawn-upscayl.js")]: {
    spawnUpscayl: (command) => {
      const child = spawn(process.execPath, [
        path.join(__dirname, "fake-upscayl.js"),
        ...command.filter((arg) => arg !== ""),
      ]);
      return { process: child, kill: () => child.kill() };
    },
  },
};

const originalLoad = Module._load;
Module._load = function (request, parent, isMain) {
  if (stubs[request]) return stubs[request];
  if (request.startsWith(".")) {
    const file = Module._resolveFilename(request, parent, isMain);
    if (stubbedFiles[file]) return stubbedFiles[file];
  }
  return originalLoad.call(this, request, parent, isMain);
};

const waitFor = async (condition, timeoutMs = 10000) => {
  const deadline = Date.now() + timeoutMs;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error("Timed out waiting");
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
};

module.exports = {
  root,
  events,
  waitFor,
  load: (file) => require(path.join(compiled, file)),
  upscaylCalls: () =>
    fs.existsSync(process.env.FAKE_UPSCAYL_LOG)
      ? fs
          .readFileSync(process.env.FAKE_UPSCAYL_LOG, "utf8")
          .trim()
          .split("\n")
          .map((line) => JSON.parse(line))
      : [],
};
