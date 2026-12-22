import { imageFormats } from "./image-formats";

export type BatchOutput = { input: string; output: string };

const splitName = (name: string): { stem: string; extension: string } => {
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return { stem: name, extension: "" };
  return { stem: name.slice(0, dot), extension: name.slice(dot + 1) };
};

export function isBatchImage(name: string): boolean {
  return (imageFormats as readonly string[]).includes(
    splitName(name).extension.toLowerCase(),
  );
}

/**
 * Work out which output file belongs to which input of a folder upscale.
 *
 * upscayl-bin replaces the extension ("photo.jpg" -> "photo.png"). When two
 * inputs share a stem, the later one keeps its full name instead
 * ("a.jpg", "a.png" -> "a.png", "a.png.png").
 */
export function mapBatchOutputs(
  inputNames: readonly string[],
  format: string,
): BatchOutput[] {
  let previousStem: string | null = null;
  return inputNames
    .filter(isBatchImage)
    .sort()
    .map((input) => {
      const { stem } = splitName(input);
      if (stem === previousStem) return { input, output: `${input}.${format}` };
      previousStem = stem;
      return { input, output: `${stem}.${format}` };
    });
}
