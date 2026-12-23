// Also used by the command line tool: no Electron imports here.
import fs from "fs";
import path from "path";
import {
  isComicArchive,
  isGeneratedFolder,
} from "../../common/batch-folder-helpers";
import { isBatchImage } from "../../common/batch-output-helpers";

export type BatchFolder = {
  /** Folder relative to the input folder, "" for the input folder itself. */
  relative: string;
  images: string[];
  comics: string[];
};

/**
 * Folders below `inputDir` that contain something to upscale. Earlier results,
 * `excludedDirs` and symbolic links are skipped.
 */
export function collectBatchFolders(
  inputDir: string,
  { recursive, excludedDirs }: { recursive: boolean; excludedDirs: string[] },
): BatchFolder[] {
  const normalize = (dir: string) => {
    const resolved = path.resolve(dir);
    return process.platform === "win32" ? resolved.toLowerCase() : resolved;
  };
  const excluded = new Set(excludedDirs.map(normalize));
  const folders: BatchFolder[] = [];
  const visit = (relative: string) => {
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(path.join(inputDir, relative), {
        withFileTypes: true,
      });
    } catch (error) {
      // One locked subfolder must not end the whole batch.
      if (relative === "") throw error;
      console.warn("⚠️ Skipping unreadable folder: ", relative, error);
      return;
    }
    const files = entries.filter((e) => e.isFile()).map((e) => e.name);
    const images = files.filter(isBatchImage);
    const comics = files.filter(isComicArchive);
    if (images.length > 0 || comics.length > 0) {
      folders.push({ relative, images, comics });
    }
    if (!recursive) return;
    for (const entry of entries) {
      const child = path.join(relative, entry.name);
      if (
        entry.isDirectory() &&
        !isGeneratedFolder(entry.name) &&
        !excluded.has(normalize(path.join(inputDir, child)))
      ) {
        visit(child);
      }
    }
  };
  visit("");
  return folders;
}

/**
 * Results are named like their sources, so writing into a source folder would
 * replace the originals.
 */
export function assertSeparateFolders(
  inputDir: string,
  outputRoot: string,
  folders: readonly BatchFolder[],
): void {
  const identity = (dir: string) => {
    let resolved = path.resolve(dir);
    try {
      // Follows links and junctions.
      resolved = fs.realpathSync.native(resolved);
    } catch {
      // Not created yet.
    }
    return process.platform === "win32" ? resolved.toLowerCase() : resolved;
  };
  const sources = new Set(
    folders.map(({ relative }) => identity(path.join(inputDir, relative))),
  );
  for (const { relative } of folders) {
    const target = path.join(outputRoot, relative);
    if (sources.has(identity(target))) {
      throw new Error(
        `The output folder must not be a source folder: ${target}. Choose another output folder.`,
      );
    }
  }
}
