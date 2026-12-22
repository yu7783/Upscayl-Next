// Also used by the command line tool: no Electron imports here.
import { execFile } from "child_process";
import crypto from "crypto";
import fs from "fs";
import path from "path";
import sharp from "sharp";
import { promisify } from "util";
import {
  buildGifConcatList,
  buildGifEncodeArgs,
  buildGifPaletteArgs,
  GifFrame,
  mergeRepeatedFrames,
  pairGifDelays,
  trimGifFrames,
} from "../../common/gif-helpers";
import { prepareFolderEdges } from "./transparent-input";

/**
 * Upscale an animated GIF into a new GIF. Every frame keeps its own duration,
 * transparent areas stay transparent and the number of loops is preserved.
 */
export async function upscaleGif({
  input,
  outputFile,
  workDir,
  ffprobe,
  trim,
  runFfmpeg,
  upscaleFolder,
  onEncoding,
  throwIfStopped = () => {},
}: {
  input: string;
  outputFile: string;
  /** Empty folder for temporary files. Removed by the caller. */
  workDir: string;
  ffprobe: string;
  trim?: { start: number; end: number } | null;
  runFfmpeg: (args: string[]) => Promise<void>;
  upscaleFolder: (
    inputDir: string,
    outputDir: string,
    frameCount: number,
  ) => Promise<void>;
  onEncoding?: (frameCount: number) => void;
  throwIfStopped?: () => void;
}): Promise<{ frames: number; skipped: number }> {
  const dir = (name: string) => {
    const folder = path.join(workDir, name);
    fs.mkdirSync(folder, { recursive: true });
    return folder;
  };
  const framesDir = dir("frames");
  await runFfmpeg([
    "-y",
    "-i",
    input,
    "-map",
    "0:v:0",
    "-fps_mode",
    "passthrough",
    "-pix_fmt",
    "rgba",
    "-compression_level",
    "1",
    path.join(framesDir, "frame_%08d.png"),
  ]);
  throwIfStopped();
  const names = fs.readdirSync(framesDir).sort();
  if (names.length === 0) throw new Error("The GIF contains no frames.");

  const { stdout } = await promisify(execFile)(
    ffprobe,
    [
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "packet=duration_time",
      "-of",
      "json",
      input,
    ],
    { windowsHide: true, maxBuffer: 64 * 1024 * 1024 },
  );
  let frames: GifFrame[] = pairGifDelays(
    names,
    JSON.parse(stdout).packets ?? [],
  );
  if (trim) frames = trimGifFrames(frames, trim.start, trim.end);
  if (frames.length === 0) {
    throw new Error("The selected time range contains no frames.");
  }
  const selected = frames.length;
  frames = mergeRepeatedFrames(frames, (name) =>
    crypto
      .createHash("sha1")
      .update(fs.readFileSync(path.join(framesDir, name)))
      .digest("hex"),
  );
  const wanted = new Set(frames.map(({ name }) => name));
  for (const name of names) {
    if (!wanted.has(name)) fs.rmSync(path.join(framesDir, name));
  }

  const preparedDir = await prepareFolderEdges(
    framesDir,
    Array.from(wanted),
    "png",
    dir("prepared"),
    throwIfStopped,
  );
  const upscaledDir = dir("upscaled");
  await upscaleFolder(preparedDir, upscaledDir, frames.length);
  throwIfStopped();
  for (const { name } of frames) {
    if (!fs.existsSync(path.join(upscaledDir, name))) {
      throw new Error(`Expected upscaled frame was not produced: ${name}`);
    }
  }

  onEncoding?.(frames.length);
  const { loop = 0, width = 0 } = await sharp(input, {
    animated: true,
  }).metadata();
  const upscaled = await sharp(
    path.join(upscaledDir, frames[0].name),
  ).metadata();
  const listFile = path.join(workDir, "frames.txt");
  const paletteFile = path.join(workDir, "palette.png");
  fs.writeFileSync(listFile, buildGifConcatList(frames, upscaledDir), "utf8");
  // Two steps: doing both at once would hold every frame in memory.
  await runFfmpeg(buildGifPaletteArgs(listFile, paletteFile));
  await runFfmpeg(
    buildGifEncodeArgs({
      listFile,
      paletteFile,
      outputFile,
      loop,
      finalDelay: frames[frames.length - 1].delay,
      scale: width > 0 ? (upscaled.width ?? 0) / width : 1,
    }),
  );
  return { frames: selected, skipped: selected - frames.length };
}
