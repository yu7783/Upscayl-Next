import fs from "fs";
import path from "path";

/** Add "_1", "_2", ... so an existing file is never replaced. */
export function getUniqueOutputPath(folder: string, fileName: string): string {
  const parsed = path.parse(fileName);
  let candidate = path.join(folder, fileName);
  let index = 1;
  while (fs.existsSync(candidate)) {
    candidate = path.join(folder, `${parsed.name}_${index}${parsed.ext}`);
    index += 1;
  }
  return candidate;
}
