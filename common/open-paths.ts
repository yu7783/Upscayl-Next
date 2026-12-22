import { isComicArchive } from "./batch-folder-helpers";
import { imageFormats } from "./image-formats";
import { isVideoPath } from "./video-formats";

/** A file or folder given to the app by Explorer or by drag and drop. */
export type OpenedPath = { path: string; isFolder: boolean };

export type OpenedSelection =
  | { kind: "videos"; paths: string[] }
  | { kind: "batch"; folder: string; files: string[] }
  | { kind: "image"; path: string }
  | { kind: "invalid" };

const isImagePath = (path: string) => {
  const extension = path.split(".").pop()?.toLowerCase() ?? "";
  return (
    extension === "jfif" ||
    (imageFormats as readonly string[]).includes(extension)
  );
};

const parentOf = (path: string) => path.replace(/[\\/][^\\/]*$/, "");

/** Decide what to do with everything that was opened at once. */
export function resolveOpenedPaths(
  items: readonly OpenedPath[],
): OpenedSelection {
  // One batch has one source, so the first folder or comic wins.
  const source = items.find(
    ({ path, isFolder }) => isFolder || isComicArchive(path),
  );
  if (source) return { kind: "batch", folder: source.path, files: [] };

  const files = items.map(({ path }) => path);
  const videos = files.filter(isVideoPath);
  if (videos.length > 0) return { kind: "videos", paths: videos };

  const images = files.filter(isImagePath);
  if (images.length === 0) return { kind: "invalid" };
  if (images.length === 1) return { kind: "image", path: images[0] };
  const folder = parentOf(images[0]);
  return {
    kind: "batch",
    folder,
    files: images
      .filter((path) => parentOf(path) === folder)
      .map((path) => path.slice(folder.length + 1)),
  };
}
