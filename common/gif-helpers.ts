import type { Effort } from "./orca";

export const isGifPath = (filePath: string): boolean =>
  /\.gif$/i.test(filePath);

/** Whether this file is upscaled into a GIF again. */
export const isKeptGif = (filePath: string, keepGif: boolean): boolean =>
  keepGif && isGifPath(filePath);

/** A GIF that stays a GIF has no effort levels: it is upscaled as medium. */
export const effortFor = (
  filePath: string,
  keepGif: boolean,
  effort: Effort,
): Effort => (isKeptGif(filePath, keepGif) ? "medium" : effort);
