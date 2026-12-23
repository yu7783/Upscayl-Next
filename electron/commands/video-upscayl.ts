import { ChildProcessWithoutNullStreams, spawn } from "child_process";
import crypto from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { getMainWindow } from "../main-window";
import {
  registerTempDir,
  savedCustomModelsPath,
  unregisterTempDir,
} from "../utils/config-variables";
import {
  finishJob,
  JobContext,
  startJob,
  STOPPED_ERROR,
  TrackedChildProcess,
} from "../utils/job-context";
import { getUniqueOutputPath } from "../utils/unique-output-path";
import { writeBufferToStream } from "../utils/stream-write";
import { windowUi } from "../utils/window-ui";
import logit from "../utils/logit";
import { spawnUpscayl } from "../utils/spawn-upscayl";
import { getBatchArguments } from "../utils/get-arguments";
import { modelsPath } from "../utils/get-resource-paths";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import {
  HardwareVideoEncoder,
  VideoDoneInfo,
  VideoIntermediateFormat,
  VideoInterpolationEngine,
  VideoInterpolationFactor,
  VideoProgressInfo,
  VideoProgressStage,
  VideoSessionManifest,
  VideoUpscaylPayload,
} from "../../common/types/types";
import showNotification from "../utils/show-notification";
import { MODELS } from "../../common/models-list";
import decodePath from "../../common/decode-path";
import countOccurrences from "../../common/count-occurrences";
import { isGifPath } from "../../common/gif-helpers";
import {
  buildSourceStreamArgs,
  losesSubtitles,
  SourceStreams,
} from "../../common/media-streams";
import {
  getFallbackTileSize,
  isVulkanMemoryError,
  VULKAN_MEMORY_ERROR_MESSAGE,
} from "../../common/vulkan-memory";
import {
  ChunkDeduplicationPlan,
  FrameFingerprint,
  ResolvedTrimRange,
  buildRifeArgs,
  buildVideoConcatArgs,
  buildVideoEncodeArgs,
  buildVideoExtractArgs,
  buildVideoOutputFilename,
  calculateVideoOverallProgress,
  estimateVideoOutputDimensions,
  computeChunkRanges,
  computeOptimalChunkSize,
  getVideoThreadCount,
  isEmptyTrimRange,
  planDeduplicatedChunk,
  resolveHardwareEncoder,
  resolveVideoEncodingProfile,
  resolveVideoTrimRange,
  scaleRationalFps,
} from "../../common/video-upscayl-helpers";
import { isHdrSource } from "../../common/video-color";
import { isUpscalerError } from "../../common/upscaler-output";
import { runGifUpscaylJob } from "./gif-upscayl";
import {
  canEncodeAtSize,
  checkFfmpegStatus,
  hasToneMapFilters,
  probeVideoMediaInfo,
  readEncoderTag,
} from "./video-info";
import {
  discardVideoSession,
  getVideoSessionDir,
  holdVideoSession,
  loadVideoSessionManifest,
  saveVideoSessionManifest,
} from "./video-sessions";

const MAX_MEMORY_RETRIES = 6;
const STDERR_TAIL_LIMIT = 800;
const HASH_CONCURRENCY = 16;

const timeToSeconds = (timeText: string): number => {
  const [hours, minutes, seconds] = timeText.split(":").map(Number);
  if (![hours, minutes, seconds].every(Number.isFinite)) return 0;
  return hours * 3600 + minutes * 60 + seconds;
};

const extractLastErrorLine = (stderrTail: string): string => {
  const lines = stderrTail
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  return lines.slice(-3).join(" | ");
};

const frameFileName = (oneBasedIndex: number, ext: string): string =>
  `frame_${String(oneBasedIndex).padStart(8, "0")}${ext}`;

const segmentFileName = (chunkIndex: number, ext: string): string =>
  `seg_${String(chunkIndex).padStart(5, "0")}.${ext}`;

const escapeConcatPath = (filePath: string): string =>
  filePath.replace(/\\/g, "/").replace(/'/g, "'\\''");

const linkOrCopySync = (src: string, dst: string) => {
  try {
    fs.linkSync(src, dst);
  } catch {
    fs.copyFileSync(src, dst);
  }
};

const hashFrameBatch = async (
  dir: string,
  frameNames: readonly string[],
): Promise<FrameFingerprint[]> => {
  const results: FrameFingerprint[] = new Array(frameNames.length);
  for (let i = 0; i < frameNames.length; i += HASH_CONCURRENCY) {
    const slice = frameNames.slice(i, i + HASH_CONCURRENCY);
    await Promise.all(
      slice.map(async (name, offset) => {
        const data = await fs.promises.readFile(path.join(dir, name));
        const hash = crypto.createHash("sha1").update(data).digest("hex");
        results[i + offset] = { name, hash };
      }),
    );
  }
  return results;
};

export type VideoJobCallbacks = {
  onProgress?: (info: VideoProgressInfo, overallFraction: number) => void;
  onWarning?: (message: string) => void;
};

export async function runVideoUpscaylJob(
  job: JobContext,
  payload: VideoUpscaylPayload,
  callbacks: VideoJobCallbacks = {},
): Promise<VideoDoneInfo | null> {
  if (
    !payload.resumeSessionId &&
    payload.keepGif !== false &&
    isGifPath(payload.videoPath ?? "")
  ) {
    return runGifUpscaylJob(job, payload, callbacks);
  }
  const releases: Array<() => void> = [];
  const holdSession = async (sessionId: string) => {
    releases.push(await holdVideoSession(sessionId));
  };
  try {
    return await processVideo(job, payload, callbacks, holdSession);
  } finally {
    releases.forEach((release) => release());
  }
}

/**
 * Core reusable video upscaling engine supporting:
 * - Optional trim range (start/end seconds) with synced audio slicing
 * - Resumable chunk-segment persistence across stop/restart
 * - GPU hardware video encoding (NVENC/AMF/QSV/VideoToolbox) + fast CPU fallback
 * - Fast JPEG / lossless PNG intermediate frame pipelines
 * - Exact consecutive-frame deduplication
 * - AI frame interpolation (2x/4x via RIFE Vulkan or FFmpeg optical-flow MCI)
 * - Double-buffered asynchronous chunk upscaling & encoding
 */
async function processVideo(
  job: JobContext,
  payload: VideoUpscaylPayload,
  callbacks: VideoJobCallbacks,
  holdSession: (sessionId: string) => Promise<void>,
): Promise<VideoDoneInfo | null> {
  const startedAt = Date.now();

  const ffmpegStatus = checkFfmpegStatus();
  if (!ffmpegStatus.hasFfmpeg || !ffmpegStatus.ffmpegPath) {
    throw new Error(
      "FFmpeg was not found. Install FFmpeg and make sure it is available in your PATH to upscale videos.",
    );
  }
  if (!ffmpegStatus.hasFfprobe) {
    throw new Error(
      "FFprobe was not found. Install FFmpeg (including ffprobe) and make sure it is available in your PATH to upscale videos.",
    );
  }

  const ffmpegBin = ffmpegStatus.ffmpegPath;

  // Load existing manifest when resuming a previously interrupted session
  let manifest: VideoSessionManifest | null = null;
  if (payload.resumeSessionId) {
    // A stopped run of the same session may still be cleaning up its folder.
    await holdSession(payload.resumeSessionId);
    if (job.stopped) return null;
    manifest = loadVideoSessionManifest(payload.resumeSessionId);
    if (!manifest) {
      throw new Error(
        `Could not find resumable video session: ${payload.resumeSessionId}`,
      );
    }
  }

  const inputVideo = manifest
    ? manifest.inputVideo
    : decodePath(payload.videoPath ?? "");
  const outputBasePath = manifest
    ? manifest.outputBasePath
    : decodePath(payload.outputPath ?? "");

  if (!inputVideo || !fs.existsSync(inputVideo) || !fs.statSync(inputVideo).isFile()) {
    throw new Error(
      `The video file does not exist or cannot be read: ${inputVideo}`,
    );
  }
  if (
    !outputBasePath ||
    !fs.existsSync(outputBasePath) ||
    !fs.statSync(outputBasePath).isDirectory()
  ) {
    throw new Error(
      `The output folder does not exist or cannot be read: ${outputBasePath}`,
    );
  }

  const sourceStat = fs.statSync(inputVideo);
  // Sessions of older versions have neither value.
  if (
    manifest &&
    ((manifest.sourceSize !== undefined &&
      manifest.sourceSize !== sourceStat.size) ||
      (manifest.sourceMtimeMs !== undefined &&
        Math.abs(manifest.sourceMtimeMs - sourceStat.mtimeMs) > 1))
  ) {
    throw new Error(
      "The source video was changed or replaced since this session was started, so it cannot be resumed. Discard the session and start the video again.",
    );
  }

  const probed = probeVideoMediaInfo(inputVideo);
  const mediaInfo = manifest
    ? {
        path: manifest.inputVideo,
        width: probed?.width ?? 0,
        height: probed?.height ?? 0,
        color: probed?.color,
        fps: manifest.fps,
        fpsRational: manifest.fpsRational,
        duration: manifest.duration,
        estimatedFrames: manifest.totalFrames,
        hasAudio: manifest.hasAudio,
        videoCodec: null,
        audioCodec: null,
        sourceStreams: probed?.sourceStreams ?? null,
        fileSize: 0,
      }
    : probed;

  if (!mediaInfo) {
    throw new Error(
      "Could not read video metadata with FFprobe. Please check that the file is a valid, uncorrupted video.",
    );
  }

  const model = manifest ? manifest.model : payload.model;
  const scale = manifest ? manifest.scale : payload.scale;
  const useCustomWidth = manifest
    ? manifest.useCustomWidth
    : payload.useCustomWidth;
  const customWidth = manifest
    ? manifest.customWidth
    : useCustomWidth
      ? payload.customWidth
      : "";
  const initialTileSize = manifest ? manifest.tileSize : payload.tileSize;
  const ttaMode = manifest ? manifest.ttaMode : payload.ttaMode;
  const gpuId = manifest ? manifest.gpuId : payload.gpuId;
  const keepAudio = manifest ? manifest.keepAudio : payload.keepAudio !== false;
  const intermediateFormat: VideoIntermediateFormat = manifest
    ? manifest.intermediateFormat
    : payload.intermediateFormat === "png"
      ? "png"
      : "jpg";
  const frameExt = intermediateFormat === "png" ? ".png" : ".jpg";
  const useHardwareEncoding = manifest
    ? manifest.useHardwareEncoding
    : payload.useHardwareEncoding !== false;
  const deduplicateFrames = manifest
    ? manifest.deduplicateFrames
    : payload.deduplicateFrames !== false;
  const frameInterpolation: VideoInterpolationFactor = manifest
    ? manifest.frameInterpolation
    : payload.frameInterpolation === 2 || payload.frameInterpolation === 4
      ? payload.frameInterpolation
      : 1;
  const interpolationEnginePref: VideoInterpolationEngine = manifest
    ? manifest.interpolationEngine
    : payload.interpolationEngine ?? "auto";
  const resumable = manifest ? true : payload.resumable !== false;

  if (
    !manifest &&
    isEmptyTrimRange({
      startSeconds: payload.trimStartSeconds,
      endSeconds: payload.trimEndSeconds,
      duration: mediaInfo.duration,
    })
  ) {
    throw new Error(
      "The selected time range is empty. The start must be before the end and within the video.",
    );
  }

  const trimRange: ResolvedTrimRange | null = resolveVideoTrimRange({
    startSeconds: manifest
      ? manifest.trimStartSeconds
      : payload.trimStartSeconds,
    endSeconds: manifest ? manifest.trimEndSeconds : payload.trimEndSeconds,
    duration: mediaInfo.duration,
  });

  const encodingProfile = resolveVideoEncodingProfile({
    codec: manifest ? manifest.videoCodec : (payload.videoCodec ?? "h264"),
    container: manifest
      ? manifest.videoContainer
      : (payload.videoContainer ?? "mp4"),
    quality: manifest
      ? manifest.videoQuality
      : (payload.videoQuality ?? "balanced"),
  });

  const outputSize = estimateVideoOutputDimensions({
    width: mediaInfo.width,
    height: mediaInfo.height,
    scale,
    useCustomWidth,
    customWidth: Number(customWidth),
  });
  const fitsEncoder = (encoder: HardwareVideoEncoder) =>
    !outputSize ||
    canEncodeAtSize(ffmpegBin, encoder, outputSize.width, outputSize.height);

  let selectedHwEncoder = useHardwareEncoding
    ? resolveHardwareEncoder(encodingProfile.codec, ffmpegStatus.hwEncoders)
    : null;
  if (selectedHwEncoder && !fitsEncoder(selectedHwEncoder)) {
    callbacks.onWarning?.(
      `${selectedHwEncoder} cannot encode ${outputSize!.width}x${outputSize!.height}. Using the slower ${encodingProfile.videoEncoder} instead.`,
    );
    selectedHwEncoder = null;
  }

  // Segments are joined without re-encoding, so a resumed session has to stay
  // with the encoder that made the finished ones.
  let previousEncoder = manifest?.usedEncoder ?? null;
  const finishedChunks = manifest?.completedChunks.length ?? 0;
  if (manifest && !previousEncoder && finishedChunks > 0) {
    // Sessions of older versions did not note it.
    previousEncoder =
      readEncoderTag(
        path.join(
          getVideoSessionDir(manifest.sessionId),
          "segments",
          segmentFileName(
            manifest.completedChunks[0],
            encodingProfile.container,
          ),
        ),
      ) ?? "unknown";
  }
  if (previousEncoder === encodingProfile.videoEncoder) {
    selectedHwEncoder = null;
  } else {
    const previousHw = ffmpegStatus.hwEncoders.find(
      (encoder) => encoder === previousEncoder,
    );
    if (previousHw && fitsEncoder(previousHw)) selectedHwEncoder = previousHw;
  }
  const usedEncoderLabel = selectedHwEncoder ?? encodingProfile.videoEncoder;

  const legacyColor = Boolean(manifest && !manifest.colorPipeline);
  const sourceColor = legacyColor ? null : (mediaInfo.color ?? null);
  const hdr = sourceColor !== null && isHdrSource(sourceColor);
  const toneMap = hdr && hasToneMapFilters(ffmpegBin);

  // Decide active interpolation engine when frameInterpolation > 1
  const useRife =
    frameInterpolation > 1 &&
    ffmpegStatus.hasRife &&
    ffmpegStatus.rifePath !== null &&
    interpolationEnginePref !== "ffmpeg";
  const useFfmpegMci = frameInterpolation > 1 && !useRife;
  const interpolationEngineUsed =
    frameInterpolation > 1 ? (useRife ? "rife" : "ffmpeg-mci") : null;
  const targetOutputFpsRational = scaleRationalFps(
    mediaInfo.fpsRational,
    frameInterpolation,
  );

  const isDefaultModel = model in MODELS;
  const modelsDir = isDefaultModel
    ? modelsPath
    : (savedCustomModelsPath ?? modelsPath);

  const scaleLabel = useCustomWidth ? `${customWidth}px` : `${scale}x`;
  const inputParsed = path.parse(inputVideo);
  const outputName = buildVideoOutputFilename({
    inputName: inputParsed.name,
    model,
    scale,
    useCustomWidth,
    customWidth,
    codec: encodingProfile.codec,
    container: encodingProfile.container,
    trimRange,
    interpolationFactor: frameInterpolation,
  });
  // A file that appeared since the session was started is not ours to replace.
  let outputFile =
    manifest && !fs.existsSync(manifest.outputFile)
      ? manifest.outputFile
      : getUniqueOutputPath(outputBasePath, outputName);

  const sessionId = manifest
    ? manifest.sessionId
    : `vid_${Date.now()}_${crypto.randomBytes(3).toString("hex")}`;

  const workRoot = resumable
    ? getVideoSessionDir(sessionId)
    : fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-video-"));

  if (!manifest && resumable) await holdSession(sessionId);

  // Until the manifest exists the session cannot be resumed, so its folder is
  // as disposable as a plain temporary folder.
  if (!manifest) registerTempDir(workRoot);

  // RIFE interpolates whole folders of frames, which only the segment pipeline
  // provides. The direct pipe would play the original frames too fast.
  const useSegments = resumable || useRife;
  const saveManifest = (current: VideoSessionManifest) => {
    if (resumable) saveVideoSessionManifest(current);
  };

  // FFmpeg writes here. Only a complete video gets the real name.
  const partialOutput = path.join(
    path.dirname(outputFile),
    `upscayl-part-${sessionId}.${encodingProfile.container}`,
  );
  const removePartialOutput = async () => {
    try {
      // A process that was just killed can hold the file a little longer.
      await fs.promises.rm(partialOutput, {
        recursive: true,
        force: true,
        maxRetries: 10,
        retryDelay: 200,
      });
    } catch (error) {
      logit("⚠️ Could not remove incomplete output video: ", error);
    }
  };
  const publishOutput = () => {
    if (!fs.existsSync(partialOutput) || fs.statSync(partialOutput).size === 0) {
      throw new Error(
        "FFmpeg completed, but the output video file was missing or empty.",
      );
    }
    // Something else may have taken the name meanwhile.
    if (fs.existsSync(outputFile)) {
      outputFile = getUniqueOutputPath(outputBasePath, outputName);
    }
    fs.renameSync(partialOutput, outputFile);
  };

  const inputFramesDir = path.join(workRoot, "input");
  const segmentsDir = path.join(workRoot, "segments");
  fs.mkdirSync(inputFramesDir, { recursive: true });
  if (useSegments) {
    fs.mkdirSync(segmentsDir, { recursive: true });
  }

  const cleanupWorkRoot = () => {
    if (!resumable) {
      try {
        fs.rmSync(workRoot, { recursive: true, force: true });
        unregisterTempDir(workRoot);
        logit("🧹 Removed video temporary folder");
      } catch (error) {
        logit("⚠️ Could not remove video temporary folder: ", error);
      }
    }
  };

  let highestFraction = 0;
  const emitProgress = (
    stage: VideoProgressStage,
    stageFraction: number,
    details: {
      message: string;
      completedFrames?: number;
      totalFrames?: number;
      chunk?: number;
      totalChunks?: number;
    },
  ) => {
    // Chunks are interpolated and encoded while the next one is upscaled, so
    // reports can arrive out of order. The bar never moves backwards.
    highestFraction = Math.max(
      highestFraction,
      calculateVideoOverallProgress(
        stage === "interpolating" ? "upscaling" : stage,
        stageFraction,
      ),
    );
    const overallFraction = highestFraction;
    const percent = Math.round(overallFraction * 100);
    const totalStages = frameInterpolation > 1 ? 4 : 3;
    const stageIndex =
      stage === "preparing" || stage === "extracting"
        ? 1
        : stage === "upscaling"
          ? 2
          : stage === "interpolating"
            ? 3
            : totalStages;

    const info: VideoProgressInfo = {
      stage,
      stageIndex,
      totalStages,
      percent,
      completedFrames: details.completedFrames ?? 0,
      totalFrames: details.totalFrames ?? mediaInfo.estimatedFrames,
      chunk: details.chunk ?? 0,
      totalChunks: details.totalChunks ?? 0,
      message: details.message,
      sessionId: resumable ? sessionId : undefined,
    };

    callbacks.onProgress?.(info, overallFraction);
  };

  let activeTileSize = initialTileSize;
  let memoryRetries = 0;
  let vramConstrained = false;
  const cpuCount = os.cpus().length;
  const effectiveDuration = trimRange ? trimRange.duration : mediaInfo.duration;

  const runExtractPass = (
    framesDir: string,
    useHwDecode: boolean,
  ): Promise<number> =>
    new Promise((resolve, reject) => {
      logit(
        `🎞 Extracting video frames (${intermediateFormat.toUpperCase()}, ${
          useHwDecode ? "hwaccel auto" : "software decode"
        }${trimRange ? `, trim ${trimRange.start.toFixed(1)}s–${trimRange.end.toFixed(1)}s` : ""}) at CFR ${mediaInfo.fpsRational}...`,
      );
      emitProgress("extracting", 0, {
        message: "Extracting frames... 0%",
      });

      const extractArgs = buildVideoExtractArgs({
        inputVideo,
        outputPattern: path.join(framesDir, `frame_%08d${frameExt}`),
        fpsRational: mediaInfo.fpsRational,
        intermediateFormat,
        useHwDecode,
        trimStartSeconds: trimRange?.start ?? null,
        trimDurationSeconds: trimRange?.duration ?? null,
        sourceColor,
        toneMap,
      });

      const child = spawn(ffmpegBin, extractArgs, { windowsHide: true });
      const tracked: TrackedChildProcess = {
        process: child,
        kill: () => child.kill(),
      };
      job.track(tracked);

      let stderrTail = "";

      child.stderr.on("data", (chunk) => {
        const text = chunk.toString();
        stderrTail = (stderrTail + text).slice(-STDERR_TAIL_LIMIT);

        const timeMatch = text.match(/time=(\d{2}:\d{2}:\d{2}\.\d+)/);
        if (timeMatch && effectiveDuration > 0) {
          const seconds = timeToSeconds(timeMatch[1]);
          const fraction = Math.min(0.99, seconds / effectiveDuration);
          const pct = Math.round(fraction * 100);
          emitProgress("extracting", fraction, {
            message: `Extracting frames... ${pct}%`,
          });
        }
      });

      child.on("error", (err) => {
        job.untrack(tracked);
        reject(new Error(`Failed to launch FFmpeg: ${err.message}`));
      });

      child.on("close", (code) => {
        job.untrack(tracked);
        if (job.stopped) {
          reject(new Error(STOPPED_ERROR));
          return;
        }
        if (code !== 0) {
          const detail = extractLastErrorLine(stderrTail);
          reject(
            new Error(
              `FFmpeg failed while extracting video frames (exit ${code}).${detail ? ` ${detail}` : ""}`,
            ),
          );
          return;
        }

        const frames = fs
          .readdirSync(framesDir)
          .filter((file) => file.toLowerCase().endsWith(frameExt))
          .sort();

        if (frames.length === 0) {
          reject(
            new Error(
              "No frames were extracted from the video. Check that FFmpeg supports this video's codec.",
            ),
          );
          return;
        }

        emitProgress("extracting", 1, {
          message: `Extracted ${frames.length} frames`,
          totalFrames: frames.length,
        });
        resolve(frames.length);
      });
    });

  const extractFrames = async (framesDir: string): Promise<number> => {
    if (hdr && !toneMap) {
      callbacks.onWarning?.(
        "This is an HDR video, but this FFmpeg build cannot tone-map it (zscale and tonemap filters are missing). Colours of the result may look washed out.",
      );
    }
    try {
      return await runExtractPass(framesDir, true);
    } catch (err: any) {
      if (job.stopped) throw err;
      logit(
        "⚠️ Hardware-accelerated frame decode failed; falling back to software decode: ",
        err?.message ?? err,
      );
      fs.rmSync(framesDir, { recursive: true, force: true });
      fs.mkdirSync(framesDir, { recursive: true });
      return await runExtractPass(framesDir, false);
    }
  };

  /** Bring back frames of unfinished chunks that are no longer in the session. */
  const restoreInputFrames = async (names: string[]) => {
    const restoreDir = path.join(workRoot, "input_restore");
    fs.rmSync(restoreDir, { recursive: true, force: true });
    fs.mkdirSync(restoreDir, { recursive: true });
    try {
      // Extracting elsewhere first: a stop must not leave half a frame behind.
      await extractFrames(restoreDir);
      if (names.some((name) => !fs.existsSync(path.join(restoreDir, name)))) {
        throw new Error(
          "Extracted frames of this session are missing and the source video no longer yields them. Discard the session and start the video again.",
        );
      }
      for (const name of names) {
        fs.renameSync(
          path.join(restoreDir, name),
          path.join(inputFramesDir, name),
        );
      }
    } finally {
      fs.rmSync(restoreDir, { recursive: true, force: true });
    }
  };

  const upscaleChunkDirectory = (
    chunkInputDir: string,
    chunkOutputDir: string,
    uniqueFrameCount: number,
    chunkTotalFrames: number,
    baseCompletedFrames: number,
    totalFrames: number,
    chunkIndex: number,
    totalChunks: number,
  ): Promise<void> =>
    new Promise((resolve, reject) => {
      if (uniqueFrameCount === 0) {
        resolve();
        return;
      }

      const attempt = (currentTileSize: number, isRetry: boolean) => {
        if (job.stopped) {
          reject(new Error(STOPPED_ERROR));
          return;
        }

        if (isRetry) {
          fs.rmSync(chunkOutputDir, { recursive: true, force: true });
          fs.mkdirSync(chunkOutputDir, { recursive: true });
        }

        const threads =
          (manifest ? manifest.threads : payload.threads)?.trim() ||
          getVideoThreadCount({ cpuCount, vramConstrained });

        logit(
          `🚀 Upscaling chunk ${chunkIndex}/${totalChunks} (${uniqueFrameCount} unique / ${chunkTotalFrames} frames, -j ${threads}, ${intermediateFormat.toUpperCase()})` +
            (isRetry ? ` [retry tile ${currentTileSize}px]` : ""),
        );

        const upscayl = spawnUpscayl(
          getBatchArguments({
            inputDir: chunkInputDir,
            outputDir: chunkOutputDir,
            modelsPath: modelsDir,
            model,
            gpuId,
            saveImageAs: intermediateFormat,
            scale,
            customWidth,
            compression: "0",
            tileSize: currentTileSize,
            ttaMode,
            threads,
          }),
          logit,
        );

        const tracked: TrackedChildProcess = upscayl;
        job.track(tracked);
        // Nothing reads it, and a full pipe would block the Python worker.
        upscayl.process.stdout?.resume();

        let uniqueDone = 0;
        let retrying = false;
        let settled = false;
        let stderrTail = "";

        const retryWithSmallerTile = (text: string): boolean => {
          if (!isVulkanMemoryError(text)) return false;
          if (retrying) return true;
          const fallbackTileSize = getFallbackTileSize(currentTileSize);
          if (fallbackTileSize === null || memoryRetries >= MAX_MEMORY_RETRIES) {
            return false;
          }

          memoryRetries += 1;
          activeTileSize = fallbackTileSize;
          vramConstrained = true;
          retrying = true;
          job.untrack(tracked);
          upscayl.kill();
          logit(
            `⚠️ Vulkan memory allocation failed on video chunk ${chunkIndex}/${totalChunks}. Retrying with tile size ${fallbackTileSize}px...`,
          );
          callbacks.onWarning?.(
            `The GPU ran out of memory (vkAllocateMemory failed). Retrying video chunk ${chunkIndex}/${totalChunks} with tile size ${fallbackTileSize}px...`,
          );
          setTimeout(() => {
            if (job.stopped) {
              reject(new Error(STOPPED_ERROR));
              return;
            }
            attempt(fallbackTileSize, true);
          }, 750);
          return true;
        };

        upscayl.process.stderr.on("data", (chunk: Buffer) => {
          if (retrying || settled) return;
          const text = chunk.toString();
          stderrTail = (stderrTail + text).slice(-STDERR_TAIL_LIMIT);

          const successCount = countOccurrences(text, "Successful");
          if (successCount > 0) {
            uniqueDone = Math.min(uniqueDone + successCount, uniqueFrameCount);
            const proportionalChunkFrames = Math.round(
              (uniqueDone / uniqueFrameCount) * chunkTotalFrames,
            );
            const totalDone = Math.min(
              baseCompletedFrames + proportionalChunkFrames,
              totalFrames,
            );
            emitProgress("upscaling", totalDone / totalFrames, {
              message: `Upscaling frames... ${totalDone}/${totalFrames}`,
              completedFrames: totalDone,
              totalFrames,
              chunk: chunkIndex,
              totalChunks,
            });
          }

          if (retryWithSmallerTile(stderrTail)) return;

          if (isUpscalerError(text)) {
            settled = true;
            job.untrack(tracked);
            upscayl.kill();
            reject(
              new Error(
                isVulkanMemoryError(stderrTail)
                  ? VULKAN_MEMORY_ERROR_MESSAGE
                  : `Error upscaling video frames: ${extractLastErrorLine(stderrTail) || text.trim()}`,
              ),
            );
          }
        });

        upscayl.process.on("error", (err) => {
          if (retrying || settled) return;
          if (retryWithSmallerTile(String(err))) return;
          settled = true;
          job.untrack(tracked);
          reject(new Error(`Upscaler process error: ${err.message}`));
        });

        upscayl.process.on("close", (code) => {
          job.untrack(tracked);
          if (retrying || settled) return;
          if (job.stopped) {
            settled = true;
            reject(new Error(STOPPED_ERROR));
            return;
          }
          if (code !== 0) {
            settled = true;
            const detail = extractLastErrorLine(stderrTail);
            reject(
              new Error(
                isVulkanMemoryError(stderrTail)
                  ? VULKAN_MEMORY_ERROR_MESSAGE
                  : `Upscaler exited unexpectedly with code ${code}.${detail ? ` ${detail}` : ""}`,
              ),
            );
            return;
          }
          settled = true;
          resolve();
        });
      };

      attempt(activeTileSize, false);
    });

  const runRifeOnChunk = (
    sourceDir: string,
    destDir: string,
    sourceFrameCount: number,
  ): Promise<string[]> =>
    new Promise((resolve, reject) => {
      if (!ffmpegStatus.rifePath) {
        reject(new Error("RIFE binary is not available."));
        return;
      }
      fs.mkdirSync(destDir, { recursive: true });
      const targetFrames = Math.max(2, sourceFrameCount * frameInterpolation);
      const args = buildRifeArgs({
        inputDir: sourceDir,
        outputDir: destDir,
        targetFrameCount: targetFrames,
        gpuId,
        format: intermediateFormat,
      });

      logit("✨ Running RIFE AI frame interpolation:", JSON.stringify(args));
      const child = spawn(ffmpegStatus.rifePath, args, { windowsHide: true });
      const tracked: TrackedChildProcess = {
        process: child,
        kill: () => child.kill(),
      };
      job.track(tracked);
      child.stdout.resume();

      let stderrTail = "";
      child.stderr.on("data", (d) => {
        stderrTail = (stderrTail + d.toString()).slice(-STDERR_TAIL_LIMIT);
      });
      child.on("error", (err) => {
        job.untrack(tracked);
        reject(new Error(`RIFE interpolation failed to start: ${err.message}`));
      });
      child.on("close", (code) => {
        job.untrack(tracked);
        if (job.stopped) {
          reject(new Error(STOPPED_ERROR));
          return;
        }
        if (code !== 0) {
          reject(
            new Error(
              `RIFE interpolation failed (exit ${code}). ${extractLastErrorLine(stderrTail)}`,
            ),
          );
          return;
        }
        const outFiles = fs
          .readdirSync(destDir)
          .filter((f) => f.toLowerCase().endsWith(frameExt))
          .sort();
        if (outFiles.length === 0) {
          reject(
            new Error(
              `RIFE interpolation created no frames. ${extractLastErrorLine(stderrTail)}`,
            ),
          );
          return;
        }
        resolve(outFiles);
      });
    });

  const runFfmpegCommand = (
    args: string[],
    errorLabel: string,
  ): Promise<void> =>
    new Promise((resolve, reject) => {
      const child = spawn(ffmpegBin, args, { windowsHide: true });
      const tracked: TrackedChildProcess = {
        process: child,
        kill: () => child.kill(),
      };
      job.track(tracked);

      let stderrTail = "";
      child.stderr.on("data", (d) => {
        stderrTail = (stderrTail + d.toString()).slice(-STDERR_TAIL_LIMIT);
      });
      child.on("error", (err) => {
        job.untrack(tracked);
        reject(new Error(`${errorLabel}: ${err.message}`));
      });
      child.on("close", (code) => {
        job.untrack(tracked);
        if (job.stopped) {
          reject(new Error(STOPPED_ERROR));
          return;
        }
        if (code !== 0) {
          const detail = extractLastErrorLine(stderrTail);
          reject(
            new Error(
              `${errorLabel} (exit ${code}).${detail ? ` ${detail}` : ""}`,
            ),
          );
          return;
        }
        resolve();
      });
    });

  /**
   * Work out which tracks of the original go into the result. A short trial
   * run finds files FFmpeg cannot copy from, so that this never costs the user
   * a finished upscale. Null means: only sound, always converted.
   */
  const resolveSourceStreams = async (): Promise<SourceStreams | null> => {
    const found =
      mediaInfo.sourceStreams ?? probeVideoMediaInfo(inputVideo)?.sourceStreams;
    if (!found) return null;
    const container = encodingProfile.container;
    if (losesSubtitles(found, container)) {
      callbacks.onWarning?.(
        `Some subtitles cannot be stored in ${container.toUpperCase()} files. Choose MKV to keep all of them.`,
      );
    }
    const candidates: SourceStreams[] = [
      found,
      { ...found, attachments: 0 },
      { ...found, attachments: 0, subtitles: [] },
    ];
    const trialFile = path.join(workRoot, `streams.${container}`);
    try {
      for (const source of candidates) {
        const args = buildSourceStreamArgs({
          source,
          container,
          keepAudio,
          startsLater: (trimRange?.start ?? 0) > 0,
          audioEncoder: encodingProfile.audioEncoder,
          audioBitrate: encodingProfile.audioBitrate,
          inputIndex: 0,
        });
        if (!args.includes("-map")) return source;
        try {
          await runFfmpegCommand(
            ["-y", "-t", "5", "-i", inputVideo, ...args, trialFile],
            "Trial run failed",
          );
          return source;
        } catch (error: any) {
          if (job.stopped) throw error;
          logit("⚠️ Cannot keep all tracks: ", error?.message ?? error);
        }
      }
      return null;
    } finally {
      fs.rmSync(trialFile, { force: true });
    }
  };

  let pendingSegmentPromise: Promise<void> = Promise.resolve();

  /**
   * Send one frame to an encoder. If the encoder is gone, report why FFmpeg
   * exited instead of the closed pipe that is only the consequence.
   */
  const sendFrame = async (
    encoder: ChildProcessWithoutNullStreams,
    encoderClosed: Promise<unknown>,
    frame: Buffer,
  ) => {
    try {
      await writeBufferToStream(encoder.stdin, frame);
    } catch (error) {
      await encoderClosed;
      if (!job.stopped) throw error;
    }
  };

  try {
    const sourceStreams = await resolveSourceStreams();

    // Stage 1: Extract CFR frames (skipped if resuming an existing session)
    let totalFrames: number;
    let chunkSize: number;

    if (manifest) {
      totalFrames = manifest.totalFrames;
      chunkSize = manifest.chunkSize;
      if (previousEncoder && previousEncoder !== usedEncoderLabel) {
        callbacks.onWarning?.(
          `The encoder of this session (${previousEncoder}) is not available. Finished parts are processed again with ${usedEncoderLabel}.`,
        );
        manifest.completedChunks = [];
        manifest.skippedDuplicateFrames = 0;
      }
      manifest.usedEncoder = usedEncoderLabel;
      manifest.outputFile = outputFile;
      saveManifest(manifest);
      logit(
        `♻️ Resuming video session ${sessionId}: ${manifest.completedChunks.length}/${manifest.totalChunks} chunks already done`,
      );
    } else {
      totalFrames = await extractFrames(inputFramesDir);
      if (job.stopped) {
        throw new Error(STOPPED_ERROR);
      }
      chunkSize = computeOptimalChunkSize(totalFrames, intermediateFormat);
      const initialChunks = computeChunkRanges(totalFrames, chunkSize);

      if (useSegments) {
        manifest = {
          sessionId,
          inputVideo,
          outputBasePath,
          outputFile,
          model,
          scale,
          useCustomWidth,
          customWidth,
          gpuId,
          tileSize: initialTileSize,
          ttaMode,
          threads: payload.threads,
          videoCodec: encodingProfile.codec,
          videoContainer: encodingProfile.container,
          videoQuality: encodingProfile.quality,
          keepAudio,
          hasAudio: mediaInfo.hasAudio,
          intermediateFormat,
          useHardwareEncoding,
          deduplicateFrames,
          frameInterpolation,
          interpolationEngine: interpolationEnginePref,
          trimStartSeconds: trimRange?.start ?? null,
          trimEndSeconds: trimRange?.end ?? null,
          fps: mediaInfo.fps,
          fpsRational: mediaInfo.fpsRational,
          duration: mediaInfo.duration,
          totalFrames,
          chunkSize,
          totalChunks: initialChunks.length,
          completedChunks: [],
          skippedDuplicateFrames: 0,
          sourceSize: sourceStat.size,
          sourceMtimeMs: sourceStat.mtimeMs,
          usedEncoder: usedEncoderLabel,
          colorPipeline: 1,
          createdAt: Date.now(),
          updatedAt: Date.now(),
        };
        saveManifest(manifest);
        if (resumable) unregisterTempDir(workRoot);
      }
    }

    const chunks = computeChunkRanges(totalFrames, chunkSize);
    const completedSet = new Set<number>(manifest?.completedChunks ?? []);
    let totalSkippedDuplicates = manifest?.skippedDuplicateFrames ?? 0;

    // -------------------------------------------------------------------------
    // MODE A: Resumable Chunk-Segment Pipeline (default)
    // Each chunk encodes asynchronously into segments/seg_XXXXX.<container>
    // while chunk N+1 upscales on GPU. Completed chunks are saved to manifest.
    // -------------------------------------------------------------------------
    if (useSegments && manifest) {
      const pendingFrames: string[] = [];
      let completedFramesCount = 0;
      for (const r of chunks) {
        if (completedSet.has(r.chunkIndex)) {
          const segment = path.join(
            segmentsDir,
            segmentFileName(r.chunkIndex, encodingProfile.container),
          );
          if (!fs.existsSync(segment) || fs.statSync(segment).size === 0) {
            completedSet.delete(r.chunkIndex);
          }
        }
        if (!completedSet.has(r.chunkIndex)) {
          for (let idx = r.start + 1; idx <= r.end; idx += 1) {
            pendingFrames.push(frameFileName(idx, frameExt));
          }
        }
        if (completedSet.has(r.chunkIndex)) {
          completedFramesCount += r.end - r.start;
        }
      }
      manifest.completedChunks = Array.from(completedSet).sort((a, b) => a - b);

      if (
        pendingFrames.some(
          (name) => !fs.existsSync(path.join(inputFramesDir, name)),
        )
      ) {
        await restoreInputFrames(pendingFrames);
      }

      let segmentError: Error | null = null;

      const encodeChunkSegment = async (
        chunkOutDir: string,
        plan: ChunkDeduplicationPlan,
        chunkFrames: string[],
        chunkIndex: number,
        totalChunks: number,
        afterCompletedFrames: number,
      ) => {
        const segmentPath = path.join(
          segmentsDir,
          segmentFileName(chunkIndex, encodingProfile.container),
        );
        const tmpSegmentPath = `${segmentPath}.part.${encodingProfile.container}`;

        try {
          // Materialize full ordered frames for RIFE if RIFE interpolation is active
          let framesToPipeDir = chunkOutDir;
          let pipeSequence: string[] | null = null;
          const materializedDir = path.join(
            workRoot,
            `chunk_mat_${chunkIndex}`,
          );
          const rifeOutDir = path.join(workRoot, `chunk_rife_${chunkIndex}`);

          if (useRife) {
            emitProgress("interpolating", afterCompletedFrames / totalFrames, {
              message: `AI interpolating chunk ${chunkIndex}/${totalChunks} (${frameInterpolation}x FPS)...`,
              completedFrames: afterCompletedFrames,
              totalFrames,
              chunk: chunkIndex,
              totalChunks,
            });
            fs.mkdirSync(materializedDir, { recursive: true });
            let idx = 1;
            for (const entry of plan.emitOrder) {
              const srcName = entry.sourceFrame!;
              linkOrCopySync(
                path.join(chunkOutDir, srcName),
                path.join(materializedDir, frameFileName(idx, frameExt)),
              );
              idx += 1;
            }
            if (plan.emitOrder.length === 1) {
              // RIFE needs two frames. Hold the only frame instead.
              framesToPipeDir = materializedDir;
              pipeSequence = new Array(frameInterpolation).fill(
                frameFileName(1, frameExt),
              );
            } else {
              pipeSequence = await runRifeOnChunk(
                materializedDir,
                rifeOutDir,
                plan.emitOrder.length,
              );
              framesToPipeDir = rifeOutDir;
            }
            if (framesToPipeDir !== materializedDir) {
              await fs.promises
                .rm(materializedDir, { recursive: true, force: true })
                .catch(() => {});
            }
          }

          const segEncodeArgs = buildVideoEncodeArgs({
            fpsRational: useRife
              ? targetOutputFpsRational
              : mediaInfo.fpsRational,
            inputVideo,
            outputFile: tmpSegmentPath,
            codec: encodingProfile.codec,
            container: encodingProfile.container,
            quality: encodingProfile.quality,
            keepAudio: false,
            hasAudio: false,
            usePipe: true,
            intermediateFormat,
            hardwareEncoder: selectedHwEncoder,
            ffmpegInterpolateFps: useFfmpegMci ? targetOutputFpsRational : null,
            interpolatedFrameCount: plan.emitOrder.length * frameInterpolation,
            segmentOnly: true,
            legacyColor,
          });

          const segEncoder = spawn(ffmpegBin, segEncodeArgs, {
            windowsHide: true,
          });
          // Write errors are handled per frame in sendFrame.
          segEncoder.stdin.on("error", () => {});
          const trackedSeg: TrackedChildProcess = {
            process: segEncoder,
            kill: () => segEncoder.kill(),
          };
          job.track(trackedSeg);

          let segStderr = "";
          const segClosePromise = new Promise<number | null>((resolve, reject) => {
            segEncoder.stderr.on("data", (d) => {
              segStderr = (segStderr + d.toString()).slice(-STDERR_TAIL_LIMIT);
            });
            segEncoder.on("error", (err) => reject(err));
            segEncoder.on("close", (code) => {
              job.untrack(trackedSeg);
              if (code !== 0 && !job.stopped) {
                reject(
                  new Error(
                    `FFmpeg segment encode failed (exit ${code}). ${extractLastErrorLine(segStderr)}`,
                  ),
                );
                return;
              }
              resolve(code);
            });
          });
          segClosePromise.catch(() => {});

          if (pipeSequence) {
            for (const fName of pipeSequence) {
              if (job.stopped) break;
              const buf = await fs.promises.readFile(
                path.join(framesToPipeDir, fName),
              );
              await sendFrame(segEncoder, segClosePromise, buf);
            }
          } else {
            // Duplicates directly follow their source, so one frame is enough.
            // A whole chunk of upscaled frames can take gigabytes.
            let currentName = "";
            let currentFrame: Buffer = Buffer.alloc(0);
            for (const entry of plan.emitOrder) {
              if (job.stopped) break;
              const srcName = entry.sourceFrame!;
              if (currentName !== srcName) {
                const filePath = path.join(chunkOutDir, srcName);
                if (!fs.existsSync(filePath)) {
                  throw new Error(
                    `Expected upscaled frame was not produced: ${srcName}`,
                  );
                }
                currentFrame = await fs.promises.readFile(filePath);
                currentName = srcName;
              }
              await sendFrame(segEncoder, segClosePromise, currentFrame);
            }
          }

          // A stop kills the encoder, which leaves a truncated segment. Only
          // exit code 0 after all frames proves that it is complete.
          let finished = false;
          if (!job.stopped) {
            segEncoder.stdin.end();
            finished = (await segClosePromise) === 0;
          }
          if (!finished) {
            try {
              segEncoder.stdin.destroy();
              segEncoder.kill();
            } catch {}
            await segClosePromise.catch(() => {});
            await fs.promises.rm(tmpSegmentPath, { force: true }).catch(() => {});
          } else {
            fs.renameSync(tmpSegmentPath, segmentPath);

            completedSet.add(chunkIndex);
            manifest!.completedChunks = Array.from(completedSet).sort(
              (a, b) => a - b,
            );
            manifest!.skippedDuplicateFrames = totalSkippedDuplicates;
            manifest!.updatedAt = Date.now();
            saveManifest(manifest!);

            // Only delete source input frames for this chunk AFTER the segment
            // is recorded as done.
            for (const fName of chunkFrames) {
              await fs.promises
                .unlink(path.join(inputFramesDir, fName))
                .catch(() => {});
            }

            emitProgress("upscaling", afterCompletedFrames / totalFrames, {
              message: `Upscaling frames... ${afterCompletedFrames}/${totalFrames}`,
              completedFrames: afterCompletedFrames,
              totalFrames,
              chunk: chunkIndex,
              totalChunks,
            });
          }

          await fs.promises
            .rm(chunkOutDir, { recursive: true, force: true })
            .catch(() => {});
          for (const dir of [rifeOutDir, materializedDir]) {
            await fs.promises
              .rm(dir, { recursive: true, force: true })
              .catch(() => {});
          }
        } catch (err: any) {
          await fs.promises
            .rm(chunkOutDir, { recursive: true, force: true })
            .catch(() => {});
          await fs.promises.rm(tmpSegmentPath, { force: true }).catch(() => {});
          segmentError = err instanceof Error ? err : new Error(String(err));
          throw segmentError;
        }
      };

      for (const range of chunks) {
        if (job.stopped) break;
        if (segmentError) throw segmentError;

        // Skip chunks already completed in a previous run
        if (completedSet.has(range.chunkIndex)) continue;

        const chunkFrames: string[] = [];
        for (let idx = range.start + 1; idx <= range.end; idx += 1) {
          chunkFrames.push(frameFileName(idx, frameExt));
        }

        const chunkInDir = path.join(workRoot, `chunk_in_${range.chunkIndex}`);
        const chunkOutDir = path.join(
          workRoot,
          `chunk_out_${range.chunkIndex}`,
        );
        fs.rmSync(chunkInDir, { recursive: true, force: true });
        fs.rmSync(chunkOutDir, { recursive: true, force: true });
        fs.mkdirSync(chunkInDir, { recursive: true });
        fs.mkdirSync(chunkOutDir, { recursive: true });

        // Deduplicate within each resumable chunk (so every chunk is self-contained for resume)
        let plan: ChunkDeduplicationPlan;
        if (deduplicateFrames) {
          const fingerprints = await hashFrameBatch(
            inputFramesDir,
            chunkFrames,
          );
          plan = planDeduplicatedChunk(fingerprints, null);
          totalSkippedDuplicates += plan.skippedCount;
        } else {
          plan = {
            uniqueFrames: [...chunkFrames],
            emitOrder: chunkFrames.map((name) => ({
              name,
              sourceFrame: name,
              reusePreviousChunk: false,
            })),
            skippedCount: 0,
            lastHash: null,
          };
        }

        for (const uniqueName of plan.uniqueFrames) {
          linkOrCopySync(
            path.join(inputFramesDir, uniqueName),
            path.join(chunkInDir, uniqueName),
          );
        }

        await upscaleChunkDirectory(
          chunkInDir,
          chunkOutDir,
          plan.uniqueFrames.length,
          chunkFrames.length,
          completedFramesCount,
          totalFrames,
          range.chunkIndex,
          range.totalChunks,
        );

        await fs.promises
          .rm(chunkInDir, { recursive: true, force: true })
          .catch(() => {});

        if (job.stopped) {
          await fs.promises
            .rm(chunkOutDir, { recursive: true, force: true })
            .catch(() => {});
          break;
        }

        completedFramesCount += chunkFrames.length;
        const afterFrames = completedFramesCount;

        // Wait for previous chunk's segment encoder, then launch this chunk's encoder in background
        await pendingSegmentPromise;
        if (segmentError) throw segmentError;

        pendingSegmentPromise = encodeChunkSegment(
          chunkOutDir,
          plan,
          chunkFrames,
          range.chunkIndex,
          range.totalChunks,
          afterFrames,
        );
        pendingSegmentPromise.catch(() => {});
      }

      await pendingSegmentPromise;
      if (segmentError) throw segmentError;

      if (job.stopped) {
        if (!resumable) {
          cleanupWorkRoot();
          return null;
        }
        logit(
          `⏸️ Video session ${sessionId} paused at ${manifest.completedChunks.length}/${manifest.totalChunks} chunks (resumable).`,
        );
        return null;
      }

      // Stage 3: Instant lossless stream-copy concat + audio muxing
      emitProgress("encoding", 0.5, {
        message: "Finalizing video...",
        completedFrames: totalFrames,
        totalFrames,
        chunk: chunks.length,
        totalChunks: chunks.length,
      });

      const concatListPath = path.join(workRoot, "concat.txt");
      const concatLines = chunks.map(
        (r) =>
          `file '${escapeConcatPath(
            path.join(
              segmentsDir,
              segmentFileName(r.chunkIndex, encodingProfile.container),
            ),
          )}'`,
      );
      fs.writeFileSync(concatListPath, concatLines.join("\n") + "\n", "utf8");

      const concatArgs = buildVideoConcatArgs({
        concatListPath,
        inputVideo,
        outputFile: partialOutput,
        codec: encodingProfile.codec,
        container: encodingProfile.container,
        keepAudio,
        hasAudio: mediaInfo.hasAudio,
        sourceStreams,
        trimStartSeconds: trimRange?.start ?? null,
        trimDurationSeconds: trimRange?.duration ?? null,
      });

      await runFfmpegCommand(
        concatArgs,
        "FFmpeg failed while finalizing the upscaled video",
      );
      publishOutput();

      if (resumable) discardVideoSession(sessionId);
      else cleanupWorkRoot();
    } else {
      // -----------------------------------------------------------------------
      // MODE B: Direct Streaming Pipe Pipeline (non-resumable fast path)
      // -----------------------------------------------------------------------
      const encodeArgs = buildVideoEncodeArgs({
        fpsRational: mediaInfo.fpsRational,
        inputVideo,
        outputFile: partialOutput,
        codec: encodingProfile.codec,
        container: encodingProfile.container,
        quality: encodingProfile.quality,
        keepAudio,
        hasAudio: mediaInfo.hasAudio,
        sourceStreams,
        usePipe: true,
        intermediateFormat,
        hardwareEncoder: selectedHwEncoder,
        trimStartSeconds: trimRange?.start ?? null,
        trimDurationSeconds: trimRange?.duration ?? null,
        ffmpegInterpolateFps: useFfmpegMci ? targetOutputFpsRational : null,
        interpolatedFrameCount: totalFrames * frameInterpolation,
      });

      const spawnedEncoder = spawn(ffmpegBin, encodeArgs, {
        windowsHide: true,
      });
      // Write errors are handled per frame in sendFrame.
      spawnedEncoder.stdin.on("error", () => {});
      const trackedEncoder: TrackedChildProcess = {
        process: spawnedEncoder,
        kill: () => spawnedEncoder.kill(),
      };
      job.track(trackedEncoder);

      let encoderStderrTail = "";
      let encoderFailed: Error | null = null;

      const encoderClosePromise = new Promise<void>((resolve, reject) => {
        spawnedEncoder.stderr.on("data", (chunk) => {
          encoderStderrTail = (encoderStderrTail + chunk.toString()).slice(
            -STDERR_TAIL_LIMIT,
          );
        });
        spawnedEncoder.on("error", (err) => {
          encoderFailed = new Error(
            `Failed to run FFmpeg encoder: ${err.message}`,
          );
          reject(encoderFailed);
        });
        spawnedEncoder.on("close", (code) => {
          job.untrack(trackedEncoder);
          if (job.stopped) {
            resolve();
            return;
          }
          if (code !== 0) {
            const detail = extractLastErrorLine(encoderStderrTail);
            encoderFailed = new Error(
              `FFmpeg failed while encoding the upscaled video (exit ${code}).${detail ? ` ${detail}` : ""}`,
            );
            reject(encoderFailed);
            return;
          }
          resolve();
        });
      });
      encoderClosePromise.catch(() => {});

      let processedFrames = 0;
      let previousChunkLastHash: string | null = null;
      let lastPipedUpscaledBuffer: Buffer | null = null;
      let pendingPipePromise: Promise<void> = Promise.resolve();
      let pipeError: Error | null = null;

      const pipeChunk = async (
        chunkOutDir: string,
        plan: ChunkDeduplicationPlan,
        chunkIndex: number,
        totalChunks: number,
        afterCompletedFrames: number,
      ) => {
        try {
          let currentName: string | null = null;
          for (const entry of plan.emitOrder) {
            if (job.stopped) break;
            if (encoderFailed) throw encoderFailed;
            let buf: Buffer;
            if (entry.reusePreviousChunk) {
              if (!lastPipedUpscaledBuffer) {
                throw new Error(
                  `Missing previous upscaled frame for ${entry.name}`,
                );
              }
              buf = lastPipedUpscaledBuffer;
            } else {
              const srcName = entry.sourceFrame!;
              // Duplicates directly follow their source, so only the latest
              // frame has to stay in memory.
              if (currentName !== srcName || !lastPipedUpscaledBuffer) {
                const fullPath = path.join(chunkOutDir, srcName);
                lastPipedUpscaledBuffer = await fs.promises.readFile(fullPath);
                currentName = srcName;
                await fs.promises.unlink(fullPath).catch(() => {});
              }
              buf = lastPipedUpscaledBuffer;
            }
            await sendFrame(spawnedEncoder, encoderClosePromise, buf);
          }
          await fs.promises
            .rm(chunkOutDir, { recursive: true, force: true })
            .catch(() => {});
          if (!job.stopped) {
            emitProgress("upscaling", afterCompletedFrames / totalFrames, {
              message: `Upscaling frames... ${afterCompletedFrames}/${totalFrames}`,
              completedFrames: afterCompletedFrames,
              totalFrames,
              chunk: chunkIndex,
              totalChunks,
            });
          }
        } catch (err: any) {
          await fs.promises
            .rm(chunkOutDir, { recursive: true, force: true })
            .catch(() => {});
          pipeError = err instanceof Error ? err : new Error(String(err));
          throw pipeError;
        }
      };

      for (const range of chunks) {
        if (job.stopped) break;
        if (encoderFailed) throw encoderFailed;
        if (pipeError) throw pipeError;

        const chunkFrames: string[] = [];
        for (let idx = range.start + 1; idx <= range.end; idx += 1) {
          chunkFrames.push(frameFileName(idx, frameExt));
        }

        const chunkInDir = path.join(workRoot, `chunk_in_${range.chunkIndex}`);
        const chunkOutDir = path.join(
          workRoot,
          `chunk_out_${range.chunkIndex}`,
        );
        fs.mkdirSync(chunkInDir, { recursive: true });
        fs.mkdirSync(chunkOutDir, { recursive: true });

        let plan: ChunkDeduplicationPlan;
        if (deduplicateFrames) {
          const fingerprints = await hashFrameBatch(
            inputFramesDir,
            chunkFrames,
          );
          plan = planDeduplicatedChunk(fingerprints, previousChunkLastHash);
          previousChunkLastHash = plan.lastHash;
          totalSkippedDuplicates += plan.skippedCount;
        } else {
          plan = {
            uniqueFrames: [...chunkFrames],
            emitOrder: chunkFrames.map((name) => ({
              name,
              sourceFrame: name,
              reusePreviousChunk: false,
            })),
            skippedCount: 0,
            lastHash: null,
          };
        }

        const uniqueSet = new Set(plan.uniqueFrames);
        for (const fName of chunkFrames) {
          const src = path.join(inputFramesDir, fName);
          if (uniqueSet.has(fName)) {
            fs.renameSync(src, path.join(chunkInDir, fName));
          } else {
            fs.unlinkSync(src);
          }
        }

        await upscaleChunkDirectory(
          chunkInDir,
          chunkOutDir,
          plan.uniqueFrames.length,
          chunkFrames.length,
          processedFrames,
          totalFrames,
          range.chunkIndex,
          range.totalChunks,
        );

        await fs.promises
          .rm(chunkInDir, { recursive: true, force: true })
          .catch(() => {});

        if (job.stopped) {
          await fs.promises
            .rm(chunkOutDir, { recursive: true, force: true })
            .catch(() => {});
          break;
        }

        processedFrames += chunkFrames.length;
        const completedAfter = processedFrames;

        await pendingPipePromise;
        if (pipeError) throw pipeError;
        if (encoderFailed) throw encoderFailed;

        pendingPipePromise = pipeChunk(
          chunkOutDir,
          plan,
          range.chunkIndex,
          range.totalChunks,
          completedAfter,
        );
        pendingPipePromise.catch(() => {});
      }

      await pendingPipePromise;
      if (pipeError) throw pipeError;

      if (job.stopped) {
        try {
          spawnedEncoder.stdin.destroy();
          spawnedEncoder.kill();
        } catch {}
        await encoderClosePromise.catch(() => {});
        await removePartialOutput();
        cleanupWorkRoot();
        return null;
      }

      emitProgress("encoding", 0.5, {
        message: "Finalizing video...",
        completedFrames: totalFrames,
        totalFrames,
        chunk: chunks.length,
        totalChunks: chunks.length,
      });

      spawnedEncoder.stdin.end();
      await encoderClosePromise;

      if (job.stopped) {
        await removePartialOutput();
        cleanupWorkRoot();
        return null;
      }

      publishOutput();
      cleanupWorkRoot();
    }

    let outputFileSize = 0;
    try {
      const stat = fs.statSync(outputFile);
      outputFileSize = stat.size;
      if (outputFileSize === 0) {
        throw new Error("empty output file");
      }
    } catch {
      throw new Error(
        "FFmpeg completed, but the output video file was missing or empty.",
      );
    }

    emitProgress("encoding", 1, {
      message: "Video upscaled successfully!",
      completedFrames: totalFrames,
      totalFrames,
      chunk: chunks.length,
      totalChunks: chunks.length,
    });

    const doneInfo: VideoDoneInfo = {
      outputPath: outputFile,
      inputPath: inputVideo,
      fileSize: outputFileSize,
      durationMs: Date.now() - startedAt,
      totalFrames: totalFrames * frameInterpolation,
      model,
      scaleLabel,
      codec: encodingProfile.codec,
      container: encodingProfile.container,
      usedEncoder: usedEncoderLabel,
      skippedDuplicateFrames: totalSkippedDuplicates,
      interpolationFactor: frameInterpolation,
      interpolationEngineUsed,
      trimmedRange: trimRange
        ? { start: trimRange.start, end: trimRange.end }
        : null,
    };

    logit("💯 Video upscaling complete: ", JSON.stringify(doneInfo));
    return doneInfo;
  } catch (error: any) {
    job.killChildren();
    // The background encoder uses the same folder. Let it wind down first.
    await pendingSegmentPromise.catch(() => {});
    await removePartialOutput();
    if (!resumable) {
      cleanupWorkRoot();
    } else if (!manifest) {
      // Nothing to resume yet: do not leave the extracted frames behind.
      discardVideoSession(sessionId);
      unregisterTempDir(workRoot);
    }
    if (job.stopped) {
      return null;
    }
    throw error;
  }
}

const videoUpscayl = async (_event, payload: VideoUpscaylPayload) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  const ui = windowUi(mainWindow);

  const job = startJob("interactive");

  try {
    const doneInfo = await runVideoUpscaylJob(job, payload, {
      onProgress: (info, overallFraction) => {
        if (job.stopped) return;
        ui.send(ELECTRON_COMMANDS.UPSCAYL_VIDEO_PROGRESS_INFO, info);
        ui.send(ELECTRON_COMMANDS.UPSCAYL_VIDEO_PROGRESS, info.message);
        ui.setProgressBar(Math.max(0, Math.min(1, overallFraction)));
      },
      onWarning: (message) =>
        ui.send(ELECTRON_COMMANDS.UPSCAYL_WARNING, message),
    });

    if (job.superseded) return;
    ui.setProgressBar(-1);
    if (!doneInfo) {
      return;
    }

    ui.send(ELECTRON_COMMANDS.UPSCAYL_VIDEO_DONE, doneInfo);
    showNotification("Upscayl-Next", "Video upscaled successfully!");
  } catch (error: any) {
    ui.setProgressBar(-1);
    const message =
      error instanceof Error
        ? error.message
        : `Video upscaling failed: ${error}`;
    logit("❌ Video upscaling failed: ", message);
    ui.send(ELECTRON_COMMANDS.UPSCAYL_ERROR, message);
  } finally {
    finishJob(job);
  }
};

export const resumeVideoSession = async (_event, sessionId: string) => {
  const manifest = loadVideoSessionManifest(sessionId);
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  if (!manifest) {
    windowUi(mainWindow).send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      `Video session not found: ${sessionId}`,
    );
    return;
  }

  await videoUpscayl(_event, {
    videoPath: manifest.inputVideo,
    outputPath: manifest.outputBasePath,
    model: manifest.model,
    scale: manifest.scale,
    gpuId: manifest.gpuId,
    saveImageAs: "png",
    compression: "0",
    customWidth: manifest.customWidth,
    useCustomWidth: manifest.useCustomWidth,
    tileSize: manifest.tileSize,
    ttaMode: manifest.ttaMode,
    threads: manifest.threads,
    videoCodec: manifest.videoCodec,
    videoContainer: manifest.videoContainer,
    videoQuality: manifest.videoQuality,
    keepAudio: manifest.keepAudio,
    intermediateFormat: manifest.intermediateFormat,
    useHardwareEncoding: manifest.useHardwareEncoding,
    deduplicateFrames: manifest.deduplicateFrames,
    frameInterpolation: manifest.frameInterpolation,
    interpolationEngine: manifest.interpolationEngine,
    trimStartSeconds: manifest.trimStartSeconds,
    trimEndSeconds: manifest.trimEndSeconds,
    resumable: true,
    resumeSessionId: manifest.sessionId,
  });
};

export default videoUpscayl;
