import fs from "fs";
import path from "path";
import { Transform } from "stream";
import { pipeline } from "stream/promises";
import yauzl from "yauzl";
import yazl from "yazl";
import {
  decodeArchiveName,
  isComicPage,
  mapComicPageNames,
  sanitizeArchivePath,
} from "../../common/batch-folder-helpers";

type ArchiveEntry = { name: string; entry: yauzl.Entry };

const UTF8_NAME_FLAG = 0x800;

/** Unpacked bytes allowed, so a small archive cannot fill the disk. */
export const COMIC_LIMITS = {
  entryBytes: 512 * 1024 * 1024,
  totalBytes: 8 * 1024 * 1024 * 1024,
};

/** Counts what really comes out: the sizes in the header can be anything. */
function createSizeLimit() {
  let total = 0;
  return (name: string) => {
    let size = 0;
    return new Transform({
      transform(chunk: Buffer, _encoding, callback) {
        size += chunk.length;
        total += chunk.length;
        if (
          size > COMIC_LIMITS.entryBytes ||
          total > COMIC_LIMITS.totalBytes
        ) {
          callback(new Error(`The archive unpacks to too much data: ${name}`));
          return;
        }
        callback(null, chunk);
      },
    });
  };
}

async function openArchive(file: string): Promise<{
  zip: yauzl.ZipFile;
  entries: ArchiveEntry[];
}> {
  const zip = await new Promise<yauzl.ZipFile>((resolve, reject) =>
    yauzl.open(
      file,
      // Names are decoded and cleaned here instead of by yauzl.
      { lazyEntries: true, autoClose: false, decodeStrings: false },
      (error, opened) => (error ? reject(error) : resolve(opened)),
    ),
  );
  try {
    const entries = await new Promise<ArchiveEntry[]>((resolve, reject) => {
      const found: ArchiveEntry[] = [];
      const seen = new Set<string>();
      zip.on("error", reject);
      zip.on("end", () => resolve(found));
      zip.on("entry", (entry: yauzl.Entry) => {
        const raw = entry.fileName as unknown as Buffer;
        const decoded = decodeArchiveName(
          raw,
          (entry.generalPurposeBitFlag & UTF8_NAME_FLAG) !== 0,
        );
        const name = sanitizeArchivePath(decoded);
        const isFolder = /[\\/]$/.test(decoded);
        if (!isFolder && name && !name.startsWith("__MACOSX/")) {
          if (entry.generalPurposeBitFlag & 1) {
            reject(new Error("Password-protected archives are not supported."));
            return;
          }
          if (!seen.has(name)) {
            seen.add(name);
            found.push({ name, entry });
          }
        }
        zip.readEntry();
      });
      zip.readEntry();
    });
    return { zip, entries };
  } catch (error) {
    zip.close();
    throw error;
  }
}

const openEntry = (zip: yauzl.ZipFile, entry: yauzl.Entry) =>
  new Promise<NodeJS.ReadableStream>((resolve, reject) =>
    zip.openReadStream(entry, (error, stream) =>
      error ? reject(error) : resolve(stream),
    ),
  );

/**
 * Unpack the pages as "00001.jpg", "00002.png", ... into `dir`.
 * Returns the numbered file of each page, in the order of the archive.
 */
export async function extractComicPages(
  file: string,
  dir: string,
  throwIfStopped: () => void = () => {},
): Promise<Map<string, string>> {
  const { zip, entries } = await openArchive(file);
  try {
    const pages = new Map<string, string>();
    const limit = createSizeLimit();
    for (const { name, entry } of entries) {
      if (!isComicPage(name)) continue;
      throwIfStopped();
      const numbered = `${String(pages.size + 1).padStart(5, "0")}${path.posix.extname(name).toLowerCase()}`;
      await pipeline(
        await openEntry(zip, entry),
        limit(name),
        fs.createWriteStream(path.join(dir, numbered)),
      );
      pages.set(name, numbered);
    }
    return pages;
  } finally {
    zip.close();
  }
}

export async function countComicPages(file: string): Promise<number> {
  const { zip, entries } = await openArchive(file);
  zip.close();
  return entries.filter(({ name }) => isComicPage(name)).length;
}

/**
 * Write `target` with the same content as `source`, but with the pages taken
 * from `upscaled` (original entry name -> new file). ComicInfo.xml and other
 * files are kept. An unfinished archive never replaces an existing one.
 */
export async function writeUpscaledComic({
  source,
  target,
  upscaled,
  format,
}: {
  source: string;
  target: string;
  upscaled: Map<string, string>;
  format: string;
}): Promise<void> {
  const { zip, entries } = await openArchive(source);
  const temporary = `${target}.part`;
  try {
    const names = mapComicPageNames(
      entries.map(({ name }) => name),
      format,
    );
    const output = new yazl.ZipFile();
    const stream = output.outputStream as unknown as Transform;
    // Ends the pipeline below, which closes the file before it is removed.
    const fail = (error: Error) => stream.destroy(error);
    output.on("error", fail);
    const written = pipeline(stream, fs.createWriteStream(temporary));
    // Reported by the await below; must not count as unhandled before that.
    written.catch(() => {});
    const limit = createSizeLimit();
    for (const { name, entry } of entries) {
      const page = upscaled.get(name);
      if (page) {
        // Images are compressed already.
        output.addFile(page, names.get(name)!, { compress: false });
      } else {
        // Streamed: other files of an archive can be of any size.
        output.addReadStreamLazy(name, (callback) => {
          const counted = limit(name);
          counted.on("error", fail);
          openEntry(zip, entry).then((source) => {
            source.on("error", fail);
            callback(null, source.pipe(counted));
          }, fail);
        });
      }
    }
    output.end();
    await written;
    fs.renameSync(temporary, target);
  } finally {
    zip.close();
    fs.rmSync(temporary, { force: true });
  }
}
