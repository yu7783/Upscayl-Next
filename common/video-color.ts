/**
 * Colour handling of the video pipeline.
 *
 * Frames travel as RGB (PNG) or JFIF JPEG, which is always BT.601 full range.
 * Every conversion is spelled out: left to itself FFmpeg converts with BT.601
 * in both directions and tags nothing, while players read HD video as BT.709.
 */
import { VideoIntermediateFormat, VideoSourceColor } from "./types/types";

const HDR_TRANSFERS = ["smpte2084", "arib-std-b67"];

const MATRIX_NAMES: Record<string, VideoSourceColor["matrix"]> = {
  bt709: "bt709",
  bt470bg: "bt601",
  smpte170m: "bt601",
  fcc: "fcc",
  smpte240m: "smpte240m",
  bt2020nc: "bt2020",
  bt2020c: "bt2020",
  gbr: "rgb",
};

/** Read the colour description from an FFprobe video stream. */
export function resolveSourceColor(stream: {
  pix_fmt?: string;
  color_space?: string;
  color_range?: string;
  color_transfer?: string;
  color_primaries?: string;
  height?: number;
}): VideoSourceColor {
  const pixFmt = stream.pix_fmt ?? "";
  const isRgb = /^(rgb|bgr|gbr|argb|abgr|0rgb|0bgr|pal8|x2rgb|x2bgr)/.test(
    pixFmt,
  );
  const matrix = isRgb
    ? "rgb"
    : (MATRIX_NAMES[stream.color_space ?? ""] ??
      // Unspecified: the common convention of players.
      ((stream.height ?? 0) >= 720 ? "bt709" : "bt601"));
  return {
    matrix,
    range:
      stream.color_range === "pc" || pixFmt.startsWith("yuvj") ? "pc" : "tv",
    transfer: stream.color_transfer ?? null,
    primaries: stream.color_primaries ?? null,
    chroma:
      isRgb || pixFmt.includes("444")
        ? "444"
        : pixFmt.includes("422")
          ? "422"
          : "420",
  };
}

export const isHdrSource = (color: VideoSourceColor): boolean =>
  HDR_TRANSFERS.includes(color.transfer ?? "");

const EXACT = "flags=accurate_rnd+full_chroma_int";

/** Filters that turn source frames into correct RGB PNG or JFIF JPEG frames. */
export function buildExtractColorFilters(
  color: VideoSourceColor,
  format: VideoIntermediateFormat,
  toneMap = false,
): string[] {
  const filters: string[] = [];
  let { matrix, range } = color;

  if (toneMap && isHdrSource(color)) {
    const matrixIn = matrix === "bt2020" ? "2020_ncl" : "709";
    filters.push(
      `zscale=tin=${color.transfer}:min=${matrixIn}:pin=2020:rin=${range === "pc" ? "full" : "limited"}:t=linear:npl=100`,
      "format=gbrpf32le",
      "zscale=p=709",
      "tonemap=hable:desat=0",
      "zscale=t=709:m=gbr:r=full",
      "format=gbrp",
    );
    matrix = "rgb";
  }

  const input =
    matrix === "rgb" ? "" : `in_color_matrix=${matrix}:in_range=${range}:`;

  if (format === "png") {
    if (input) filters.push(`scale=${input}${EXACT}`, "format=rgb24");
    else if (filters.length) filters.push("format=rgb24");
    return filters;
  }

  const jpegFormat = `format=yuvj${color.chroma}p`;
  const jpegOut = `out_color_matrix=bt601:out_range=pc:${EXACT}`;
  if (matrix === "bt601") {
    // Only the range changes, which needs no round trip through RGB.
    filters.push(`scale=${input}${jpegOut}`, jpegFormat);
  } else {
    if (input) filters.push(`scale=${input}${EXACT}`, "format=gbrp");
    filters.push(`scale=${jpegOut}`, jpegFormat);
  }
  return filters;
}

/** Filters that turn upscaled frames into limited range BT.709. */
export function buildEncodeColorFilters(
  format: VideoIntermediateFormat,
): string[] {
  return [
    // Through RGB: not every FFmpeg converts the matrix from YUV to YUV.
    format === "jpg"
      ? `scale=in_color_matrix=bt601:in_range=pc:${EXACT}`
      : `scale=${EXACT}`,
    "format=gbrp",
  ];
}

export const ENCODE_OUTPUT_COLOR_FILTERS = [
  `scale=out_color_matrix=bt709:out_range=tv:${EXACT}`,
  "format=yuv420p",
  "setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709",
];

export const BT709_OUTPUT_ARGS = [
  "-colorspace",
  "bt709",
  "-color_primaries",
  "bt709",
  "-color_trc",
  "bt709",
  "-color_range",
  "tv",
];
