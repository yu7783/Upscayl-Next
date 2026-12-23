import { spawnSync } from "child_process";
import { app } from "electron";
import fs from "fs";
import path from "path";
import decodePath from "../../common/decode-path";
import { parseSourceStreams } from "../../common/media-streams";
import {
  FfmpegStatus,
  HardwareVideoEncoder,
  VideoMediaInfo,
} from "../../common/types/types";
import { FEATURE_FLAGS } from "../../common/feature-flags";
import { findVideoStream, parseFrameRate } from "../../common/video-upscayl-helpers";
import { resolveSourceColor } from "../../common/video-color";
import { findExecutable } from "../utils/find-executable";
import { findManagedBinary } from "../utils/ffmpeg-location";
import { getPlatform } from "../utils/get-device-specs";
import { execPath } from "../utils/get-resource-paths";

const binExt = () => (getPlatform() === "win" ? ".exe" : "");

const ALL_HW_ENCODERS: HardwareVideoEncoder[] = [
  "h264_nvenc",
  "hevc_nvenc",
  "h264_amf",
  "hevc_amf",
  "h264_qsv",
  "hevc_qsv",
  "h264_videotoolbox",
  "hevc_videotoolbox",
];

const hwEncoderCache = new Map<string, HardwareVideoEncoder[]>();

/**
 * Resolve the executable path for `ffmpeg` or `ffprobe`.
 *
 * Resolution order:
 * 1. Explicit environment override (`UPSCAYL_FFMPEG_PATH` / `UPSCAYL_FFPROBE_PATH`)
 * 2. Bundled next to `upscayl-bin` inside `resources/bin`
 * 3. The copy installed from inside the app
 * 4. System `PATH`
 *
 * Always an absolute path or null: a bare name would let Windows run a program
 * lying in the current folder.
 */
export function resolveMediaBinary(tool: "ffmpeg" | "ffprobe"): string | null {
  const envKey =
    tool === "ffmpeg" ? "UPSCAYL_FFMPEG_PATH" : "UPSCAYL_FFPROBE_PATH";
  const fromEnv = process.env[envKey]?.trim();
  if (fromEnv && fs.existsSync(fromEnv)) {
    return fromEnv;
  }

  const binDir = path.dirname(execPath);
  const bundled = path.join(binDir, `${tool}${binExt()}`);
  if (fs.existsSync(bundled)) {
    return bundled;
  }

  return (
    findManagedBinary(app.getPath("userData"), tool) ?? findExecutable(tool)
  );
}

const probeBinaryVersion = (binaryPath: string): string | null => {
  try {
    const result = spawnSync(binaryPath, ["-version"], {
      encoding: "utf8",
      windowsHide: true,
      timeout: 5000,
    });
    if (result.error || result.status !== 0) {
      return null;
    }
    const firstLine = result.stdout?.split(/\r?\n/)[0]?.trim() ?? "";
    const match = firstLine.match(/version\s+([^\s]+)/i);
    return match ? match[1] : firstLine || "detected";
  } catch {
    return null;
  }
};

const testEncoderWorks = (
  ffmpegBin: string,
  encoder: HardwareVideoEncoder,
  size = "256x256",
  timeout = 4000,
): boolean => {
  try {
    const result = spawnSync(
      ffmpegBin,
      [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        `color=c=black:s=${size}:d=0.04`,
        "-frames:v",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
      ],
      {
        encoding: "utf8",
        windowsHide: true,
        timeout,
      },
    );
    return !result.error && result.status === 0;
  } catch {
    return false;
  }
};

/**
 * Probe which GPU hardware video encoders actually work on the user's machine.
 *
 * Results are cached per FFmpeg binary path so subsequent calls are instant.
 */
export function detectHardwareEncoders(
  ffmpegBin: string,
): HardwareVideoEncoder[] {
  const cached = hwEncoderCache.get(ffmpegBin);
  if (cached) return cached;

  const listed = spawnSync(ffmpegBin, ["-hide_banner", "-encoders"], {
    encoding: "utf8",
    windowsHide: true,
    timeout: 5000,
  });

  if (listed.error || listed.status !== 0 || !listed.stdout) {
    hwEncoderCache.set(ffmpegBin, []);
    return [];
  }

  const platform = getPlatform();
  const platformCandidates: HardwareVideoEncoder[] =
    platform === "mac"
      ? ["h264_videotoolbox", "hevc_videotoolbox"]
      : ALL_HW_ENCODERS.filter((e) => !e.endsWith("_videotoolbox"));

  const compiled = platformCandidates.filter((enc) =>
    listed.stdout.includes(enc),
  );

  const working: HardwareVideoEncoder[] = [];
  let foundH264 = false;
  let foundH265 = false;

  for (const enc of compiled) {
    const isH264 = enc.startsWith("h264_");
    if (isH264 && foundH264) continue;
    if (!isH264 && foundH265) continue;

    if (testEncoderWorks(ffmpegBin, enc)) {
      working.push(enc);
      if (isH264) foundH264 = true;
      else foundH265 = true;
    }

    if (foundH264 && foundH265) break;
  }

  hwEncoderCache.set(ffmpegBin, working);
  return working;
}

export function resolveRifeBinary(): string | null {
  const fromEnv = process.env.UPSCAYL_RIFE_PATH?.trim();
  if (fromEnv && fs.existsSync(fromEnv)) {
    return fromEnv;
  }

  const binDir = path.dirname(execPath);
  const bundled = path.join(binDir, `rife-ncnn-vulkan${binExt()}`);
  if (fs.existsSync(bundled)) {
    return bundled;
  }

  return findExecutable("rife-ncnn-vulkan");
}

const encodeSizeCache = new Map<string, boolean>();

/**
 * Whether a hardware encoder can produce this picture size. The general test
 * uses a tiny picture, while encoders have limits such as 4096 px for NVENC
 * H.264.
 */
export function canEncodeAtSize(
  ffmpegBin: string,
  encoder: HardwareVideoEncoder,
  width: number,
  height: number,
): boolean {
  const key = `${ffmpegBin}|${encoder}|${width}x${height}`;
  let works = encodeSizeCache.get(key);
  if (works === undefined) {
    works = testEncoderWorks(ffmpegBin, encoder, `${width}x${height}`, 15000);
    encodeSizeCache.set(key, works);
  }
  return works;
}

/** The encoder FFmpeg noted in a finished segment, such as "libx264". */
export function readEncoderTag(file: string): string | null {
  const ffprobeBin = resolveMediaBinary("ffprobe");
  if (!ffprobeBin) return null;
  const result = spawnSync(
    ffprobeBin,
    [
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream_tags=encoder",
      "-of",
      "default=nw=1:nk=1",
      file,
    ],
    { encoding: "utf8", windowsHide: true, timeout: 15000 },
  );
  return result.stdout?.trim().split(/\s+/)[1] ?? null;
}

const toneMapCache = new Map<string, boolean>();

/** Whether this FFmpeg build can bring HDR video down to SDR. */
export function hasToneMapFilters(ffmpegBin: string): boolean {
  let available = toneMapCache.get(ffmpegBin);
  if (available === undefined) {
    const listed = spawnSync(ffmpegBin, ["-hide_banner", "-filters"], {
      encoding: "utf8",
      windowsHide: true,
      timeout: 5000,
    });
    available = [" zscale ", " tonemap "].every((name) =>
      listed.stdout?.includes(name),
    );
    toneMapCache.set(ffmpegBin, available);
  }
  return available;
}

export function checkFfmpegStatus(): FfmpegStatus {
  const ffmpegBin = resolveMediaBinary("ffmpeg");
  const ffprobeBin = resolveMediaBinary("ffprobe");
  const ffmpegVersion = ffmpegBin ? probeBinaryVersion(ffmpegBin) : null;
  const ffprobeVersion = ffprobeBin ? probeBinaryVersion(ffprobeBin) : null;

  const hasFfmpeg = ffmpegVersion !== null;
  const hasFfprobe = ffprobeVersion !== null;
  const hwEncoders =
    hasFfmpeg && ffmpegBin ? detectHardwareEncoders(ffmpegBin) : [];
  const rifePath = resolveRifeBinary();

  return {
    available: hasFfmpeg && hasFfprobe,
    canInstall:
      getPlatform() === "win" &&
      process.arch === "x64" &&
      !FEATURE_FLAGS.APP_STORE_BUILD,
    hasFfmpeg,
    hasFfprobe,
    ffmpegPath: hasFfmpeg ? ffmpegBin : null,
    ffprobePath: hasFfprobe ? ffprobeBin : null,
    version: ffmpegVersion,
    hwEncoders,
    hasRife: rifePath !== null,
    rifePath,
  };
}

export function probeVideoMediaInfo(rawVideoPath: string): VideoMediaInfo | null {
  if (!rawVideoPath || rawVideoPath.trim().length === 0) return null;
  const inputPath = decodePath(rawVideoPath);

  let fileSize = 0;
  try {
    const stat = fs.statSync(inputPath);
    if (!stat.isFile()) return null;
    fileSize = stat.size;
  } catch {
    return null;
  }

  const ffprobeBin = resolveMediaBinary("ffprobe");
  if (!ffprobeBin) return null;
  const result = spawnSync(
    ffprobeBin,
    [
      "-v",
      "error",
      "-print_format",
      "json",
      "-show_format",
      "-show_streams",
      inputPath,
    ],
    {
      encoding: "utf8",
      windowsHide: true,
      timeout: 15000,
    },
  );

  if (result.error || result.status !== 0 || !result.stdout) {
    return null;
  }

  try {
    const parsed = JSON.parse(result.stdout);
    const streams: any[] = Array.isArray(parsed.streams) ? parsed.streams : [];
    const videoStream = findVideoStream(streams);
    const audioStream = streams.find((s) => s.codec_type === "audio");

    if (!videoStream) return null;

    const rawWidth = Number(videoStream.width) || 0;
    const rawHeight = Number(videoStream.height) || 0;

    // Account for 90°/270° display rotation metadata (common on phone videos)
    // because FFmpeg auto-rotates frames during extraction.
    let rotation = 0;
    if (videoStream.tags?.rotate) {
      rotation = Math.abs(Number(videoStream.tags.rotate)) % 360;
    } else if (Array.isArray(videoStream.side_data_list)) {
      const displayMatrix = videoStream.side_data_list.find(
        (item: any) => typeof item.rotation === "number",
      );
      if (displayMatrix) {
        rotation = Math.abs(Math.round(displayMatrix.rotation)) % 360;
      }
    }
    const isRotated = rotation === 90 || rotation === 270;
    const width = isRotated ? rawHeight : rawWidth;
    const height = isRotated ? rawWidth : rawHeight;

    const formatDuration = Number(parsed.format?.duration);
    const streamDuration = Number(videoStream.duration);
    const duration =
      Number.isFinite(formatDuration) && formatDuration > 0
        ? formatDuration
        : Number.isFinite(streamDuration) && streamDuration > 0
          ? streamDuration
          : 0;

    const nbFrames = Number(videoStream.nb_frames);
    const { fps, rational } = parseFrameRate({
      avgFrameRate: videoStream.avg_frame_rate,
      rFrameRate: videoStream.r_frame_rate,
      nbFrames: Number.isFinite(nbFrames) && nbFrames > 0 ? nbFrames : null,
      duration: duration > 0 ? duration : null,
    });

    const estimatedFrames =
      duration > 0
        ? Math.max(1, Math.round(duration * fps))
        : Number.isFinite(nbFrames) && nbFrames > 0
          ? Math.round(nbFrames)
          : 0;

    return {
      path: inputPath,
      width,
      height,
      fps,
      fpsRational: rational,
      duration,
      estimatedFrames,
      hasAudio: Boolean(audioStream),
      videoCodec: videoStream.codec_name ?? null,
      audioCodec: audioStream?.codec_name ?? null,
      sourceStreams: parseSourceStreams(streams),
      fileSize,
      color: resolveSourceColor(videoStream),
    };
  } catch {
    return null;
  }
}

export const handleCheckFfmpeg = async (): Promise<FfmpegStatus> =>
  checkFfmpegStatus();

export const handleGetVideoInfo = async (
  _event: any,
  videoPath: string,
): Promise<VideoMediaInfo | null> => probeVideoMediaInfo(videoPath);
