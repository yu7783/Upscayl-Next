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

test("the effort of a recipe is kept; missing or unknown is medium", () => {
  const effort = (value) =>
    recipes.sanitizeRecipe({ name: "E", settings: { effort: value } }).settings
      .effort;
  assert.equal(effort("low"), "low");
  assert.equal(effort("medium"), "medium");
  for (const other of [undefined, null, "", "high", "max", "LOW", 1]) {
    assert.equal(effort(other), "medium");
  }
});
