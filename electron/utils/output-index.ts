// Also used by the command line tool: no Electron imports here.
import fs from "fs";
import path from "path";

/**
 * Remembers which source every result was made from. Without it, "photo.jpg" of
 * another folder would get the result of the first "photo.jpg".
 */

type Source = { path: string; size: number; mtimeMs: number };

const INDEX_FILE = "output-index.json";
const MAX_ENTRIES = 5000;

const keyOf = (file: string) => {
  const resolved = path.resolve(file);
  return process.platform === "win32" ? resolved.toLowerCase() : resolved;
};

type Index = Record<string, Source[]>;

/** A batch asks once per file, so the parsed index is kept while unchanged. */
let cache: { stamp: string; data: Index } | undefined;

/** A missing or damaged file only means that nothing is known. */
const load = (indexDir: string): Index => {
  try {
    const file = path.join(indexDir, INDEX_FILE);
    const { size, mtimeMs } = fs.statSync(file);
    const stamp = `${file}:${size}:${mtimeMs}`;
    if (cache?.stamp === stamp) return cache.data;
    const data = JSON.parse(fs.readFileSync(file, "utf8"));
    if (!data || typeof data !== "object" || Array.isArray(data)) return {};
    cache = { stamp, data };
    return data;
  } catch {
    return {};
  }
};

const identify = (files: readonly string[]): Source[] | null => {
  try {
    return files.map((file) => {
      const { size, mtimeMs } = fs.statSync(file);
      return { path: keyOf(file), size, mtimeMs };
    });
  } catch {
    return null;
  }
};

const save = (indexDir: string, outFile: string, sources: Source[]) => {
  const index = { ...load(indexDir) };
  const key = keyOf(outFile);
  // Re-inserted at the end, so the oldest entries are dropped first.
  delete index[key];
  index[key] = sources;
  const keys = Object.keys(index);
  keys.slice(0, keys.length - MAX_ENTRIES).forEach((old) => delete index[old]);
  const target = path.join(indexDir, INDEX_FILE);
  const temporary = `${target}.${process.pid}.tmp`;
  try {
    fs.mkdirSync(indexDir, { recursive: true });
    fs.writeFileSync(temporary, JSON.stringify(index), "utf8");
    fs.renameSync(temporary, target);
  } catch (error) {
    // Only the reuse of this result is affected.
    console.warn("⚠️ Could not update the output index: ", error);
    fs.rmSync(temporary, { force: true });
  }
};

export type ResolvedOutput = {
  file: string;
  /** `file` already is the result for this source. */
  reuse: boolean;
  /** Call after a successful run. */
  record: () => void;
};

type ResolveOptions = {
  reuseUnrecorded?: boolean;
  /** Numbered names that belong to other results of the same run. */
  isTaken?: (file: string) => boolean;
};

/**
 * Pick the output file for `source`: `baseFile`, or "name (1).ext", ... if the
 * earlier names belong to other sources. With `overwrite` it is always
 * `baseFile`. Results without a record come from older versions and are only
 * taken under the base name, unless `reuseUnrecorded` is false.
 */
export function resolveOutput(
  indexDir: string,
  baseFile: string,
  source: string | readonly string[],
  overwrite: boolean,
  { reuseUnrecorded = true, isTaken }: ResolveOptions = {},
): ResolvedOutput {
  const sources = identify(typeof source === "string" ? [source] : source);
  const result = (file: string, reuse: boolean): ResolvedOutput => ({
    file,
    reuse,
    record: () => {
      if (sources) save(indexDir, file, sources);
    },
  });
  if (overwrite) return result(baseFile, false);

  let index: Index | undefined;
  const extension = path.extname(baseFile);
  const stem = baseFile.slice(0, baseFile.length - extension.length);
  for (let i = 0; ; i += 1) {
    const file = i === 0 ? baseFile : `${stem} (${i})${extension}`;
    if (i > 0 && isTaken?.(file)) continue;
    if (!fs.existsSync(file)) return result(file, false);
    index ??= load(indexDir);
    const recorded = index[keyOf(file)];
    if (!recorded) {
      if (i === 0 && reuseUnrecorded) return result(file, true);
    } else if (JSON.stringify(recorded) === JSON.stringify(sources)) {
      return result(file, true);
    }
  }
}
