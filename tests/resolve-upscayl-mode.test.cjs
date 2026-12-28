const test = require("node:test");
const assert = require("node:assert/strict");

const {
  getQueueJobType,
  resolveUpscaylMode,
} = require("../export/common/resolve-upscayl-mode.js");
const getDirectoryFromPath =
  require("../export/common/get-directory-from-path.js").default;
const getFilenameFromPath =
  require("../export/common/get-file-name.js").default;

// ---------------------------------------------------------------------------
// GitHub issue #1405: a persisted `doubleUpscayl` flag used to win over
// `batchMode`, sending an empty imagePath to the double pipeline and producing
// the binary error "Input path and Output path both must be either a file or a
// directory!". These cases lock in the new precedence.
// ---------------------------------------------------------------------------
test("batch mode wins over double upscale when a folder is selected (#1405)", () => {
  const mode = resolveUpscaylMode({
    batchMode: true,
    doubleUpscayl: true,
    imagePath: "",
    batchFolderPath: "D:\\Pictures",
  });
  assert.equal(mode, "batch");
});

test("batch mode without a folder is invalid, even with double enabled", () => {
  const mode = resolveUpscaylMode({
    batchMode: true,
    doubleUpscayl: true,
    imagePath: "D:\\a.png",
    batchFolderPath: "",
  });
  assert.equal(mode, "invalid");
});

test("single image with double upscale resolves to double", () => {
  const mode = resolveUpscaylMode({
    batchMode: false,
    doubleUpscayl: true,
    imagePath: "D:\\a.png",
    batchFolderPath: "",
  });
  assert.equal(mode, "double");
});

test("single image without double upscale resolves to single", () => {
  const mode = resolveUpscaylMode({
    batchMode: false,
    doubleUpscayl: false,
    imagePath: "D:\\a.png",
    batchFolderPath: "",
  });
  assert.equal(mode, "single");
});

test("double upscale with an empty image path is invalid", () => {
  const mode = resolveUpscaylMode({
    batchMode: false,
    doubleUpscayl: true,
    imagePath: "",
    batchFolderPath: "D:\\Pictures",
  });
  assert.equal(mode, "invalid");
});

// ---------------------------------------------------------------------------
// Path helpers: document the behaviour that produced the "\.", "..", "._..."
// payloads in #1405 so a future change cannot silently regress it.
// ---------------------------------------------------------------------------
test("windows paths keep their separators", () => {
  const decoded = "D:\\Pictures\\a.png";
  assert.equal(getDirectoryFromPath(decoded), "D:\\Pictures");
  assert.equal(getFilenameFromPath(decoded), "a.png");
});

test("a trailing separator still resolves to the parent directory", () => {
  const decoded = "D:\\Pictures\\";
  assert.equal(getDirectoryFromPath(decoded), "D:\\Pictures");
});

test("a single image is queued under the type the queue understands", () => {
  assert.equal(getQueueJobType("single"), "image");
  for (const mode of ["double", "batch", "multi-model"]) {
    assert.equal(getQueueJobType(mode), mode);
  }
});
