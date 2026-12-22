import { exiftool } from "exiftool-vendored";
import sharp from "sharp";

const copyTags = async (
  originalFile: string,
  outputFile: string,
  tags: string[],
): Promise<void> => {
  await exiftool.write(
    outputFile,
    {},
    {
      writeArgs: [
        "-overwrite_original_in_place",
        "-tagsFromFile",
        originalFile,
        ...tags,
      ],
    },
  );
};

async function copyMetadata(
  originalFile: string,
  outputFile: string,
): Promise<void> {
  await copyTags(originalFile, outputFile, []);
}

/**
 * The upscalers work on the stored pixels and ignore the EXIF orientation.
 * Photos taken with a rotated phone would come out lying on their side.
 */
async function keepOrientation(
  originalFile: string,
  outputFile: string,
): Promise<void> {
  try {
    const { orientation } = await sharp(originalFile).metadata();
    if (!orientation || orientation === 1) return;
    await copyTags(originalFile, outputFile, ["-Orientation"]);
  } catch (error) {
    console.warn("⚠️ Could not keep the orientation of the photo: ", error);
  }
}

/** Copy all metadata of the original, or only what is needed to display it. */
export async function transferMetadata(
  originalFile: string,
  outputFile: string,
  copyAll: boolean | undefined,
): Promise<void> {
  if (copyAll) await copyMetadata(originalFile, outputFile);
  else await keepOrientation(originalFile, outputFile);
}

/** ExifTool keeps a process running, which would lock files while updating. */
export async function closeMetadataTool(): Promise<void> {
  await exiftool.end().catch(() => {});
}
