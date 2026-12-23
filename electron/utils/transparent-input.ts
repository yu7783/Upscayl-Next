// Also used by the command line tool: no Electron imports here.
import fs from "fs";
import path from "path";
import sharp from "sharp";
import { bleedTransparentPixels } from "../../common/alpha-bleed";
import { stagedInputNames } from "../../common/batch-output-helpers";

/** JPEG has no transparency, so the fix neither helps nor applies there. */
export const keepsTransparency = (format: string) => !/^jpe?g$/i.test(format);

/**
 * Write a copy of a partly transparent image to `target` whose invisible
 * pixels no longer stain the edges. Returns false if the image needs no copy.
 */
export async function writeCleanEdges(
  source: string,
  target: string,
): Promise<boolean> {
  if (!/\.(png|webp)$/i.test(source)) return false;
  try {
    // Pixel values must stay as they are; the colour profile is copied later.
    const image = sharp(source, { ignoreIcc: true });
    const meta = await image.metadata();
    if (!meta.hasAlpha || (meta.pages ?? 1) > 1) return false;
    const { data, info } = await image
      .toColourspace("srgb")
      .ensureAlpha()
      .raw()
      .toBuffer({ resolveWithObject: true });
    if (info.channels !== 4) return false;
    if (!bleedTransparentPixels(data, info.width, info.height)) return false;
    await sharp(data, {
      raw: { width: info.width, height: info.height, channels: 4 },
    })
      .png({ compressionLevel: 1 })
      .toFile(target);
    return true;
  } catch (error) {
    // The original image still works, only without the cleaner edges.
    console.warn("⚠️ Could not prepare transparent edges: ", error);
    fs.rmSync(target, { force: true });
    return false;
  }
}

const linkOrCopy = (source: string, target: string) => {
  try {
    fs.linkSync(source, target);
  } catch {
    fs.copyFileSync(source, target);
  }
};

/**
 * Files the upscaler would read as well although they are not in `names`, and
 * which would take over the output name of one of them: "a.bmp" beside "a.png",
 * or a linked file.
 */
const hasRivals = (inputDir: string, names: readonly string[]) => {
  const stem = (name: string) => path.parse(name).name.toLowerCase();
  const wanted = new Set(names);
  const stems = new Set(names.map(stem));
  return fs
    .readdirSync(inputDir, { withFileTypes: true })
    .some(
      (entry) =>
        !entry.isDirectory() &&
        !wanted.has(entry.name) &&
        /\.(png|jpe?g|webp|bmp)$/i.test(entry.name) &&
        stems.has(stem(entry.name)),
    );
};

/**
 * The upscaler reads whole folders. If any of `names` needs cleaner edges,
 * fill `stagingDir` with prepared copies plus links to the other images. The
 * same happens if only some of the images in the folder are wanted, or if the
 * upscaler would write two results into one file (see `mapBatchOutputs`).
 * Returns the folder to upscale.
 */
export async function prepareFolderEdges(
  inputDir: string,
  names: readonly string[],
  outputFormat: string,
  stagingDir: string,
  throwIfStopped: () => void = () => {},
  onlySomeImages = false,
): Promise<string> {
  const renamed = stagedInputNames(names, outputFormat);
  const stagedPath = (name: string) =>
    path.join(stagingDir, renamed?.get(name) ?? name);
  const prepared = new Set<string>();
  for (const name of keepsTransparency(outputFormat) ? names : []) {
    throwIfStopped();
    // The upscaler looks at the content, so PNG data may keep a .webp name.
    if (await writeCleanEdges(path.join(inputDir, name), stagedPath(name))) {
      prepared.add(name);
    }
  }
  if (
    prepared.size === 0 &&
    !onlySomeImages &&
    !renamed &&
    !hasRivals(inputDir, names)
  ) {
    return inputDir;
  }
  for (const name of names) {
    throwIfStopped();
    if (!prepared.has(name)) {
      linkOrCopy(path.join(inputDir, name), stagedPath(name));
    }
  }
  return stagingDir;
}
