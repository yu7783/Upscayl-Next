import { sanitizePath } from "@common/sanitize-path";

/** The address under which the page can load a file of the computer. */
export const localFileUrl = (path: string): string =>
  window.electron.localFileUrl?.(path) ?? "file:///" + sanitizePath(path);
