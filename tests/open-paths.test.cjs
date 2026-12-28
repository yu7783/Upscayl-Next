const test = require("node:test");
const assert = require("node:assert/strict");

const { resolveOpenedPaths } = require("../export/common/open-paths.js");

test("opened files choose the right mode", () => {
  const files = (...paths) => paths.map((p) => ({ path: p, isFolder: false }));
  assert.deepEqual(resolveOpenedPaths(files("C:\\a\\x.PNG")), {
    kind: "image",
    path: "C:\\a\\x.PNG",
  });
  assert.deepEqual(resolveOpenedPaths(files("C:\\a\\x.png", "C:\\a\\y.jpg", "D:\\z.png")), {
    kind: "batch",
    folder: "C:\\a",
    files: ["x.png", "y.jpg"],
  });
  assert.equal(resolveOpenedPaths(files("/a/x.gif")).kind, "videos");
  assert.equal(resolveOpenedPaths(files("/a/x.cbz")).folder, "/a/x.cbz");
  assert.equal(resolveOpenedPaths([{ path: "/a/b.png", isFolder: true }]).kind, "batch");
  assert.equal(resolveOpenedPaths(files("/a/x.txt")).kind, "invalid");
});
