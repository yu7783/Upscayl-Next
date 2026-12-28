import { imageFormats } from "./image-formats";

/** Comic book archives are plain ZIP files full of images. */
export function isComicArchive(filePath: string): boolean {
  return /\.cbz$/i.test(filePath);
}
