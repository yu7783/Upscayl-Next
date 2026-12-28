// The settings part of renderer/lib/bridge.ts, without Tauri or a window.
const { test } = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const ts = require("typescript");

const load = (invoke) => {
  const file = path.join(__dirname, "..", "renderer", "lib", "bridge.ts");
  const { outputText } = ts.transpileModule(fs.readFileSync(file, "utf8"), {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2020,
    },
  });
  class Storage {
    items = new Map();
    getItem(key) {
      return this.items.get(key) ?? null;
    }
    setItem(key, value) {
      this.items.set(key, String(value));
    }
    removeItem(key) {
      this.items.delete(key);
    }
    clear() {
      this.items.clear();
    }
  }
  const localStorage = new Storage();
  const window = { __TAURI_INTERNALS__: {}, localStorage };
  const modules = {
    "@tauri-apps/api/app": { getVersion: async () => "3.0.0" },
    "@tauri-apps/api/core": { invoke, convertFileSrc: (file) => file },
    "@tauri-apps/api/event": { listen: async () => () => {} },
    "@common/electron-commands": {
      ELECTRON_COMMANDS: {
        UI_SETTINGS_GET: "UI_SETTINGS_GET",
        UI_SETTINGS_SET: "UI_SETTINGS_SET",
      },
    },
  };
  const exports = {};
  new Function(
    "require",
    "exports",
    "window",
    "localStorage",
    "Storage",
    "document",
    "navigator",
    outputText,
  )(
    (name) => modules[name],
    exports,
    window,
    localStorage,
    Storage,
    { addEventListener() {} },
    { userAgent: "Windows" },
  );
  return { bridge: exports, localStorage, window };
};

/** Until `done`, or long enough to fail on a busy computer. */
const settle = async (done) => {
  for (let i = 0; i < 500 && !done(); i++) {
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
};

test("settings are loaded first and saved in the order of the changes", async () => {
  const saved = [];
  const { bridge, localStorage } = load(async (command, args) => {
    if (args.channel === "UI_SETTINGS_GET") {
      return { theme: '"dark"', gpuId: "0,1" };
    }
    assert.strictEqual(command, "ipc_send");
    const { key, value } = args.payload;
    // The app saves what is sent in the order it arrives. None is ever
    // answered here: the next one must leave all the same, or a reload would
    // drop it.
    saved.push([key, value]);
    return new Promise(() => {});
  });
  localStorage.setItem("stale", "x");
  await bridge.hydrateSettings();
  assert.strictEqual(localStorage.getItem("theme"), '"dark"');
  assert.strictEqual(localStorage.getItem("stale"), null);

  localStorage.setItem("scale", "1");
  localStorage.setItem("scale", "2");
  localStorage.removeItem("theme");
  await settle(() => saved.length === 4);
  assert.deepStrictEqual(saved, [
    ["gpuId", '"0,1"'],
    ["scale", "1"],
    ["scale", "2"],
    ["theme", null],
  ]);
});

test("the page can only use the channels of the app", () => {
  const { window } = load(async () => {});
  for (const call of ["send", "invoke", "on"]) {
    assert.throws(
      () => window.electron[call]("shell:anything", () => {}),
      /Unknown channel/,
    );
  }
});
