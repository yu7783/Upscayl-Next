import { execFile } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";
import { promisify } from "util";
import countOccurrences from "../../common/count-occurrences";
import decodePath from "../../common/decode-path";
import { MODELS } from "../../common/models-list";
import getThreadCount from "../../common/thread-count";
import {
  VideoDoneInfo,
  VideoProgressStage,
  VideoUpscaylPayload,
} from "../../common/types/types";
import {
  isEmptyTrimRange,
  resolveVideoTrimRange,
} from "../../common/video-upscayl-helpers";
import {
  registerTempDir,
  savedCustomModelsPath,
  unregisterTempDir,
} from "../utils/config-variables";
import { getBatchArguments } from "../utils/get-arguments";
import { modelsPath } from "../utils/get-resource-paths";
import { upscaleGif } from "../utils/gif-upscale";
import { JobContext } from "../utils/job-context";
import logit from "../utils/logit";
import { trackPartialOutput } from "../utils/partial-output";
import { runUpscayl, runWithTileRetry } from "../utils/run-upscayl";
import { getUniqueOutputPath } from "../utils/unique-output-path";
import { checkFfmpegStatus, probeVideoMediaInfo } from "./video-info";
import type { VideoJobCallbacks } from "./video-upscayl";

const STAGES: VideoProgressStage[] = ["extracting", "upscaling", "encoding"];

/** Upscale an animated GIF into a GIF instead of turning it into a video. */
export async function runGifUpscaylJob(
  job: JobContext,
  payload: VideoUpscaylPayload,
  callbacks: VideoJobCallbacks,
): Promise<VideoDoneInfo | null> {
  const startedAt = Date.now();
  const input = decodePath(payload.videoPath);
  const outputDir = decodePath(payload.outputPath ?? "");
  if (!payload.outputPath || !fs.existsSync(outputDir)) {
    throw new Error(
      `The output folder does not exist or cannot be read: ${outputDir}`,
    );
  }
  const status = checkFfmpegStatus();
  if (!status.ffmpegPath || !status.ffprobePath) {
    throw new Error(
      "FFmpeg was not found. Install FFmpeg to upscale animated GIFs.",
    );
  }
  const info = probeVideoMediaInfo(input);
  if (!info) throw new Error("The GIF could not be read.");
  const range = {
    startSeconds: payload.trimStartSeconds,
    endSeconds: payload.trimEndSeconds,
    duration: info.duration,
  };
  if (isEmptyTrimRange(range)) {
    throw new Error(
      "The selected time range is empty. The start must be before the end and within the video.",
    );
  }
  const trim = resolveVideoTrimRange(range);
  const customWidth = payload.useCustomWidth ? payload.customWidth : "";
  const scaleLabel = customWidth ? `${customWidth}px` : `${payload.scale}x`;
  const outputFile = getUniqueOutputPath(
    outputDir,
    `${path.parse(input).name}_upscayl_${payload.model}_${scaleLabel}.gif`,
  );
  const discardPartialOutput = trackPartialOutput(outputFile);
  const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-gif-"));
  registerTempDir(workDir);

  const report = (
    stage: VideoProgressStage,
    fraction: number,
    message: string,
    completedFrames = 0,
    totalFrames = 0,
  ) =>
    callbacks.onProgress?.(
      {
        stage,
        stageIndex: STAGES.indexOf(stage) + 1,
        totalStages: STAGES.length,
        percent: Math.round(fraction * 100),
        completedFrames,
        totalFrames,
        chunk: 1,
        totalChunks: 1,
        message,
      },
      fraction,
    );

  try {
    report("extracting", 0, "Extracting frames...");
    const { frames, skipped } = await upscaleGif({
      input,
      outputFile,
      workDir,
      ffprobe: status.ffprobePath,
      trim,
      throwIfStopped: () => job.throwIfStopped(),
      runFfmpeg: async (args) => {
        job.throwIfStopped();
        const running = promisify(execFile)(status.ffmpegPath!, args, {
          windowsHide: true,
          maxBuffer: 64 * 1024 * 1024,
        });
        const tracked = {
          process: running.child,
          kill: () => running.child.kill(),
        };
        job.track(tracked);
        try {
          await running;
        } catch (error: any) {
          job.throwIfStopped();
          const detail = String(error?.stderr ?? "").trim().split(/\r?\n/);
          throw new Error(
            `FFmpeg could not process the GIF. ${detail.slice(-2).join(" | ")}`,
          );
        } finally {
          job.untrack(tracked);
        }
      },
      upscaleFolder: (inputDir, resultDir, count) =>
        runWithTileRetry(
          job,
          payload.tileSize,
          async (tileSize) => {
            let completed = 0;
            const update = () =>
              report(
                "upscaling",
                0.05 + 0.85 * (completed / count),
                `Upscaling frames... ${completed}/${count}`,
                completed,
                count,
              );
            update();
            await runUpscayl({
              job,
              label: path.basename(input),
              args: getBatchArguments({
                inputDir,
                outputDir: resultDir,
                modelsPath:
                  payload.model in MODELS
                    ? modelsPath
                    : (savedCustomModelsPath ?? modelsPath),
                model: payload.model,
                gpuId: payload.gpuId,
                saveImageAs: "png",
                scale: payload.scale,
                customWidth,
                compression: "0",
                tileSize,
                ttaMode: payload.ttaMode,
                threads:
                  payload.threads?.trim() ||
                  getThreadCount({
                    totalImages: count,
                    cpuCount: os.cpus().length,
                  }),
              }),
              onText: (text) => {
                const finished = countOccurrences(text, "Successful");
                if (finished === 0) return;
                completed = Math.min(count, completed + finished);
                update();
              },
            });
          },
          (tileSize) =>
            callbacks.onWarning?.(
              `The GPU ran out of memory. Retrying with a smaller tile size (${tileSize}px)...`,
            ),
        ),
      onEncoding: (count) =>
        report("encoding", 0.92, "Creating the GIF...", count, count),
    });
    job.throwIfStopped();
    const doneInfo: VideoDoneInfo = {
      outputPath: outputFile,
      inputPath: input,
      fileSize: fs.statSync(outputFile).size,
      durationMs: Date.now() - startedAt,
      totalFrames: frames,
      model: payload.model,
      scaleLabel,
      codec: "gif",
      container: "gif",
      usedEncoder: "gif",
      skippedDuplicateFrames: skipped,
      trimmedRange: trim ? { start: trim.start, end: trim.end } : null,
    };
    report("encoding", 1, "GIF upscaled successfully!", frames, frames);
    logit("💯 GIF upscaling complete: ", JSON.stringify(doneInfo));
    return doneInfo;
  } catch (error) {
    await discardPartialOutput();
    if (job.stopped) return null;
    throw error;
  } finally {
    await fs.promises
      .rm(workDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
      .then(() => unregisterTempDir(workDir))
      .catch((error) =>
        logit("⚠️ Could not remove temporary folder: ", error),
      );
  }
}
