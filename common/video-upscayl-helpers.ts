import { HardwareVideoEncoder, VideoCodec } from "./types/types";

const HW_ENCODER_PRIORITY: Record<VideoCodec, HardwareVideoEncoder[]> = {
  h264: ["h264_nvenc", "h264_amf", "h264_qsv", "h264_videotoolbox"],
  h265: ["hevc_nvenc", "hevc_amf", "hevc_qsv", "hevc_videotoolbox"],
  vp9: [],
};

/**
 * Pick the fastest working hardware encoder for the requested codec, or null
 * to use optimized CPU software encoding.
 */
export function resolveHardwareEncoder(
  codec: VideoCodec,
  availableHwEncoders: readonly HardwareVideoEncoder[],
): HardwareVideoEncoder | null {
  const candidates = HW_ENCODER_PRIORITY[codec] ?? [];
  for (const candidate of candidates) {
    if (availableHwEncoders.includes(candidate)) {
      return candidate;
    }
  }
  return null;
}

/**
 * Parse a user time input such as `"5"`, `"12.5"`, `"01:30"`, or `"1:02:15.5"`
 * into seconds. Returns null for empty or invalid inputs.
 */
export function parseTimeInput(raw?: string | number | null): number | null {
  if (raw === null || raw === undefined) return null;
  if (typeof raw === "number") {
    return Number.isFinite(raw) && raw >= 0 ? raw : null;
  }
  const text = raw.trim();
  if (!text) return null;

  if (!text.includes(":")) {
    const val = Number(text);
    return Number.isFinite(val) && val >= 0 ? val : null;
  }

  const parts = text.split(":").map(Number);
  if (parts.length < 2 || parts.length > 3 || parts.some((p) => !Number.isFinite(p) || p < 0)) {
    return null;
  }

  if (parts.length === 2) {
    return parts[0] * 60 + parts[1];
  }
  return parts[0] * 3600 + parts[1] * 60 + parts[2];
}

export function estimateVideoOutputDimensions({
  width,
  height,
  scale,
  useCustomWidth,
  customWidth,
}: {
  width: number;
  height: number;
  scale: string;
  useCustomWidth: boolean;
  customWidth: number;
}): { width: number; height: number } | null {
  if (width <= 0 || height <= 0) return null;

  let outWidth: number;
  let outHeight: number;

  if (useCustomWidth && customWidth > 0) {
    outWidth = Math.round(customWidth);
    outHeight = Math.round((customWidth * height) / width);
  } else {
    const factor = Number(scale);
    if (!Number.isFinite(factor) || factor <= 0) return null;
    outWidth = Math.round(width * factor);
    outHeight = Math.round(height * factor);
  }

  // Matches the even-dimension padding filter used during encoding.
  return {
    width: Math.ceil(outWidth / 2) * 2,
    height: Math.ceil(outHeight / 2) * 2,
  };
}

export function formatVideoDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "0:00";
  const rounded = Math.round(seconds);
  const hours = Math.floor(rounded / 3600);
  const minutes = Math.floor((rounded % 3600) / 60);
  const secs = rounded % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return hours > 0
    ? `${hours}:${pad(minutes)}:${pad(secs)}`
    : `${minutes}:${pad(secs)}`;
}
