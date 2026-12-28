const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const { parseFrontMatter } = require("../export/common/front-matter.js");
const addToAverage = require("../export/common/average-duration.js").default;
const recipes = require("../export/common/recipe-helpers.js");

test("news front matter is read without running anything", () => {
  globalThis.newsRan = false;
  const evil = '---js\n{ version: (globalThis.newsRan = true) }\n---\nbody';
  assert.deepEqual(parseFrontMatter(evil), { data: {}, content: evil });
  assert.equal(globalThis.newsRan, false);
  assert.deepEqual(
    parseFrontMatter(
      '---\r\ntitle: "News"\r\nversion: 2.1.1\r\ndontShow: true\r\n---\r\nText',
    ),
    {
      data: { title: "News", version: "2.1.1", dontShow: true },
      content: "Text",
    },
  );
});

test("the average counts the finished job once", () => {
  assert.equal(addToAverage(0, 1, 100), 100);
  assert.equal(addToAverage(100, 2, 200), 150);
  assert.equal(addToAverage(100, 0, 200), 200);
});

test("imported recipes get ids that can be selected and deleted", () => {
  const exported = recipes.serializeRecipes(recipes.BUILTIN_RECIPES);
  const parsed = recipes.parseRecipesJson(exported);
  const own = { ...parsed[0], id: "custom-1" };
  const result = recipes.assignRecipeIds([...parsed, own, own], []);
  const ids = result.map((r) => r.id);
  assert.equal(new Set(ids).size, ids.length);
  assert.ok(ids.every((id) => !id.startsWith("builtin-")));
  assert.equal(ids[3], "custom-1");
});

test("recipe values outside their range are replaced", () => {
  const { settings } = recipes.sanitizeRecipe({
    name: "bad",
    settings: {
      model: "..\\..\\evil",
      compareModels: ["ok-4x", "-o", "a/b"],
      scale: "400",
      tileSize: -5,
      threads: "1:1:1 -o x",
      customWidth: 1e9,
      blendSecondModel: "a|b",
      videoCodec: "x",
    },
  });
  assert.equal(settings.model, "upscayl-standard-4x");
  assert.deepEqual(settings.compareModels, ["ok-4x"]);
  assert.equal(settings.scale, "4");
  assert.equal(settings.tileSize, null);
  assert.equal(settings.threads, null);
  assert.equal(settings.customWidth, 0);
  assert.equal(settings.blendSecondModel, null);
  assert.equal(settings.videoCodec, "h264");
});

test("translations use the same placeholders as English", () => {
  const directory = path.join(__dirname, "..", "renderer", "locales");
  const flatten = (value, prefix = "") =>
    Object.entries(value).flatMap(([key, child]) =>
      typeof child === "object"
        ? flatten(child, `${prefix}${key}.`)
        : [[`${prefix}${key}`, (child.match(/\{\w+\}/g) ?? []).sort().join()]],
    );
  const read = (name) =>
    Object.fromEntries(
      flatten(JSON.parse(fs.readFileSync(path.join(directory, name), "utf8"))),
    );
  const english = read("en.json");
  for (const name of fs.readdirSync(directory)) {
    for (const [key, placeholders] of Object.entries(read(name))) {
      if (key in english) {
        assert.equal(placeholders, english[key], `${name} ${key}`);
      }
    }
  }
});
