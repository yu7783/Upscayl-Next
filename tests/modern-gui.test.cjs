const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const { FEATURE_FLAGS } = require("../export/common/feature-flags.js");
const {
  STUDIO_SCALE_PRESETS,
  STUDIO_ZOOM_STEPS,
  isModernGuiActive,
  computeStudioOutputDimensions,
  formatCompactPath,
  stepStudioZoom,
} = require("../export/common/modern-gui-helpers.js");

test("EXPERIMENTAL_MODERN_GUI feature flag is enabled on the experimental branch", () => {
  assert.equal(FEATURE_FLAGS.EXPERIMENTAL_MODERN_GUI, true);
});

test("isModernGuiActive requires both feature flag and user preference", () => {
  assert.equal(isModernGuiActive(true, true), true);
  assert.equal(isModernGuiActive(true, false), false);
  assert.equal(isModernGuiActive(false, true), false);
  assert.equal(isModernGuiActive(false, false), false);
});

test("computeStudioOutputDimensions scales single and double upscale cleanly", () => {
  assert.deepEqual(
    computeStudioOutputDimensions({
      width: 1000,
      height: 500,
      scale: "4",
      doubleUpscayl: false,
      useCustomWidth: false,
      customWidth: 0,
    }),
    { width: 4000, height: 2000 },
  );

  assert.deepEqual(
    computeStudioOutputDimensions({
      width: 500,
      height: 250,
      scale: "4",
      doubleUpscayl: true,
      useCustomWidth: false,
      customWidth: 0,
    }),
    { width: 8000, height: 4000 },
  );
});

test("computeStudioOutputDimensions honors custom width and aspect ratio", () => {
  assert.deepEqual(
    computeStudioOutputDimensions({
      width: 1920,
      height: 1080,
      scale: "4",
      doubleUpscayl: false,
      useCustomWidth: true,
      customWidth: 3840,
    }),
    { width: 3840, height: 2160 },
  );
});

test("computeStudioOutputDimensions returns null for missing dimensions", () => {
  assert.equal(
    computeStudioOutputDimensions({
      width: null,
      height: null,
      scale: "4",
      doubleUpscayl: false,
      useCustomWidth: false,
      customWidth: 0,
    }),
    null,
  );
});

test("formatCompactPath trims long Unix and Windows paths to trailing segments", () => {
  assert.equal(
    formatCompactPath("/home/user/Pictures/Exports/upscaled"),
    "…/Exports/upscaled",
  );
  assert.equal(
    formatCompactPath("C:\\Users\\Demo\\Pictures\\Output\\"),
    "…/Pictures/Output",
  );
  assert.equal(formatCompactPath("Output"), "Output");
  assert.equal(formatCompactPath(""), "");
});

test("stepStudioZoom steps monotonically within STUDIO_ZOOM_STEPS", () => {
  assert.deepEqual([...STUDIO_SCALE_PRESETS], ["2", "3", "4", "8"]);
  assert.equal(stepStudioZoom(100, "in"), 125);
  assert.equal(stepStudioZoom(100, "out"), STUDIO_ZOOM_STEPS[0]);
  assert.equal(stepStudioZoom(1000, "in"), STUDIO_ZOOM_STEPS[STUDIO_ZOOM_STEPS.length - 1]);
  assert.equal(stepStudioZoom(250, "in"), 300);
  assert.equal(stepStudioZoom(250, "out"), 200);
});

test("all locale files include MODERN_GUI and SETTINGS.EXPERIMENTAL_MODERN_GUI keys", () => {
  const localesDir = path.join(__dirname, "..", "renderer", "locales");
  const files = fs.readdirSync(localesDir).filter((f) => f.endsWith(".json"));
  assert.ok(files.length > 0);
  for (const file of files) {
    const json = JSON.parse(
      fs.readFileSync(path.join(localesDir, file), "utf-8"),
    );
    assert.ok(json.MODERN_GUI, `${file} should define MODERN_GUI`);
    assert.ok(
      json.SETTINGS?.SECTIONS?.EXPERIMENTAL,
      `${file} should define SETTINGS.SECTIONS.EXPERIMENTAL`,
    );
    assert.ok(
      json.SETTINGS?.EXPERIMENTAL_MODERN_GUI?.TITLE,
      `${file} should define SETTINGS.EXPERIMENTAL_MODERN_GUI.TITLE`,
    );
  }
});
