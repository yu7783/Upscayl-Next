import fs from "fs";
import os from "os";
import { getMainWindow } from "../main-window";
import {
  createIntermediateDir,
  listNewBatchOutputs,
  removeIntermediateDir,
  snapshotFolder,
} from "../utils/batch-files";
import { savedCustomModelsPath } from "../utils/config-variables";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import { spawnUpscayl } from "../utils/spawn-upscayl";
import { getBatchArguments } from "../utils/get-arguments";
import slash from "../utils/slash";
import { modelsPath } from "../utils/get-resource-paths";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { BatchUpscaylPayload } from "../../common/types/types";
import showNotification from "../utils/show-notification";
import { MODELS } from "../../common/models-list";
import { transferMetadata } from "../utils/copy-metadata";
import { BatchOutput, isBatchImage } from "../../common/batch-output-helpers";
import decodePath from "../../common/decode-path";
import getThreadCount from "../../common/thread-count";
import countOccurrences from "../../common/count-occurrences";
import {
  getFallbackTileSize,
  isVulkanMemoryError,
  VULKAN_MEMORY_ERROR_MESSAGE,
} from "../../common/vulkan-memory";
import { describeCrash } from "../utils/run-upscayl";
import { isUpscalerError } from "../../common/upscaler-output";
import { runFaceRestore } from "./face-restore";

const countImages = (dir: string): number => {
  try {
    // withFileTypes returns Dirent objects straight from the directory read.
    // Using dirent.isFile() avoids one statSync syscall per entry, which is a
    // measurable win on Windows and network drives with large folders.
    return fs
      .readdirSync(dir, { withFileTypes: true })
      .filter((entry) => entry.isFile() && isBatchImage(entry.name)).length;
  } catch {
    return 0;
  }
};

const batchUpscayl = async (event, payload: BatchUpscaylPayload) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;

  // decodePath("") normalises to ".", which would silently write into the
  // process working directory. Fail loudly instead so the user picks a folder.
  if (!payload.outputPath || payload.outputPath.trim().length === 0) {
    mainWindow.webContents.send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      "Please choose an output folder before starting a batch upscale.",
    );
    return;
  }

  const tileSize = payload.tileSize;
  const compression = payload.compression;
  const ttaMode = payload.ttaMode;
  const scale = payload.scale;
  const useCustomWidth = payload.useCustomWidth;
  const customWidth = useCustomWidth ? payload.customWidth : "";
  const model = payload.model;
  const gpuId = payload.gpuId;
  const saveImageAs = payload.saveImageAs;
  // GET THE IMAGE DIRECTORY
  const originalInputDir = decodePath(payload.batchFolderPath);
  // GET THE OUTPUT DIRECTORY
  const outputBasePath = decodePath(payload.outputPath);
  const outputFolderName = `upscayl_${saveImageAs}_${model}_${
    useCustomWidth ? `${customWidth}px` : `${scale}x`
  }`;
  const outputFolderPath = outputBasePath + slash + outputFolderName;
  const doubleUpscale = payload.doubleUpscale === true;
  const totalPasses = doubleUpscale ? 2 : 1;

  // VALIDATE THE INPUT DIRECTORY BEFORE SPAWNING THE BINARY.
  // Without this, a stale/incorrect payload reaches upscayl-bin and produces
  // the cryptic "Input path and Output path both must be either a file or a
  // directory!" error from issue #1405.
  try {
    if (!fs.statSync(originalInputDir).isDirectory()) {
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.UPSCAYL_ERROR,
        `The input path is not a folder: ${originalInputDir}`,
      );
      return;
    }
  } catch (error) {
    mainWindow.webContents.send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      `The input folder does not exist or cannot be read: ${originalInputDir}`,
    );
    return;
  }

  // VALIDATE THE OUTPUT DIRECTORY AS WELL. An empty/removed output path used to
  // fall through to "." and write into the process working directory.
  try {
    if (!fs.statSync(outputBasePath).isDirectory()) {
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.UPSCAYL_ERROR,
        `The output path is not a folder: ${outputBasePath}`,
      );
      return;
    }
  } catch (error) {
    mainWindow.webContents.send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      `The output folder does not exist or cannot be read: ${outputBasePath}`,
    );
    return;
  }

  const totalImages = countImages(originalInputDir);

  // upscayl-bin accepts "load:proc:save" thread counts (-j). An explicit value
  // from the settings always wins; otherwise scale the split with the real CPU
  // core count so weak machines are not oversubscribed and large ones are not
  // left idle.
  const threads =
    payload.threads?.trim() ||
    getThreadCount({
      totalImages,
      cpuCount: os.cpus().length,
    });

  // CREATE THE OUTPUT DIRECTORY.
  // mkdirSync with recursive:true is already a no-op when the folder exists,
  // so the extra existsSync stat call is redundant.
  let outputsBefore: Map<string, number>;
  let intermediateDir = "";
  try {
    fs.mkdirSync(outputFolderPath, { recursive: true });
    outputsBefore = snapshotFolder(outputFolderPath);
    if (doubleUpscale) intermediateDir = createIntermediateDir(outputBasePath);
  } catch (error: any) {
    mainWindow.webContents.send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      `Could not write to the output folder: ${error?.message ?? error}`,
    );
    return;
  }

  const isDefaultModel = model in MODELS;

  const job = startJob("interactive");
  let failed = false;
  let encounteredError = false;
  let pass = 0;
  let memoryRetries = 0;
  const MAX_MEMORY_RETRIES = 6;

  const cleanupIntermediate = () => {
    removeIntermediateDir(intermediateDir);
    intermediateDir = "";
  };

  const sendProgress = (completed: number) => {
    if (!mainWindow) return;
    const safeCompleted =
      totalImages > 0 ? Math.min(completed, totalImages) : completed;
    mainWindow.webContents.send(
      ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS_INFO,
      {
        pass,
        totalPasses,
        completed: safeCompleted,
        total: totalImages,
      },
    );
    if (totalImages > 0) {
      const overall = (pass - 1 + safeCompleted / totalImages) / totalPasses;
      mainWindow.setProgressBar(Math.max(0, Math.min(1, overall)));
    }
    // A new pass starts at 0 completed. Clear the previous pass' percentage so
    // the text under the bar does not keep showing "100.00%" during pass 2.
    if (completed === 0) {
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS,
        "0.00%",
      );
    }
  };

  const copyBatchMetadata = async (files: BatchOutput[]) => {
    try {
      // Copy in small chunks so a folder with thousands of images still
      // finishes quickly without opening thousands of handles at once.
      const CONCURRENCY = 8;
      for (let i = 0; i < files.length; i += CONCURRENCY) {
        if (job.stopped) return;
        const chunk = files.slice(i, i + CONCURRENCY);
        await Promise.all(
          chunk.map(async ({ input, output }) => {
            const outFile = outputFolderPath + slash + output;
            const originalFile = originalInputDir + slash + input;
            try {
              await transferMetadata(
                originalFile,
                outFile,
                payload.copyMetadata,
              );
            } catch (error) {
              logit("❌ Error copying metadata: ", error);
              mainWindow.webContents.send(
                ELECTRON_COMMANDS.METADATA_ERROR,
                String(error),
              );
            }
          }),
        );
      }
    } catch (err) {
      logit("❌ Error in batch metadata copy: ", err);
    }
  };

  const runPass = (currentTileSize: number = tileSize, isRetry = false) => {
    if (!mainWindow || job.stopped) return;
    if (!isRetry) pass += 1;

    const passInputDir = pass === 1 ? originalInputDir : intermediateDir;
    const passOutputDir =
      pass === totalPasses ? outputFolderPath : intermediateDir;

    logit(
      `🚀 Starting batch pass ${pass}/${totalPasses}` +
        (isRetry ? ` (tile size ${currentTileSize}px)` : ""),
    );
    sendProgress(0);

    const upscayl = spawnUpscayl(
      getBatchArguments({
        inputDir: passInputDir,
        outputDir: passOutputDir,
        modelsPath: isDefaultModel
          ? modelsPath
          : (savedCustomModelsPath ?? modelsPath),
        model,
        gpuId,
        saveImageAs,
        scale,
        customWidth,
        compression,
        tileSize: currentTileSize,
        ttaMode,
        threads,
      }),
      logit,
    );

    job.track(upscayl);

    let completed = 0;
    let passFailed = false;
    let retrying = false;
    let stderrTail = "";

    const retryWithSmallerTile = (text: string): boolean => {
      if (!isVulkanMemoryError(text)) return false;
      // A failed run may print the same error on several lines.
      if (retrying) return true;
      const fallbackTileSize = getFallbackTileSize(currentTileSize);
      if (fallbackTileSize === null || memoryRetries >= MAX_MEMORY_RETRIES) {
        return false;
      }

      memoryRetries += 1;
      retrying = true;
      upscayl.kill();
      mainWindow?.setProgressBar(-1);
      logit(
        `⚠️ Vulkan memory allocation failed during batch pass ${pass}. Retrying with tile size ${fallbackTileSize}px...`,
      );
      mainWindow?.webContents.send(
        ELECTRON_COMMANDS.UPSCAYL_WARNING,
        `The GPU ran out of memory (vk Allocated memory failed). Retrying batch pass ${pass}/${totalPasses} with a smaller tile size (${fallbackTileSize}px)...`,
      );
      // Give the driver a moment to release the failed allocation. Re-run the
      // same pass so already finished images in earlier passes are kept.
      setTimeout(() => {
        if (job.stopped) {
          cleanupIntermediate();
          return;
        }
        runPass(fallbackTileSize, true);
      }, 750);
      return true;
    };

    const onError = (data: any) => {
      if (!mainWindow || retrying || passFailed || job.stopped) return;
      const text = data.toString();
      mainWindow.setProgressBar(-1);
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS,
        text,
      );
      if (retryWithSmallerTile(text)) return;
      failed = true;
      passFailed = true;
      upscayl.kill();
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.UPSCAYL_ERROR,
        isVulkanMemoryError(text)
          ? VULKAN_MEMORY_ERROR_MESSAGE
          : `Error upscaling images! ${text}`,
      );
    };

    const onData = (data: any) => {
      if (!mainWindow || retrying) return;
      const text = data.toString();
      stderrTail = (stderrTail + text).slice(-800);
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS,
        text,
      );
      const successCount = countOccurrences(text, "Successful");
      if (successCount > 0) {
        completed += successCount;
        sendProgress(completed);
      }
      if (retryWithSmallerTile(text)) return;
      if (isUpscalerError(text)) {
        logit("❌ ", text);
        encounteredError = true;
        onError(text);
      } else if (text.includes("Resizing")) {
        mainWindow.webContents.send(ELECTRON_COMMANDS.SCALING_AND_CONVERTING);
      }
    };

    const onClose = async (code: number | null) => {
      if (!mainWindow) return;
      // A retried pass is handled by the new process, not this one.
      if (retrying) return;
      // A crash can end the process without printing any error text.
      if (code !== 0) onError(describeCrash(code, stderrTail));
      if (passFailed || failed || job.stopped) {
        cleanupIntermediate();
        finishJob(job);
        return;
      }

      logit(`💯 Batch pass ${pass}/${totalPasses} done`);

      if (pass < totalPasses) {
        // Continue with the tile size that actually worked for this pass.
        runPass(currentTileSize);
        return;
      }

      const newOutputs = listNewBatchOutputs(
        originalInputDir,
        outputFolderPath,
        saveImageAs,
        outputsBefore,
      );

      if (payload.faceRestore) {
        try {
          for (const { output } of newOutputs) {
            if (job.stopped) break;
            const fr = await runFaceRestore(
              job,
              outputFolderPath + slash + output,
              payload.faceRestoreStrength,
            );
            if (!fr.applied && fr.warning) {
              mainWindow.webContents.send(
                ELECTRON_COMMANDS.UPSCAYL_WARNING,
                fr.warning,
              );
              break;
            }
          }
        } catch (err) {
          logit("❌ Error in batch face restoration: ", err);
        }
      }

      await copyBatchMetadata(newOutputs);
      cleanupIntermediate();
      finishJob(job);
      if (job.stopped) return;
      mainWindow.setProgressBar(-1);
      mainWindow.webContents.send(
        ELECTRON_COMMANDS.FOLDER_UPSCAYL_DONE,
        outputFolderPath,
      );
      if (!encounteredError) {
        showNotification("Upscayled", "Images upscayled successfully!");
      } else {
        showNotification(
          "Upscayled",
          "Images were upscayled but encountered some errors!",
        );
      }
    };

    upscayl.process.stderr.on("data", onData);
    upscayl.process.on("error", onError);
    upscayl.process.on("close", onClose);
  };

  runPass(tileSize);
};

export default batchUpscayl;
