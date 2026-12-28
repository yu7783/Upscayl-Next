const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const read = (file) => fs.readFileSync(path.join(root, file), "utf8");

test("releases are version checked and built without write access", () => {
  const workflow = read(".github/workflows/build-windows.yml");
  const [build, release] = workflow.split(/\r?\n  release:\r?\n/);
  assert.doesNotMatch(build, /contents: write/);
  assert.match(build, /-cne \$tag/);
  assert.doesNotMatch(release, /npm |checkout/);
  assert.match(release, /REPLACE_PUBLISHED -ne "true"/);
  for (const name of ["build-windows", "engine", "stale"]) {
    for (const [, ref] of read(`.github/workflows/${name}.yml`).matchAll(
      /uses: (\S+)/g,
    )) {
      assert.match(ref, /@[0-9a-f]{40}$/);
    }
  }
});

// Setup is elevated; the backend must be set up by the user who uses it.
test("Setup only offers a shortcut for the backend and never runs it", () => {
  const hooks = read("src-tauri/nsis/hooks.nsh");
  assert.match(hooks, /CreateShortcut "\$\{UPN_AI_SHORTCUT\}"/);
  assert.doesNotMatch(hooks, /(nsExec|ExecWait|Exec )[^\n]*setup(-launcher)?\.ps1/);
});
