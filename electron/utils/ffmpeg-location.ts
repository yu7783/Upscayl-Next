// Also used by the command line tool: no Electron imports here.
import fs from "fs";
import path from "path";

/** Folder of the FFmpeg copy that was installed from inside the app. */
export const getManagedFfmpegDir = (userDataDir: string): string =>
  path.join(userDataDir, "ffmpeg");

export function findManagedBinary(
  userDataDir: string,
  tool: "ffmpeg" | "ffprobe",
): string | null {
  const extension = process.platform === "win32" ? ".exe" : "";
  const file = path.join(
    getManagedFfmpegDir(userDataDir),
    `${tool}${extension}`,
  );
  return fs.existsSync(file) ? file : null;
}
