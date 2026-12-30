const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("fs");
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

test("Auto for videos needs a member; without one it is the core model", () => {
  const shown = (id, found) => orca.shownVideoModel(id, found);
  assert.equal(orca.videoAutoOffered(family()), false);
  assert.equal(orca.videoAutoOffered(null), false);
  assert.equal(shown("orca-sr-auto-x2", family()), "orca-sr-core-x2");
  assert.equal(shown("orca-sr-auto-x2", null), "orca-sr-core-x2");
  assert.equal(shown("remacri-4x", family()), "remacri-4x");
  for (const member of [{ real: "r" }, { anime: "a" }]) {
    assert.equal(orca.videoAutoOffered(family(member)), true);
    assert.equal(
      shown("orca-sr-auto-x2", family(member)),
      "orca-sr-auto-x2",
    );
  }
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

test("the four efforts make ids that are told apart from models", () => {
  assert.deepEqual([...orca.EFFORTS], ["low", "medium", "high", "xhigh"]);
  for (const effort of orca.EFFORTS) {
    assert.ok(orca.EFFORT_NAMES[effort]);
    for (const kind of ["photo", "anime", "text"]) {
      assert.equal(orca.planEffort(orca.autoPlanId(effort, kind)), effort);
    }
  }
  for (const id of ["orca-sr-auto-x2", "orca-auto-max-photo", "remacri-4x"]) {
    assert.equal(orca.planEffort(id), null);
  }
});

test("every language has the texts of the effort", () => {
  const folder = path.join(__dirname, "..", "renderer", "locales");
  const keys = ["TITLE", "LOW_HELP", "MEDIUM_HELP", "HIGH_HELP", "XHIGH_HELP"];
  for (const file of fs.readdirSync(folder)) {
    const texts = JSON.parse(fs.readFileSync(path.join(folder, file), "utf8"));
    for (const key of keys) assert.ok(texts.EFFORT?.[key], `${file} ${key}`);
  }
});
