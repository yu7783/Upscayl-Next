import { imageFormats } from "./image-formats";

/** Folders the app itself writes: "upscayl_png_model_4x", "upscayl_jpg_model_1920px". */
const OUTPUT_FOLDER = /^upscayl_(png|jpg|jpeg|webp)_.+_\d+(x|px)$/i;

/** Results of earlier runs and temporary folders must never be upscaled again. */
export function isGeneratedFolder(name: string): boolean {
  return name === ".upscayl-tmp" || OUTPUT_FOLDER.test(name);
}

export function buildBatchFolderName({
  saveImageAs,
  model,
  scale,
  useCustomWidth,
  customWidth,
}: {
  saveImageAs: string;
  model: string;
  scale: string;
  useCustomWidth?: boolean;
  customWidth?: string | null;
}): string {
  const size = useCustomWidth && customWidth ? `${customWidth}px` : `${scale}x`;
  return `upscayl_${saveImageAs}_${model}_${size}`;
}

/** Comic book archives are plain ZIP files full of images. */
export function isComicArchive(filePath: string): boolean {
  return /\.cbz$/i.test(filePath);
}

/** Pages the upscaler can read. macOS adds "._page.jpg" files without a picture. */
export function isComicPage(entryName: string): boolean {
  const name = entryName.split("/").pop() ?? "";
  if (name.startsWith("._")) return false;
  const extension = name.includes(".") ? name.split(".").pop()! : "";
  return (imageFormats as readonly string[]).includes(extension.toLowerCase());
}

/** Keep an archive path relative, whatever the original archive contained. */
export function sanitizeArchivePath(name: string): string {
  return name
    .replace(/\\/g, "/")
    .replace(/^[a-z]:/i, "")
    .split("/")
    .filter((part) => part !== "" && part !== "." && part !== "..")
    .join("/");
}

/** New names for the upscaled pages, unique within the archive. */
export function mapComicPageNames(
  names: readonly string[],
  format: string,
): Map<string, string> {
  const pages = names.filter(isComicPage);
  const used = new Set(
    names.filter((name) => !isComicPage(name)).map((n) => n.toLowerCase()),
  );
  const result = new Map<string, string>();
  for (const page of pages) {
    const stem = page.slice(0, page.lastIndexOf("."));
    let candidate = `${stem}.${format}`;
    if (used.has(candidate.toLowerCase())) candidate = `${page}.${format}`;
    for (let i = 2; used.has(candidate.toLowerCase()); i += 1) {
      candidate = `${stem}_${i}.${format}`;
    }
    used.add(candidate.toLowerCase());
    result.set(page, candidate);
  }
  return result;
}

/**
 * ZIP entry names carry no reliable encoding. Archives made with Japanese
 * Windows tools use Shift_JIS without saying so.
 */
export function decodeArchiveName(raw: Uint8Array, isUtf8: boolean): string {
  for (const encoding of isUtf8 ? ["utf-8"] : ["utf-8", "shift_jis"]) {
    try {
      return new TextDecoder(encoding, { fatal: true }).decode(raw);
    } catch {}
  }
  return new TextDecoder("latin1").decode(raw);
}
