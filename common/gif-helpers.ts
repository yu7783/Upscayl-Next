export type GifFrame = {
  name: string;
  /** How long the frame is shown, in hundredths of a second as in the file. */
  delay: number;
};

const DEFAULT_DELAY = 10;

export const isGifPath = (filePath: string): boolean =>
  /\.gif$/i.test(filePath);

/** Pair the extracted frames with the delays FFprobe reports per packet. */
export function pairGifDelays(
  names: readonly string[],
  packets: ReadonlyArray<{ duration_time?: string }>,
): GifFrame[] {
  return names.map((name, index) => {
    const seconds = Number(packets[index]?.duration_time);
    const delay = Math.round(seconds * 100);
    return { name, delay: delay > 0 ? delay : DEFAULT_DELAY };
  });
}

/** Frames visible between `start` and `end` (seconds), shortened to fit. */
export function trimGifFrames(
  frames: readonly GifFrame[],
  start: number,
  end: number,
): GifFrame[] {
  const from = Math.round(start * 100);
  const to = Math.round(end * 100);
  const result: GifFrame[] = [];
  let position = 0;
  for (const frame of frames) {
    const visible =
      Math.min(position + frame.delay, to) - Math.max(position, from);
    if (visible > 0) result.push({ name: frame.name, delay: visible });
    position += frame.delay;
  }
  return result;
}

/** Merge frames that repeat the previous picture into one longer frame. */
export function mergeRepeatedFrames(
  frames: readonly GifFrame[],
  hashOf: (name: string) => string,
): GifFrame[] {
  const result: GifFrame[] = [];
  let previousHash: string | null = null;
  for (const frame of frames) {
    const hash = hashOf(frame.name);
    const last = result[result.length - 1];
    // GIF stores the delay in 16 bits.
    if (last && hash === previousHash && last.delay + frame.delay <= 65535) {
      last.delay += frame.delay;
    } else {
      result.push({ ...frame });
    }
    previousHash = hash;
  }
  return result;
}

/** FFmpeg concat list that shows every frame for its own time. */
export function buildGifConcatList(
  frames: readonly GifFrame[],
  dir: string,
): string {
  const folder = dir.replace(/\\/g, "/").replace(/'/g, "'\\''");
  return (
    "ffconcat version 1.0\n" +
    frames
      .map(
        ({ name, delay }) =>
          // The frame rate sets the clock to 1/100 s, which GIF uses as well.
          `file '${folder}/${name}'\noption framerate 100\nduration ${(delay / 100).toFixed(2)}\n`,
      )
      .join("")
  );
}

export const buildGifPaletteArgs = (
  listFile: string,
  paletteFile: string,
): string[] => [
  "-y",
  "-f",
  "concat",
  "-safe",
  "0",
  "-i",
  listFile,
  "-vf",
  "palettegen=reserve_transparent=1",
  "-update",
  "1",
  "-frames:v",
  "1",
  paletteFile,
];

export const buildGifEncodeArgs = ({
  listFile,
  paletteFile,
  outputFile,
  loop,
  finalDelay,
  scale = 1,
}: {
  listFile: string;
  paletteFile: string;
  outputFile: string;
  /** As libvips reports it: 0 = forever, 1 = play once. */
  loop: number;
  finalDelay: number;
  /** How much larger the frames are than the original ones. */
  scale?: number;
}): string[] => [
  "-y",
  "-f",
  "concat",
  "-safe",
  "0",
  "-i",
  listFile,
  "-i",
  paletteFile,
  "-lavfi",
  // GIF pixels are either visible or not, so enlarged outlines look like stairs.
  // Rounding the mask first smooths them. This much keeps single pixels alive.
  (scale > 1
    ? `[0:v]format=gbrap,gblur=sigma=${(scale * 0.45).toFixed(2)}:planes=8,format=rgba[smooth];[smooth]`
    : "[0:v]") +
    "[1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle:alpha_threshold=128",
  "-fps_mode",
  "passthrough",
  "-loop",
  // FFmpeg counts repetitions: 0 = forever, -1 = none.
  String(loop <= 0 ? 0 : loop === 1 ? -1 : loop - 1),
  "-final_delay",
  String(finalDelay),
  outputFile,
];
