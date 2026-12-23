import fs from "fs";
import { app, BrowserWindow } from "electron";
import path, { parse } from "path";
import { getMainWindow } from "../main-window";
import { commandOutcome, windowUi } from "../utils/window-ui";
import {
  savedCustomModelsPath,
} from "../utils/config-variables";
import slash from "../utils/slash";
import { spawnUpscayl } from "../utils/spawn-upscayl";
import {
  getDoubleUpscaleArguments,
  getDoubleUpscaleSecondPassArguments,
} from "../utils/get-arguments";
import { modelsPath } from "../utils/get-resource-paths";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { DoubleUpscaylPayload } from "../../common/types/types";
import { ImageFormat } from "../types/types";
import showNotification from "../utils/show-notification";
import getFilenameFromPath from "../../common/get-file-name";
import decodePath from "../../common/decode-path";
import { prepareJobImage } from "../utils/prepare-job-image";
import { MODELS } from "../../common/models-list";
import { transferMetadata } from "../utils/copy-metadata";
import {
  getFallbackTileSize,
  isVulkanMemoryError,
  VULKAN_MEMORY_ERROR_MESSAGE,
} from "../../common/vulkan-memory";
import { trackPartialOutput } from "../utils/partial-output";
import { describeCrash } from "../utils/run-upscayl";
import { buildMultiModelOutputPath } from "../../common/multi-model-helpers";
import { isUpscalerError } from "../../common/upscaler-output";
import { runFaceRestore } from "./face-restore";
import { resolveOutput } from "../utils/output-index";

const doubleUpscayl = async (event, payload: DoubleUpscaylPayload) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  const ui = windowUi(mainWindow);
  const outcome = commandOutcome(ui);
  await outcome.guard(() => upscaleTwice(payload, mainWindow, ui, outcome));
};

const upscaleTwice = async (
  payload: DoubleUpscaylPayload,
  mainWindow: BrowserWindow,
  ui: ReturnType<typeof windowUi>,
  outcome: ReturnType<typeof commandOutcome>,
) => {

  const tileSize = payload.tileSize;
  const compression = payload.compression;
  const ttaMode = payload.ttaMode;
  const scale = payload.scale;
  const useCustomWidth = payload.useCustomWidth;
  const customWidth = useCustomWidth ? payload.customWidth : "";
  const model = payload.model;
  const gpuId = payload.gpuId as string;
  const saveImageAs = payload.saveImageAs as ImageFormat;
  const imagePath = decodePath(payload.imagePath);
  try {
    if (!fs.statSync(imagePath).isFile()) {
      throw new Error("not a file");
    }
  } catch {
    ui.send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      `The selected image path is not a valid file: ${imagePath}`,
    );
    return;
  }
  let outputDir = decodePath(payload.outputPath);
  try {
    if (
      !payload.outputPath ||
      payload.outputPath.trim().length === 0 ||
      !fs.statSync(outputDir).isDirectory()
    ) {
      throw new Error("not a directory");
    }
  } catch {
    ui.send(
      ELECTRON_COMMANDS.UPSCAYL_ERROR,
      `The output path is not a valid folder: ${outputDir}`,
    );
    return;
  }
  const fullfileName = getFilenameFromPath(imagePath);
  const fileName = parse(fullfileName).name;

  const totalPasses = 2;
  // The image is decoded/encoded twice here. Giving the load/save stages an
  // extra worker reduces wall-clock time without inflating GPU memory.
  // An explicit value from the settings overrides this default.
  const threads = payload.threads?.trim() || "2:2:2";
  const updateProgressBar = (passNumber: number, data: string) => {
    if (!mainWindow) return;
    const match = data.match(/(\d+(?:\.\d+)?)%/);
    if (!match) return;
    const percent = Math.min(Math.max(parseFloat(match[1]), 0), 100);
    const overall = ((passNumber - 1) + percent / 100) / totalPasses;
    ui.setProgressBar(Math.max(0, Math.min(1, overall)));
  };
  ui.send(ELECTRON_COMMANDS.UPSCAYL_PASS_INFO, {
    pass: 1,
    totalPasses,
  });

  const isDefaultModel = model in MODELS;

  // Named differently from a single pass, which would otherwise reuse this file.
  const outFile = buildMultiModelOutputPath({
    outputDir,
    separator: slash,
    fileName,
    model,
    scale,
    useCustomWidth,
    customWidth,
    saveImageAs,
    doubleUpscale: true,
  });

  // A double upscale always runs again. The record keeps other runs from
  // taking this result for another source.
  const output = resolveOutput(
    app.getPath("userData"),
    outFile,
    imagePath,
    true,
  );

  // UPSCALE
  const job = outcome.start(startJob("interactive"));
  const discardPartialOutput = trackPartialOutput(outFile);
  const preparedImage = await prepareJobImage(job, imagePath, saveImageAs);
  let memoryRetries = 0;
  const MAX_MEMORY_RETRIES = 6;

  /**
   * Runs the two-pass upscale. A Vulkan/VRAM allocation failure aborts the
   * whole flow and retries both passes with a smaller tile size, so a partial
   * second pass is never upscaled again from a corrupt intermediate file.
   */
  const startFlow = (currentTileSize: number) => {
    if (job.stopped) {
      discardPartialOutput();
      return;
    }
    let failed = false;
    let failed2 = false;
    let retrying = false;
    let stderrTail = "";

    const upscayl = spawnUpscayl(
      getDoubleUpscaleArguments({
        inputDir: path.dirname(preparedImage),
        // decodePath already decoded imagePath above. Decoding the filename a
        // second time throws on literal "%" characters in Windows file names.
        fullfileName: path.basename(preparedImage),
        outFile,
        modelsPath: isDefaultModel
          ? modelsPath
          : (savedCustomModelsPath ?? modelsPath),
        model,
        scale,
        customWidth,
        gpuId,
        saveImageAs,
        tileSize: currentTileSize,
        threads,
      }),
      logit,
    );

    let upscayl2: ReturnType<typeof spawnUpscayl> | undefined;

    job.track(upscayl);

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
      upscayl2?.kill();
      ui.setProgressBar(-1);
      logit(
        `⚠️ Vulkan memory allocation failed. Retrying with tile size ${fallbackTileSize}px...`,
      );
      ui.send(
        ELECTRON_COMMANDS.UPSCAYL_WARNING,
        `The GPU ran out of memory (vk Allocated memory failed). Retrying with a smaller tile size (${fallbackTileSize}px)...`,
      );
      // Give the driver a moment to release the failed allocation.
      setTimeout(
        () => outcome.guard(() => startFlow(fallbackTileSize)),
        750,
      );
      return true;
    };

    // SECOND PASS FUNCTIONS
    const onError2 = (data: string | Buffer) => {
      if (!mainWindow || retrying || failed2 || job.stopped) return;
      const text = data.toString();
      ui.setProgressBar(-1);
      // SEND UPSCAYL PROGRESS TO RENDERER
      ui.send(
        ELECTRON_COMMANDS.DOUBLE_UPSCAYL_PROGRESS,
        text,
      );
      if (retryWithSmallerTile(text)) return;
      // SET FAILED TO TRUE
      failed2 = true;
      outcome.fail(
        isVulkanMemoryError(text)
          ? VULKAN_MEMORY_ERROR_MESSAGE
          : "Error upscaling image. Error: " + text,
      );
      showNotification("Upscayl Failure", "Failed to upscale image!");
      upscayl2?.kill();
      return;
    };

    const onData2 = (data: string | Buffer) => {
      if (!mainWindow || retrying) return;
      // CONVERT DATA TO STRING
      const text = data.toString();
      stderrTail = (stderrTail + text).slice(-800);
      updateProgressBar(2, text);
      // SEND UPSCAYL PROGRESS TO RENDERER
      ui.send(
        ELECTRON_COMMANDS.DOUBLE_UPSCAYL_PROGRESS,
        text,
      );
      // IF PROGRESS HAS ERROR, UPSCAYL FAILED
      if (retryWithSmallerTile(text)) return;
      if (isUpscalerError(text)) {
        onError2(text);
      } else if (text.includes("Resizing")) {
        ui.send(ELECTRON_COMMANDS.SCALING_AND_CONVERTING);
      }
    };

    const onClose2 = async (code: number | null) => {
      if (!mainWindow) return;
      // A retried flow is handled by the new process, not this one.
      if (retrying) return;
      if (code !== 0) {
        onError2(describeCrash(code, stderrTail));
      }
      if (!failed2 && !job.stopped) {
        logit("💯 Done upscaling");

        ui.setProgressBar(-1);
        if (payload.faceRestore && fs.existsSync(outFile)) {
          const fr = await runFaceRestore(
            job,
            outFile,
            payload.faceRestoreStrength,
          );
          if (!fr.applied && fr.warning) {
            ui.send(
              ELECTRON_COMMANDS.UPSCAYL_WARNING,
              fr.warning,
            );
          }
        }
        if (!job.stopped) {
          try {
            await transferMetadata(imagePath, outFile, payload.copyMetadata);
          } catch (error) {
            logit("❌ Error copying metadata: ", error);
            ui.send(
              ELECTRON_COMMANDS.METADATA_ERROR,
              String(error),
            );
          }
        }
        finishJob(job);
        if (job.stopped) {
          await discardPartialOutput();
          return;
        }
        output.record();
        outcome.done(ELECTRON_COMMANDS.DOUBLE_UPSCAYL_DONE, outFile);
        showNotification("Upscayled", "Image upscayled successfully!");
        return;
      }
      await discardPartialOutput();
    };

    // FIRST PASS FUNCTIONS
    const onError = (data: string | Buffer) => {
      if (!mainWindow || retrying || failed || job.stopped) return;
      const text = data.toString();
      ui.setProgressBar(-1);
      // SEND UPSCAYL PROGRESS TO RENDERER
      ui.send(
        ELECTRON_COMMANDS.DOUBLE_UPSCAYL_PROGRESS,
        text,
      );
      if (retryWithSmallerTile(text)) return;
      // SET FAILED TO TRUE
      failed = true;
      outcome.fail(
        isVulkanMemoryError(text)
          ? VULKAN_MEMORY_ERROR_MESSAGE
          : "Error upscaling image. Error: " + text,
      );
      showNotification("Upscayl Failure", "Failed to upscale image!");
      upscayl.kill();
      return;
    };

    const onData = (data: string | Buffer) => {
      if (!mainWindow || retrying) return;
      // CONVERT DATA TO STRING
      const text = data.toString();
      stderrTail = (stderrTail + text).slice(-800);
      updateProgressBar(1, text);
      // SEND UPSCAYL PROGRESS TO RENDERER
      ui.send(
        ELECTRON_COMMANDS.DOUBLE_UPSCAYL_PROGRESS,
        text,
      );
      // IF PROGRESS HAS ERROR, UPSCAYL FAILED
      if (retryWithSmallerTile(text)) return;
      if (isUpscalerError(text)) {
        onError(text);
      } else if (text.includes("Resizing")) {
        ui.send(ELECTRON_COMMANDS.SCALING_AND_CONVERTING);
      }
    };

    const onClose = (code: number | null) => {
      // A retried flow is handled by the new process, not this one.
      if (retrying) return;
      // A crash can end the process without printing any error text.
      if (code !== 0) {
        onError(describeCrash(code, stderrTail));
      } else if (!failed && !fs.existsSync(outFile)) {
        onError("The upscaler finished without creating an output file.");
      }
      // IF NOT FAILED
      if (failed || job.stopped) {
        discardPartialOutput();
      } else {
        ui.setProgressBar(0.5);
        ui.send(ELECTRON_COMMANDS.UPSCAYL_PASS_INFO, {
          pass: 2,
          totalPasses,
        });
        // Reset the percentage text so the second pass does not appear to start
        // at 100% while the first pass result is being re-upscaled.
        ui.send(
          ELECTRON_COMMANDS.DOUBLE_UPSCAYL_PROGRESS,
          "0.00%",
        );
        // SPAWN A SECOND PASS
        const secondPass = spawnUpscayl(
          getDoubleUpscaleSecondPassArguments({
            outFile,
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
        upscayl2 = secondPass;
        logit("🚀 Upscaling Second Pass");
        job.track(secondPass);
        secondPass.process.stderr.on("data", onData2);
        secondPass.process.on("error", onError2);
        secondPass.process.on("close", (code) =>
          outcome.guard(async () => {
            try {
              await onClose2(code);
            } catch (error) {
              await discardPartialOutput();
              throw error;
            }
          }),
        );
      }
    };

    upscayl.process.stderr.on("data", onData);
    upscayl.process.on("error", onError);
    upscayl.process.on("close", (code) =>
      outcome.guard(async () => {
        try {
          await onClose(code);
        } catch (error) {
          await discardPartialOutput();
          throw error;
        }
      }),
    );
  };

  await startFlow(tileSize);
};

export default doubleUpscayl;
