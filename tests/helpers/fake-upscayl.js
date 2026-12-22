// Stand-in for upscayl-bin: copies images instead of upscaling them.
// The model name selects the behaviour.
const fs = require("node:fs");
const path = require("node:path");
const sharp = require("sharp");

const args = process.argv.slice(2);
const flag = (name) => args[args.indexOf(name) + 1];
const input = flag("-i");
const output = flag("-o");
const model = flag("-n");

fs.appendFileSync(process.env.FAKE_UPSCAYL_LOG, JSON.stringify(args) + "\n");

const copy = async (from, to) => {
  // Re-encoding drops metadata, like the real binary.
  fs.writeFileSync(to, await sharp(from).toFormat(flag("-f")).toBuffer());
  console.error("Successful");
};

const run = async () => {
  if (model.startsWith("partial")) {
    fs.writeFileSync(output, "half an image");
    if (model === "partial-crash") process.exit(3);
    setTimeout(() => {}, 60000);
    return;
  }
  if (model === "crash") process.exit(3);
  if (fs.statSync(input).isDirectory()) {
    let previous = null;
    for (const name of fs.readdirSync(input).sort()) {
      // Like the real binary: other files and subfolders are ignored.
      if (!/\.(png|jpe?g|webp)$/i.test(name)) continue;
      const stem = path.parse(name).name;
      const target = stem === previous ? name : stem;
      previous = stem;
      await copy(
        path.join(input, name),
        path.join(output, `${target}.${flag("-f")}`),
      );
    }
  } else {
    await copy(input, output);
  }
};

console.error("50.00%");
if (model === "slow") setTimeout(run, 1500);
else run();
