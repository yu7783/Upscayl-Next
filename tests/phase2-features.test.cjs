const test = require("node:test");
const assert = require("node:assert/strict");

const {
  clampRoiRect,
  percentRectToPixel,
  pixelRectToPercent,
} = require("../export/common/roi-helpers.js");

const {
  BUILTIN_RECIPES,
  sanitizeRecipe,
  serializeRecipes,
  parseRecipesJson,
} = require("../export/common/recipe-helpers.js");

test("clampRoiRect bounds coordinates safely and rejects tiny regions", () => {
  assert.deepEqual(
    clampRoiRect({ x: -10, y: 20, width: 200, height: 150 }, 100, 100),
    { x: 0, y: 20, width: 100, height: 80 },
  );
  assert.equal(
    clampRoiRect({ x: 10, y: 10, width: 8, height: 8 }, 100, 100),
    null,
  );
});

test("percentRectToPixel and pixelRectToPercent round-trip cleanly", () => {
  const px = percentRectToPixel(
    { x: 0.25, y: 0.5, width: 0.5, height: 0.25 },
    400,
    200,
  );
  assert.deepEqual(px, { x: 100, y: 100, width: 200, height: 50 });
  const pct = pixelRectToPercent(px, 400, 200);
  assert.deepEqual(pct, { x: 0.25, y: 0.5, width: 0.5, height: 0.25 });
});

test("recipe serialization, parsing, and sanitization preserve all Phase 2 settings", () => {
  assert.ok(BUILTIN_RECIPES.length >= 3);
  const json = serializeRecipes(BUILTIN_RECIPES);
  const parsed = parseRecipesJson(json);
  assert.equal(parsed.length, BUILTIN_RECIPES.length);
  assert.equal(parsed[0].builtin, false);
  assert.equal(parsed[0].settings.model, BUILTIN_RECIPES[0].settings.model);
  assert.equal(parsed[0].settings.faceRestore, BUILTIN_RECIPES[0].settings.faceRestore);
  assert.equal(parsed[1].settings.videoInterpolation, 2);

  assert.equal(sanitizeRecipe({ name: "", settings: {} }), null);
  const sanitized = sanitizeRecipe({
    name: "My Custom",
    settings: {
      model: "ultrasharp-4x",
      compression: 999,
      saveImageAs: "invalid",
      videoInterpolation: 4,
      blendAlpha: -10,
      faceRestore: true,
      faceRestoreStrength: 85,
    },
  });
  assert.equal(sanitized.settings.compression, 100);
  assert.equal(sanitized.settings.saveImageAs, "png");
  assert.equal(sanitized.settings.videoInterpolation, 4);
  assert.equal(sanitized.settings.blendAlpha, 0);
  assert.equal(sanitized.settings.faceRestoreStrength, 85);
});
