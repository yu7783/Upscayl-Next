import fs from "fs";
import os from "os";
import path, { parse } from "path";
import { isBatchImage } from "../../common/batch-output-helpers";
import countOccurrences from "../../common/count-occurrences";
import decodePath from "../../common/decode-path";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import getDirectoryFromPath from "../../common/get-directory-from-path";
import getFilenameFromPath from "../../common/get-file-name";
import {
  clearFinishedJobs,
  createQueueJob,
  enqueueJob,
  moveQueueJob,
  pickNextPendingJob,
  QueueJob,
  QueueJobPayload,
  QueueJobType,
  QueueSnapshot,
  removeQueueJob,
  updateQueueJob,
} from "../../common/job-queue-helpers";
import { MODELS } from "../../common/models-list";
import {
  buildMultiModelOutputPath,
  normalizeModelSelection,
} from "../../common/multi-model-helpers";
import getThreadCount from "../../common/thread-count";
import {
  BatchUpscaylPayload,
  DoubleUpscaylPayload,
  ImageUpscaylPayload,
  MultiModelUpscaylPayload,
  VideoUpscaylPayload,
} from "../../common/types/types";
import { getMainWindow } from "../main-window";
import {
  createIntermediateDir,
  listNewBatchOutputs,
  removeIntermediateDir,
  snapshotFolder,
} from "../utils/batch-files";
import { savedCustomModelsPath } from "../utils/config-variables";
import { transferMetadata } from "../utils/copy-metadata";
import {
  getBatchArguments,
  getDoubleUpscaleArguments,
  getDoubleUpscaleSecondPassArguments,
  getSingleImageArguments,
} from "../utils/get-arguments";
import { modelsPath } from "../utils/get-resource-paths";
import {
  finishJob,
  JobContext,
  startJob,
  STOPPED_ERROR,
  stopJobs,
} from "../utils/job-context";
import logit from "../utils/logit";
import { runUpscayl, runWithTileRetry } from "../utils/run-upscayl";
import showNotification from "../utils/show-notification";
import slash from "../utils/slash";
import { trackPartialOutput } from "../utils/partial-output";
import { runFaceRestore } from "./face-restore";
import { runVideoUpscaylJob } from "./video-upscayl";

let queueJobs: QueueJob[] = [];
let queueRunning = false;
let queuePaused = false;

const getSnapshot = (): QueueSnapshot => ({
  jobs: queueJobs,
  isRunning: queueRunning,
  isPaused: queuePaused,
});

const broadcastQueue = () => {
  const mainWindow = getMainWindow();
  if (!mainWindow || mainWindow.isDestroyed()) return;
  mainWindow.webContents.send(ELECTRON_COMMANDS.QUEUE_UPDATE, getSnapshot());
};

/** Run `task`, and remove `outFile` again if it did not finish. */
const keepOnSuccess = async (outFile: string, task: () => Promise<void>) => {
  const discardPartialOutput = trackPartialOutput(outFile);
  try {
    await task();
  } catch (error) {
    await discardPartialOutput();
    throw error;
  }
};

/** Optional steps after the upscale of a single image. */
const finishImage = async (
  context: JobContext,
  payload: {
    faceRestore?: boolean;
    faceRestoreStrength?: number;
    copyMetadata?: boolean;
  },
  imagePath: string,
  outFile: string,
) => {
  if (!fs.existsSync(outFile)) {
    throw new Error("The upscaler finished without creating an output file.");
  }
  if (payload.faceRestore) {
    await runFaceRestore(context, outFile, payload.faceRestoreStrength);
  }
  context.throwIfStopped();
  try {
    await transferMetadata(imagePath, outFile, payload.copyMetadata);
  } catch (error) {
    logit("⚠️ Could not copy metadata in queued job: ", error);
  }
  context.throwIfStopped();
};

async function executeJob(job: QueueJob, context: JobContext): Promise<string> {
  const run = (args: string[], onPercent: (percent: number) => void) =>
    runUpscayl({ job: context, args, label: job.label, onPercent });

  const updateProgress = (percent: number) => {
    queueJobs = updateQueueJob(queueJobs, job.id, {
      progress: Math.max(0, Math.min(100, Math.round(percent))),
    });
    broadcastQueue();
  };

  if (job.type === "video") {
    const payload = job.payload as VideoUpscaylPayload;
    const doneInfo = await runVideoUpscaylJob(context, payload, {
      onProgress: (info) => updateProgress(info.percent),
    });
    if (!doneInfo) {
      throw new Error(
        context.stopped
          ? STOPPED_ERROR
          : "Video upscale did not produce output.",
      );
    }
    return doneInfo.outputPath;
  }

  if (job.type === "image" || job.type === "double") {
    const payload = job.payload as ImageUpscaylPayload | DoubleUpscaylPayload;
    const imagePath = decodePath(payload.imagePath);
    const inputDir = getDirectoryFromPath(imagePath);
    const outputDir = decodePath(payload.outputPath);
    const fileNameWithExt = getFilenameFromPath(imagePath);
    const fileName = parse(fileNameWithExt).name;
    const useCustomWidth = payload.useCustomWidth;
    const customWidth = useCustomWidth ? payload.customWidth : "";
    const outFile = buildMultiModelOutputPath({
      outputDir,
      separator: slash,
      fileName,
      model: payload.model,
      scale: payload.scale,
      useCustomWidth,
      customWidth,
      saveImageAs: payload.saveImageAs,
      doubleUpscale: job.type === "double",
    });

    // Same rule as the main button: only a single pass reuses existing files.
    if (
      job.type === "image" &&
      !(payload as ImageUpscaylPayload).overwrite &&
      fs.existsSync(outFile)
    ) {
      logit("✅ Already upscayled at: ", outFile);
      return outFile;
    }

    const resolvedModels =
      payload.model in MODELS
        ? modelsPath
        : (savedCustomModelsPath ?? modelsPath);

    await keepOnSuccess(outFile, async () => {
      await runWithTileRetry(context, payload.tileSize, async (tileSize) => {
        if (job.type === "double") {
          await run(
            getDoubleUpscaleArguments({
              inputDir,
              fullfileName: fileNameWithExt,
              outFile,
              modelsPath: resolvedModels,
              model: payload.model,
              scale: payload.scale,
              customWidth,
              gpuId: payload.gpuId,
              saveImageAs: payload.saveImageAs,
              tileSize,
              threads: payload.threads?.trim() || "2:2:2",
            }),
            (pct) => updateProgress(pct * 0.5),
          );
          await run(
            getDoubleUpscaleSecondPassArguments({
              outFile,
              modelsPath: resolvedModels,
              model: payload.model,
              gpuId: payload.gpuId,
              saveImageAs: payload.saveImageAs,
              scale: payload.scale,
              customWidth,
              compression: payload.compression,
              tileSize,
              ttaMode: payload.ttaMode,
              threads: payload.threads?.trim() || "2:2:2",
            }),
            (pct) => updateProgress(50 + pct * 0.5),
          );
        } else {
          await run(
            getSingleImageArguments({
              inputDir,
              fileNameWithExt,
              outFile,
              modelsPath: resolvedModels,
              model: payload.model,
              scale: payload.scale,
              gpuId: payload.gpuId,
              saveImageAs: payload.saveImageAs,
              customWidth,
              compression: payload.compression,
              tileSize,
              ttaMode: payload.ttaMode,
              threads: payload.threads?.trim() || undefined,
            }),
            updateProgress,
          );
        }
      });
      await finishImage(context, payload, imagePath, outFile);
    });
    return outFile;
  }

  if (job.type === "multi-model") {
    const payload = job.payload as MultiModelUpscaylPayload;
    const models = normalizeModelSelection(payload.models ?? []);
    const imagePath = decodePath(payload.imagePath);
    const inputDir = getDirectoryFromPath(imagePath);
    const outputDir = decodePath(payload.outputPath);
    const fileNameWithExt = getFilenameFromPath(imagePath);
    const fileName = parse(fileNameWithExt).name;
    const useCustomWidth = payload.useCustomWidth;
    const customWidth = useCustomWidth ? payload.customWidth : "";

    for (let i = 0; i < models.length; i += 1) {
      context.throwIfStopped();
      const modelId = models[i];
      const outFile = buildMultiModelOutputPath({
        outputDir,
        separator: slash,
        fileName,
        model: modelId,
        scale: payload.scale,
        useCustomWidth,
        customWidth,
        saveImageAs: payload.saveImageAs,
        doubleUpscale: payload.doubleUpscale === true,
      });
      if (!payload.overwrite && fs.existsSync(outFile)) {
        logit("✅ Reusing existing output: ", outFile);
        updateProgress(((i + 1) / models.length) * 100);
        continue;
      }
      const resolvedModels =
        modelId in MODELS ? modelsPath : (savedCustomModelsPath ?? modelsPath);

      await keepOnSuccess(outFile, async () => {
        await runWithTileRetry(context, payload.tileSize, async (tileSize) => {
          if (payload.doubleUpscale) {
            await run(
              getDoubleUpscaleArguments({
                inputDir,
                fullfileName: fileNameWithExt,
                outFile,
                modelsPath: resolvedModels,
                model: modelId,
                scale: payload.scale,
                customWidth,
                gpuId: payload.gpuId,
                saveImageAs: payload.saveImageAs,
                tileSize,
                threads: payload.threads?.trim() || "2:2:2",
              }),
              (pct) =>
                updateProgress(((i + (pct / 100) * 0.5) / models.length) * 100),
            );
            await run(
              getDoubleUpscaleSecondPassArguments({
                outFile,
                modelsPath: resolvedModels,
                model: modelId,
                gpuId: payload.gpuId,
                saveImageAs: payload.saveImageAs,
                scale: payload.scale,
                customWidth,
                compression: payload.compression,
                tileSize,
                ttaMode: payload.ttaMode,
                threads: payload.threads?.trim() || "2:2:2",
              }),
              (pct) =>
                updateProgress(
                  ((i + 0.5 + (pct / 100) * 0.5) / models.length) * 100,
                ),
            );
          } else {
            await run(
              getSingleImageArguments({
                inputDir,
                fileNameWithExt,
                outFile,
                modelsPath: resolvedModels,
                model: modelId,
                scale: payload.scale,
                gpuId: payload.gpuId,
                saveImageAs: payload.saveImageAs,
                customWidth,
                compression: payload.compression,
                tileSize,
                ttaMode: payload.ttaMode,
                threads: payload.threads?.trim() || undefined,
              }),
              (pct) => updateProgress(((i + pct / 100) / models.length) * 100),
            );
          }
        });
        await finishImage(context, payload, imagePath, outFile);
      });
    }
    return outputDir;
  }

  // Batch folder upscale
  const payload = job.payload as BatchUpscaylPayload;
  const inputDir = decodePath(payload.batchFolderPath);
  const outputBase = decodePath(payload.outputPath);
  const useCustomWidth = payload.useCustomWidth;
  const customWidth = useCustomWidth ? payload.customWidth : "";
  const outputFolderPath = path.join(
    outputBase,
    `upscayl_${payload.saveImageAs}_${payload.model}_${
      useCustomWidth ? `${customWidth}px` : `${payload.scale}x`
    }`,
  );
  fs.mkdirSync(outputFolderPath, { recursive: true });
  const resolvedModels =
    payload.model in MODELS
      ? modelsPath
      : (savedCustomModelsPath ?? modelsPath);
  const outputsBefore = snapshotFolder(outputFolderPath);
  const totalImages = fs
    .readdirSync(inputDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && isBatchImage(entry.name)).length;
  const threads =
    payload.threads?.trim() ||
    getThreadCount({ totalImages, cpuCount: os.cpus().length });
  const totalPasses = payload.doubleUpscale ? 2 : 1;
  const intermediateDir = payload.doubleUpscale
    ? createIntermediateDir(outputBase)
    : "";

  try {
    for (let pass = 1; pass <= totalPasses; pass += 1) {
      await runWithTileRetry(context, payload.tileSize, async (tileSize) => {
        let completed = 0;
        await runUpscayl({
          job: context,
          label: job.label,
          args: getBatchArguments({
            inputDir: pass === 1 ? inputDir : intermediateDir,
            outputDir:
              pass === totalPasses ? outputFolderPath : intermediateDir,
            modelsPath: resolvedModels,
            model: payload.model,
            gpuId: payload.gpuId,
            saveImageAs: payload.saveImageAs,
            scale: payload.scale,
            customWidth,
            compression: payload.compression,
            tileSize,
            ttaMode: payload.ttaMode,
            threads,
          }),
          onText: (text) => {
            const finished = countOccurrences(text, "Successful");
            if (finished === 0 || totalImages === 0) return;
            completed = Math.min(totalImages, completed + finished);
            updateProgress(
              ((pass - 1 + completed / totalImages) / totalPasses) * 100,
            );
          },
        });
      });
    }
  } finally {
    removeIntermediateDir(intermediateDir);
  }

  const newOutputs = listNewBatchOutputs(
    inputDir,
    outputFolderPath,
    payload.saveImageAs,
    outputsBefore,
  );
  for (const { input, output } of newOutputs) {
    context.throwIfStopped();
    const outFile = path.join(outputFolderPath, output);
    if (payload.faceRestore) {
      await runFaceRestore(context, outFile, payload.faceRestoreStrength);
    }
    if (!context.stopped) {
      try {
        await transferMetadata(
          path.join(inputDir, input),
          outFile,
          payload.copyMetadata,
        );
      } catch (error) {
        logit("⚠️ Could not copy metadata in queued batch job: ", error);
      }
    }
  }

  return outputFolderPath;
}

async function processQueueLoop(): Promise<void> {
  if (queueRunning) return;
  queueRunning = true;
  queuePaused = false;
  broadcastQueue();

  let completedInRun = 0;

  try {
    while (!queuePaused) {
      const next = pickNextPendingJob(queueJobs);
      if (!next) break;

      queueJobs = updateQueueJob(queueJobs, next.id, {
        status: "running",
        startedAt: Date.now(),
        progress: 0,
      });
      broadcastQueue();
      logit(`📋 Queue starting [${next.type}]: ${next.label}`);

      const context = startJob("queue");
      try {
        const outputPath = await executeJob(next, context);
        context.throwIfStopped();
        queueJobs = updateQueueJob(queueJobs, next.id, {
          status: "done",
          progress: 100,
          finishedAt: Date.now(),
          outputPath,
        });
        completedInRun += 1;
        logit(`✅ Queue finished: ${next.label}`);
      } catch (err: any) {
        const isStopped = context.stopped;
        queueJobs = updateQueueJob(queueJobs, next.id, {
          status: isStopped ? "cancelled" : "error",
          finishedAt: Date.now(),
          error: isStopped
            ? "Cancelled by user"
            : (err?.message ?? String(err)),
        });
        logit(`❌ Queue job failed (${next.label}): `, err?.message ?? err);
      } finally {
        finishJob(context);
      }

      broadcastQueue();
    }
  } finally {
    queueRunning = false;
    broadcastQueue();
    if (completedInRun > 0 && !queuePaused) {
      showNotification(
        "Upscayl-Next Queue",
        `Finished ${completedInRun} queued job(s)!`,
      );
    }
  }
}

export async function handleQueueGet(): Promise<QueueSnapshot> {
  return getSnapshot();
}

export async function handleQueueAdd(
  _event: unknown,
  input: {
    type: QueueJobType;
    label: string;
    detail?: string;
    payload: QueueJobPayload;
    autoStart?: boolean;
  },
): Promise<QueueSnapshot> {
  const job = createQueueJob({
    type: input.type,
    label: input.label,
    detail: input.detail,
    payload: input.payload,
  });
  queueJobs = enqueueJob(queueJobs, job);
  broadcastQueue();
  if (input.autoStart && !queueRunning && !queuePaused) {
    processQueueLoop();
  }
  return getSnapshot();
}

export async function handleQueueRemove(
  _event: unknown,
  jobId: string,
): Promise<QueueSnapshot> {
  queueJobs = removeQueueJob(queueJobs, jobId);
  broadcastQueue();
  return getSnapshot();
}

export async function handleQueueReorder(
  _event: unknown,
  payload: { jobId: string; direction: "up" | "down" },
): Promise<QueueSnapshot> {
  queueJobs = moveQueueJob(queueJobs, payload.jobId, payload.direction);
  broadcastQueue();
  return getSnapshot();
}

export async function handleQueueClear(): Promise<QueueSnapshot> {
  queueJobs = clearFinishedJobs(queueJobs);
  broadcastQueue();
  return getSnapshot();
}

export async function handleQueueStart(): Promise<QueueSnapshot> {
  queuePaused = false;
  processQueueLoop();
  return getSnapshot();
}

/** Cancel the running job and leave the remaining jobs paused. */
export async function handleQueueCancel(): Promise<QueueSnapshot> {
  if (queueRunning) queuePaused = true;
  stopJobs("queue");
  broadcastQueue();
  return getSnapshot();
}

export async function handleQueuePause(): Promise<QueueSnapshot> {
  queuePaused = true;
  broadcastQueue();
  return getSnapshot();
}
