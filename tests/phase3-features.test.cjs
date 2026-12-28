const test = require("node:test");
const assert = require("node:assert/strict");
const {
  MODEL_CATALOG,
  filterModelCatalog,
  getCatalogTags,
} = require("../export/common/model-catalog.js");

test("MODEL_CATALOG provides valid downloadable model entries and tag/query filtering", () => {
  assert.ok(MODEL_CATALOG.length >= 6);
  for (const entry of MODEL_CATALOG) {
    assert.ok(entry.id && entry.name);
    assert.ok(entry.files.length >= 1);
    for (const f of entry.files) {
      assert.ok(f.filename && f.url.startsWith("https://"));
      assert.match(f.sha256, /^[0-9a-f]{64}$/);
    }
  }
  const tags = getCatalogTags(MODEL_CATALOG);
  assert.ok(tags.includes("anime"));
  assert.ok(tags.includes("photo"));

  const anime = filterModelCatalog(MODEL_CATALOG, { tag: "anime" });
  assert.ok(anime.length >= 2);
  assert.ok(anime.every((e) => e.tags.includes("anime")));

  const nomos = filterModelCatalog(MODEL_CATALOG, { query: "nomos" });
  assert.equal(nomos.length, 1);
  assert.equal(nomos[0].id, "4xNomos8kSC");
});
