import fs from "fs";
import { app, BrowserWindow } from "electron";
import { modelsPath } from "../utils/get-resource-paths";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import {
  savedCustomModelsPath,
} from "../utils/config-variables";
import { getSingleImageArguments } from "../utils/get-arguments";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import slash from "../utils/slash";
import { spawnUpscayl } from "../utils/spawn-upscayl";
import path, { parse } from "path";
import { getMainWindow } from "../main-window";
import { commandOutcome, windowUi } from "../utils/window-ui";
import { ImageUpscaylPayload } from "../../common/types/types";
import { ImageFormat } from "../types/types";
import showNotification from "../utils/show-notification";
import getFilenameFromPath from "../../common/get-file-name";
import decodePath from "../../common/decode-path";
import { prepareJobImage } from "../utils/prepare-job-image";
import { MODELS } from "../../common/models-list";
import { getPlatform } from "../utils/get-device-specs";
import { transferMetadata } from "../utils/copy-metadata";
import {
  getFallbackTileSize,
  isVulkanMemoryError,
  VULKAN_MEMORY_ERROR_MESSAGE,
} from "../../common/vulkan-memory";
import { trackPartialOutput } from "../utils/partial-output";
import { isUpscalerError } from "../../common/upscaler-output";
import { describeCrash } from "../utils/run-upscayl";
import { runFaceRestore } from "./face-restore";
import { resolveOutput } from "../utils/output-index";

const imageUpscayl = async (event, payload: ImageUpscaylPayload) => {
  const mainWindow = getMainWindow();

  if (!mainWindow) {
    logit("No main window found");
    return;
  }
  const ui = windowUi(mainWindow);
  const outcome = commandOutcome(ui);
  await outcome.guard(() => upscaleImage(payload, mainWindow, ui, outcome));
};

const upscaleImage = async (
  payload: ImageUpscaylPayload,
  mainWindow: BrowserWindow,
  ui: ReturnType<typeof windowUi>,
  outcome: ReturnType<typeof commandOutcome>,
) => {

  // GET VARIABLES
  const tileSize = payload.tileSize;
  const compression = payload.compression;
  const ttaMode = payload.ttaMode;
  const threads = payload.threads?.trim() || undefined;
  const scale = payload.scale;
  const useCustomWidth = payload.useCustomWidth;
  const customWidth = useCustomWidth ? payload.customWidth : "";
  const model = payload.model as string;
  const gpuId = payload.gpuId as string;
  const saveImageAs = payload.saveImageAs as ImageFormat;
  const overwrite = payload.overwrite as boolean;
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
  const fileNameWithExt = getFilenameFromPath(imagePath);
  const fileName = parse(fileNameWithExt).name;

  const baseFile =
    outputDir +
    slash +
    fileName +
    "_upscayl_" +
    (useCustomWidth ? `${customWidth}px_` : `${scale}x_`) +
    model +
    "." +
    saveImageAs;
  // Another source with the same name must not get this one's result.
  const output = resolveOutput(
    app.getPath("userData"),
    baseFile,
    imagePath,
    overwrite,
  );
  const outFile = output.file;

  const isDefaultModel = model in MODELS;

  // Check if filename is too long
  if (outFile.length >= 255) {
    if (getPlatform() === "win") {
      logit("Filename too long for Windows.");
      ui.send(
        ELECTRON_COMMANDS.UPSCAYL_ERROR,
        "The filename exceeds the maximum path length allowed by Windows. Please shorten the filename or choose a different save location.",
      );
      return;
    } else {
      ui.send(
        ELECTRON_COMMANDS.UPSCAYL_WARNING,
        "The output filename exceeds 255 characters, which is over the max path length allowed by Windows, though your OS supports it. Please consider shortening the filename next time.",
      );
    }
  }

  // UPSCALE
  if (output.reuse) {
    // If already upscayled, just output that file
    logit("✅ Already upscayled at: ", outFile);
    ui.send(ELECTRON_COMMANDS.UPSCAYL_DONE, outFile);
  } else {
    logit(
      "✅ Upscayl Variables: ",
      JSON.stringify({
        model,
        gpuId,
        saveImageAs,
        imagePath,
        outputDir,
        outFile,
        fileName,
        scale,
        compression,
        customWidth,
        useCustomWidth,
        tileSize,
      }),
    );
    const job = outcome.start(startJob("interactive"));
    const discardPartialOutput = trackPartialOutput(outFile);
    const preparedImage = await prepareJobImage(job, imagePath, saveImageAs);
    let failed = false;
    let memoryRetries = 0;
    const MAX_MEMORY_RETRIES = 6;

    /**
     * Runs one upscale attempt. If the GPU cannot allocate memory, the attempt
     * is killed and the same image is retried with a smaller tile size so the
     * upscale can still complete instead of failing outright.
     */
    const startAttempt = (currentTileSize: number) => {
      if (job.stopped) {
        discardPartialOutput();
        return;
      }
      let attemptFailed = false;
      let retrying = false;
      let stderrTail = "";

      const upscayl = spawnUpscayl(
        getSingleImageArguments({
          // decodePath already decoded imagePath above. Decoding these values a
          // second time throws on literal "%" characters in Windows paths.
          inputDir: path.dirname(preparedImage),
          fileNameWithExt: path.basename(preparedImage),
          outFile,
          modelsPath: isDefaultModel
            ? modelsPath
            : (savedCustomModelsPath ?? modelsPath),
          model,
          scale,
          gpuId,
          saveImageAs,
          customWidth,
          compression,
          tileSize: currentTileSize,
          ttaMode,
          threads,
        }),
        logit,
      );

      job.track(upscayl);

      const retryWithSmallerTile = (text: string): boolean => {
        if (!isVulkanMemoryError(text)) return false;
        // A single failed run can print the error more than once. Swallow the
        // follow-up lines while the retry timer is pending.
        if (retrying) return true;
        const fallbackTileSize = getFallbackTileSize(currentTileSize);
        if (fallbackTileSize === null || memoryRetries >= MAX_MEMORY_RETRIES) {
          return false;
        }

        memoryRetries += 1;
        retrying = true;
        attemptFailed = true;
        upscayl.kill();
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
          () => outcome.guard(() => startAttempt(fallbackTileSize)),
          750,
        );
        return true;
      };

      const onData = (data: string | Buffer) => {
        // Ignore any remaining output from an attempt that is being retried.
        if (retrying) return;
        const text = data.toString();
        stderrTail = (stderrTail + text).slice(-800);
        logit(text);
        const progress = parseFloat(text);
        if (!Number.isNaN(progress)) {
          ui.setProgressBar(progress / 100);
        }
        ui.send(
          ELECTRON_COMMANDS.UPSCAYL_PROGRESS,
          text,
        );
        if (retryWithSmallerTile(text)) return;
        if (isUpscalerError(text)) {
          onError(text);
        } else if (text.includes("Resizing")) {
          ui.send(
            ELECTRON_COMMANDS.SCALING_AND_CONVERTING,
          );
        }
      };
      const onError = (data: string | Buffer) => {
        if (!mainWindow || retrying || failed || job.stopped) return;
        const text = data.toString();
        ui.setProgressBar(-1);
        // Process-level errors can also report a Vulkan allocation failure.
        if (retryWithSmallerTile(text)) return;
        failed = true;
        attemptFailed = true;
        upscayl.kill();
        outcome.fail(
          isVulkanMemoryError(text) ? VULKAN_MEMORY_ERROR_MESSAGE : text,
        );
        return;
      };
      const onClose = async (code: number | null) => {
        // A retried attempt is handled by the new process, not this one.
        if (retrying) return;
        if (!attemptFailed && !job.stopped) {
          // A crash can end the process without printing any error text.
          if (code !== 0) {
            onError(describeCrash(code, stderrTail));
          } else if (!fs.existsSync(outFile)) {
            onError("The upscaler finished without creating an output file.");
          }
        }
        if (!failed && !attemptFailed && !job.stopped) {
          logit("💯 Done upscaling");
          // Free up memory
          upscayl.kill();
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
              await transferMetadata(
                imagePath,
                outFile,
                payload.copyMetadata,
              );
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
          outcome.done(ELECTRON_COMMANDS.UPSCAYL_DONE, outFile);
          showNotification("Upscayl", "Image upscayled successfully!");
          return;
        }
        await discardPartialOutput();
      };

      upscayl.process.stderr.on("data", onData);
      upscayl.process.on("error", onError);
      upscayl.process.on("close", (code) =>
        outcome.guard(async () => {
          try {
            await onClose(code);
          } catch (error) {
            // A result without the later steps must not be reused.
            await discardPartialOutput();
            throw error;
          }
        }),
      );
    };

    await startAttempt(tileSize);
  }
};

export default imageUpscayl;
