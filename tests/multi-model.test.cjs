const test = require("node:test");
const assert = require("node:assert/strict");

const {
  ORIGINAL_COMPARE_ID,
  resolveDefaultComparePair,
} = require("../export/common/multi-model-helpers.js");
const {
  resolveUpscaylMode,
} = require("../export/common/resolve-upscayl-mode.js");

test("resolveDefaultComparePair compares the first two succeeded models when 2+ succeed", () => {
  const pair = resolveDefaultComparePair([
    {
      modelId: "broken-model",
      outputPath: "",
      durationMs: 100,
      status: "error",
      error: "boom",
    },
    {
      modelId: "upscayl-standard-4x",
      outputPath: "/out/a.png",
      durationMs: 1200,
      status: "done",
    },
    {
      modelId: "high-fidelity-4x",
      outputPath: "/out/b.png",
      durationMs: 2100,
      status: "done",
    },
  ]);

  assert.deepEqual(pair, {
    leftId: "upscayl-standard-4x",
    rightId: "high-fidelity-4x",
  });
});

test("resolveDefaultComparePair compares original vs single succeeded model", () => {
  const pair = resolveDefaultComparePair([
    {
      modelId: "upscayl-standard-4x",
      outputPath: "/out/a.png",
      durationMs: 900,
      status: "done",
    },
  ]);

  assert.deepEqual(pair, {
    leftId: ORIGINAL_COMPARE_ID,
    rightId: "upscayl-standard-4x",
  });
});

test("resolveUpscaylMode supports multi-model comparison and enforces 2+ models", () => {
  assert.equal(
    resolveUpscaylMode({
      batchMode: false,
      doubleUpscayl: false,
      imagePath: "D:\\a.png",
      batchFolderPath: "",
      multiModelMode: true,
      multiModelCount: 3,
    }),
    "multi-model",
  );

  assert.equal(
    resolveUpscaylMode({
      batchMode: false,
      doubleUpscayl: true,
      imagePath: "D:\\a.png",
      batchFolderPath: "",
      multiModelMode: true,
      multiModelCount: 2,
    }),
    "multi-model",
  );

  assert.equal(
    resolveUpscaylMode({
      batchMode: false,
      doubleUpscayl: false,
      imagePath: "D:\\a.png",
      batchFolderPath: "",
      multiModelMode: true,
      multiModelCount: 1,
    }),
    "invalid",
  );

  assert.equal(
    resolveUpscaylMode({
      batchMode: true,
      doubleUpscayl: false,
      imagePath: "D:\\a.png",
      batchFolderPath: "D:\\Folder",
      multiModelMode: true,
      multiModelCount: 3,
    }),
    "batch",
  );
});
