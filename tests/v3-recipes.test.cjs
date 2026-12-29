const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("path");

const recipes = require(
  path.join(__dirname, "..", "export", "common", "recipe-helpers.js"),
);

test("a recipe of version 2 keeps its model and scale for videos", () => {
  const { settings } = recipes.sanitizeRecipe({
    name: "Old",
    settings: { model: "remacri-4x", scale: "4" },
  });
  assert.equal(settings.videoModel, "remacri-4x");
  assert.equal(settings.videoScale, "4");
  assert.equal(settings.differential, "exact");
});

test("video settings of a recipe are kept apart from the picture ones", () => {
  const { settings } = recipes.sanitizeRecipe({
    name: "New",
    settings: {
      model: "digital-art-4x",
      scale: "4",
      videoModel: "orca-sr-auto-x2",
      videoScale: "2",
      differential: "noise",
    },
  });
  assert.equal(settings.model, "digital-art-4x");
  assert.equal(settings.videoModel, "orca-sr-auto-x2");
  assert.equal(settings.videoScale, "2");
  assert.equal(settings.differential, "noise");
});

test("the efforts of a recipe are kept; missing or unknown is medium", () => {
  const settings = (values) =>
    recipes.sanitizeRecipe({ name: "E", settings: values }).settings;
  for (const level of ["low", "medium", "high", "xhigh"]) {
    assert.equal(settings({ effort: level }).effort, level);
  }
  for (const level of ["medium", "high", "xhigh"]) {
    assert.equal(settings({ videoEffort: level }).videoEffort, level);
  }
  assert.equal(settings({ videoEffort: "low" }).videoEffort, "medium");
  for (const other of [undefined, null, "", "max", "LOW", 1]) {
    assert.equal(settings({ effort: other }).effort, "medium");
    assert.equal(settings({ videoEffort: other }).videoEffort, "medium");
  }
  // The video tab has its own: the one of pictures does not set it.
  assert.equal(settings({ effort: "xhigh" }).videoEffort, "medium");
});
