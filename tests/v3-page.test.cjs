const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("path");

const load = (name) =>
  require(path.join(__dirname, "..", "export", "common", `${name}.js`));
const orca = load("orca");
const stats = load("user-stats");

const family = (members) => ({
  auto: "orca-sr-auto-x2",
  core: "orca-sr-core-x2",
  real: null,
  anime: null,
  ...members,
});

test("Auto is offered for videos with and without members", () => {
  const shown = (id, found) => orca.shownVideoModel(id, found);
  for (const found of [
    family(),
    family({ real: "r" }),
    family({ anime: "a" }),
    null,
  ]) {
    assert.equal(shown("orca-sr-auto-x2", found), "orca-sr-auto-x2");
  }
  // Only without the files of the family there is no Auto.
  assert.equal(
    shown("orca-sr-auto-x2", family({ auto: null })),
    "orca-sr-core-x2",
  );
  assert.equal(shown("remacri-4x", family({ auto: null })), "remacri-4x");
});

test("statistics that lack numbers show zero, not NaN", () => {
  const filled = stats.fillStats({
    totalUpscayls: 3,
    averageUpscaylTime: NaN,
    lastUsedAt: "yesterday",
  });
  assert.equal(filled.totalUpscayls, 3);
  for (const key of Object.keys(stats.EMPTY_STATS)) {
    assert.ok(Number.isFinite(filled[key]), key);
  }
  assert.equal(filled.batchUpscayls, 0);
  assert.equal(filled.averageUpscaylTime, 0);
  assert.deepEqual(stats.fillStats(null), stats.EMPTY_STATS);
});

test("the offered efforts; anything else counts as medium", () => {
  assert.deepEqual([...orca.EFFORT_LEVELS], ["low", "medium", "high", "xhigh"]);
  assert.deepEqual([...orca.VIDEO_EFFORT_LEVELS], ["medium", "high", "xhigh"]);
  for (const level of orca.EFFORT_LEVELS) {
    assert.equal(orca.toEffort(level), level);
  }
  // Low does for a video what medium does.
  assert.equal(orca.toVideoEffort("low"), "medium");
  for (const level of orca.VIDEO_EFFORT_LEVELS) {
    assert.equal(orca.toVideoEffort(level), level);
  }
  for (const other of [undefined, null, "", "max", "High", 0, {}]) {
    assert.equal(orca.toEffort(other), "medium");
    assert.equal(orca.toVideoEffort(other), "medium");
  }
});

test("a picture that cannot be looked at still gets the right job", () => {
  assert.equal(orca.fallbackModel("low"), "upscayl-lite-4x");
  assert.equal(orca.fallbackModel("medium"), "upscayl-standard-4x");
  // The app looks at each picture itself when it mixes.
  assert.equal(orca.fallbackModel("high"), "orca-sr-auto-x2");
  assert.equal(orca.fallbackModel("xhigh"), "orca-sr-auto-x2");
});

test("the models that will run are named; else the suggested one", () => {
  const run = (models) =>
    orca.runningModels({ suggestedModel: "s", models });
  assert.deepEqual(run(["a", "b"]), ["a", "b"]);
  assert.deepEqual(run([]), ["s"]);
  assert.deepEqual(run(undefined), ["s"]);
});

test("a GIF that stays a GIF is upscaled as medium", () => {
  const { effortFor } = load("gif-helpers");
  assert.equal(effortFor("a.GIF", true, "xhigh"), "medium");
  assert.equal(effortFor("a.gif", false, "xhigh"), "xhigh");
  assert.equal(effortFor("a.mp4", true, "high"), "high");
});
