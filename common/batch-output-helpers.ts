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

/** What upscayl-bin itself calls the outputs of the sorted inputs. */
const binaryOutputs = (
  inputNames: readonly string[],
  format: string,
): BatchOutput[] => {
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
};

/**
 * Work out which output file belongs to which input of a folder upscale.
 *
 * upscayl-bin replaces the extension ("photo.jpg" -> "photo.png"). When two
 * neighbouring inputs share a stem, the later one keeps its full name instead
 * ("a.jpg", "a.png" -> "a.png", "a.png.png"). It only looks at the previous
 * name and is case sensitive, so "a.jpg", "a.k.jpg", "a.png" or "A.jpg",
 * "a.png" would write one file twice. Those get another name here, and
 * `stagedInputNames` says how to make the binary write it.
 */
export function mapBatchOutputs(
  inputNames: readonly string[],
  format: string,
): BatchOutput[] {
  // NTFS and APFS ignore case.
  const used = new Set<string>();
  return binaryOutputs(inputNames, format).map(({ input, output }) => {
    let candidate = output;
    if (used.has(candidate.toLowerCase())) candidate = `${input}.${format}`;
    for (let i = 2; used.has(candidate.toLowerCase()); i += 1) {
      candidate = `${splitName(input).stem}_${i}.${format}`;
    }
    used.add(candidate.toLowerCase());
    return { input, output: candidate };
  });
}

/**
 * The binary cannot be told how to name its results. If it would not follow
 * `mapBatchOutputs` for these inputs, this returns the names (input -> staged
 * name) to give them in a staging folder. Otherwise null.
 */
export function stagedInputNames(
  inputNames: readonly string[],
  format: string,
): Map<string, string> | null {
  const wanted = mapBatchOutputs(inputNames, format);
  const natural = binaryOutputs(inputNames, format);
  if (wanted.every(({ output }, i) => output === natural[i].output)) return null;
  // All stems differ now, so each result is the staged name plus the format.
  return new Map(
    wanted.map(({ input, output }) => [
      input,
      `${output.slice(0, -(format.length + 1))}.${splitName(input).extension}`,
    ]),
  );
}
