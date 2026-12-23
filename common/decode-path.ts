import path from "path";

/**
 * Normalise a path sent by the renderer. It is a raw file system path: URL
 * decoding it would turn a file called "a%20b.png" into "a b.png".
 */
export default function decodePath(filePath: string): string {
  return path.normalize(filePath);
}
