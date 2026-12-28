// The optional Python backend of native/.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const root = path.join(__dirname, "..");
const windows = process.platform === "win32";
const read = (file) => fs.readFileSync(path.join(root, file), "utf8");
const sandbox = (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "upn native "));
  t.after(() =>
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10 }),
  );
  return dir;
};

test("16-bit greyscale is not clipped to white by the Python backend", (t) => {
  const script = `
import sys, types, importlib.util, os
sys.modules["torch"] = types.ModuleType("torch")
sys.modules["torch"].Tensor = object
import numpy as np
from PIL import Image
spec = importlib.util.spec_from_file_location("image_ops", sys.argv[1])
ops = importlib.util.module_from_spec(spec); spec.loader.exec_module(ops)
path = os.path.join(sys.argv[2], "g.png")
Image.fromarray(np.full((4, 4), 32896, dtype=np.uint16)).save(path)
print(ops.load_image(path)[0].getpixel((0, 0)))
`;
  const result = spawnSync(
    "python",
    ["-c", script, path.join(__dirname, "..", "native", "upscayl_native", "image_ops.py"), sandbox(t)],
    { encoding: "utf8" },
  );
  if (result.error || /No module named/.test(result.stderr)) {
    t.skip("Python with Pillow and numpy is not available");
    return;
  }
  assert.equal(result.stdout.trim(), "(128, 128, 128)", result.stderr);
});

test("a transparent colour of a 16-bit image stays transparent", (t) => {
  const script = `
import sys, types, importlib.util, os, struct, zlib
sys.modules["torch"] = types.ModuleType("torch")
sys.modules["torch"].Tensor = object
import numpy as np
from PIL import Image
spec = importlib.util.spec_from_file_location("image_ops", sys.argv[1])
ops = importlib.util.module_from_spec(spec); spec.loader.exec_module(ops)
path = os.path.join(sys.argv[2], "t.png")
# Written by hand: not every Pillow can save a tRNS colour with 16 bits.
def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
rows = [(1000, 32896), (32896, 32896)]
pixels = b"".join(b"\\0" + struct.pack(">2H", *row) for row in rows)
open(path, "wb").write(b"\\x89PNG\\r\\n\\x1a\\n" + chunk(b"IHDR", struct.pack(">2I5B", 2, 2, 16, 0, 0, 0, 0))
    + chunk(b"tRNS", struct.pack(">H", 1000)) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
rgb, alpha = ops.load_image(path)
print(rgb.getpixel((1, 1)), alpha.getpixel((0, 0)), alpha.getpixel((1, 1)))
`;
  const result = spawnSync(
    "python",
    ["-c", script, path.join(__dirname, "..", "native", "upscayl_native", "image_ops.py"), sandbox(t)],
    { encoding: "utf8" },
  );
  if (result.error || /No module named/.test(result.stderr)) {
    t.skip("Python with Pillow and numpy is not available");
    return;
  }
  assert.equal(result.stdout.trim(), "(128, 128, 128) 0 255", result.stderr);
});

test("native face_restore.py --check returns valid readiness JSON", () => {
  const scriptPath = path.join(
    __dirname,
    "..",
    "native",
    "upscayl_native",
    "face_restore.py",
  );
  const probe = spawnSync(process.platform === "win32" ? "python" : "python3", [scriptPath, "--check"], {
    encoding: "utf8",
    timeout: 10000,
  });
  assert.equal(probe.status, 0);
  const parsed = JSON.parse(probe.stdout.trim());
  assert.equal(typeof parsed.available, "boolean");
  assert.ok(Array.isArray(parsed.engines));
});

test("weights are only used with their SHA-256", (t) => {
  const exe = windows ? "python" : "python3";
  if (!exe || spawnSync(exe, ["--version"]).status !== 0)
    return t.skip("no python");
  const dir = sandbox(t);
  const code = `
import hashlib, sys, urllib.request
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import face_restore as f
f.CACHE_DIR = Path(sys.argv[2])
weight = ("w/model.pth", "https://example.invalid/m", hashlib.sha256(b"good").hexdigest())
served = [b"evil"]
urllib.request.urlretrieve = lambda url, path: Path(path).write_bytes(served[0])
try:
    f.ensure_weight(weight)
    raise SystemExit("accepted a wrong download")
except RuntimeError:
    pass
assert list((f.CACHE_DIR / "w").iterdir()) == []
served[0] = b"good"
assert f.ensure_weight(weight).read_bytes() == b"good"
(f.CACHE_DIR / "w" / "model.pth").write_bytes(b"evil")
assert f.ensure_weight(weight).read_bytes() == b"good"
`;
  const result = spawnSync(
    exe,
    ["-B", "-c", code, path.join(root, "native", "upscayl_native"), dir],
    { encoding: "utf8" },
  );
  assert.equal(result.status, 0, result.stderr);
});

test("Python packages are pinned", () => {
  for (const file of [
    "native/requirements.txt",
    "native/requirements-face.txt",
  ]) {
    for (const line of read(file).split(/\r?\n/)) {
      if (line && !line.startsWith("#")) assert.match(line, /^[\w-]+==[\d.]+$/);
    }
  }
});

test("the setup scripts of the backend do not ask for more rights", () => {
  for (const file of ["native/setup.ps1", "native/setup-launcher.ps1"]) {
    assert.doesNotMatch(read(file), /RunAs/);
  }
});

test("the setup scripts of the backend parse", { skip: !windows }, (t) => {
  const powershell = path.join(
    process.env.SystemRoot,
    "System32/WindowsPowerShell/v1.0/powershell.exe",
  );
  for (const name of ["setup.ps1", "setup-launcher.ps1"]) {
    const file = path.join(root, "native", name).replace(/'/g, "''");
    const result = spawnSync(
      powershell,
      [
        "-NoProfile",
        "-Command",
        `$e=$null; [void][System.Management.Automation.Language.Parser]::ParseFile('${file}',[ref]$null,[ref]$e); $e | Out-String; exit $e.Count`,
      ],
      { encoding: "utf8", timeout: 60000 },
    );
    if (result.error?.code === "ETIMEDOUT") {
      return t.skip("Windows PowerShell does not answer");
    }
    assert.equal(result.status, 0, `${file}\n${result.stdout}`);
  }
});
