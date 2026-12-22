const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const {
  INSTALLER_LANGUAGES,
  INSTALLER_TRANSLATIONS,
  detectInstallerLanguage,
  translateInstaller,
} = require("../installer/renderer/i18n.js");

test("installer i18n defines complete identical key sets across all supported languages", () => {
  const baseKeys = Object.keys(INSTALLER_TRANSLATIONS.en).sort();

  // Every text on screen exists, and nothing unused is left to translate.
  const read = (name) =>
    fs.readFileSync(path.join(__dirname, "../installer/renderer", name), "utf8");
  const page = read("index.html") + read("app.js");
  assert.deepEqual(
    baseKeys.filter((key) => !page.includes(`"${key}"`)),
    [],
  );
  for (const [, key] of page.matchAll(/(?:data-i18n=|\btr\(\s*)"(\w+)"/g)) {
    assert.ok(baseKeys.includes(key), `Missing text: ${key}`);
  }

  for (const lang of INSTALLER_LANGUAGES) {
    const dict = INSTALLER_TRANSLATIONS[lang.code];
    assert.ok(dict, `Missing dictionary for ${lang.code}`);
    const keys = Object.keys(dict).sort();
    assert.deepEqual(
      keys,
      baseKeys,
      `Translation keys mismatch for installer language "${lang.code}"`,
    );
  }
});

test("detectInstallerLanguage maps OS locales to supported installer languages", () => {
  assert.equal(detectInstallerLanguage("ja-JP"), "ja");
  assert.equal(detectInstallerLanguage("en-US"), "en");
  assert.equal(detectInstallerLanguage("zh-CN"), "zh");
  assert.equal(detectInstallerLanguage("ko-KR"), "ko");
  assert.equal(detectInstallerLanguage("fr-FR"), "en");
});

test("translateInstaller interpolates placeholders and falls back cleanly", () => {
  assert.equal(
    translateInstaller("ja", "welcomeLatest", { version: "2.0.0" }),
    "最新版 v2.0.0",
  );
  assert.equal(
    translateInstaller("en", "welcomeLatest", { version: "2.0.0" }),
    "Latest v2.0.0",
  );
  assert.equal(translateInstaller("unknown", "retry"), "Try again");
});
