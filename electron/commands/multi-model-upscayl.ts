import fs from "fs";
import { app, BrowserWindow } from "electron";
import path, { parse } from "path";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import decodePath from "../../common/decode-path";
import { prepareJobImage } from "../utils/prepare-job-image";
import getFilenameFromPath from "../../common/get-file-name";
import { MODELS } from "../../common/models-list";
import {
  buildMultiModelOutputPath,
  calculateMultiModelProgress,
  normalizeModelSelection,
} from "../../common/multi-model-helpers";
import {
  MultiModelDonePayload,
  MultiModelProgressInfo,
  MultiModelResult,
  MultiModelUpscaylPayload,
} from "../../common/types/types";
import { getMainWindow } from "../main-window";
import { commandOutcome, windowUi } from "../utils/window-ui";
import { savedCustomModelsPath } from "../utils/config-variables";
import { transferMetadata } from "../utils/copy-metadata";
import {
  getDoubleUpscaleArguments,
  getDoubleUpscaleSecondPassArguments,
  getSingleImageArguments,
} from "../utils/get-arguments";
import { getPlatform } from "../utils/get-device-specs";
import { modelsPath } from "../utils/get-resource-paths";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import { runUpscayl, runWithTileRetry } from "../utils/run-upscayl";
import showNotification from "../utils/show-notification";
import slash from "../utils/slash";
import { trackPartialOutput } from "../utils/partial-output";
import { runFaceRestore } from "./face-restore";
import { resolveOutput } from "../utils/output-index";

const multiModelUpscayl = async (_event, payload: MultiModelUpscaylPayload) => {
  const mainWindow = getMainWindow();

  if (!mainWindow) {
    logit("No main window found");
    return;
  }
  const ui = windowUi(mainWindow);
  const outcome = commandOutcome(ui);
  await outcome.guard(() => compareModels(payload, mainWindow, ui, outcome));
};

const compareModels = async (
  payload: MultiModelUpscaylPayload,
  mainWindow: BrowserWindow,
  ui: ReturnType<typeof windowUi>,
  outcome: ReturnType<typeof commandOutcome>,
) => {

  const sendError = outcome.fail;

  const models = normalizeModelSelection(payload.models ?? []);
  if (models.length === 0) {
    sendError("Please select at least one model to compare.");
    return;
  }

  const imagePath = decodePath(payload.imagePath);
  try {
    if (!fs.statSync(imagePath).isFile()) {
      throw new Error("not a file");
    }
  } catch {
    sendError(`The selected image path is not a valid file: ${imagePath}`);
    return;
  }

  const outputDir = decodePath(payload.outputPath);
  try {
    if (
      !payload.outputPath ||
      payload.outputPath.trim().length === 0 ||
      !fs.statSync(outputDir).isDirectory()
    ) {
      throw new Error("not a directory");
    }
  } catch {
    sendError(`The output path is not a valid folder: ${outputDir}`);
    return;
  }

  const fileNameWithExt = getFilenameFromPath(imagePath);
  const fileName = parse(fileNameWithExt).name;

  const scale = payload.scale;
  const useCustomWidth = payload.useCustomWidth;
  const customWidth = useCustomWidth ? payload.customWidth : "";
  const gpuId = payload.gpuId;
  const saveImageAs = payload.saveImageAs;
  const compression = payload.compression;
  const overwrite = payload.overwrite;
  const tileSize = payload.tileSize;
  const ttaMode = payload.ttaMode;
  const doubleUpscale = payload.doubleUpscale === true;
  const totalPasses = doubleUpscale ? 2 : 1;
  const threads = payload.threads?.trim() || undefined;

  const job = outcome.start(startJob("interactive"));
  const preparedImage = await prepareJobImage(job, imagePath, saveImageAs);

  const results: MultiModelResult[] = [];

  const emitProgress = (
    modelIndex: number,
    modelId: string,
    pass: number,
    passPercent: number,
    completedModels: number,
  ) => {
    if (job.stopped || mainWindow.isDestroyed()) return;
    const overallFraction = calculateMultiModelProgress({
      modelIndex,
      totalModels: models.length,
      pass,
      totalPasses,
      passPercent,
    });
    const modelPercent = Math.round(
      ((pass - 1 + Math.min(Math.max(passPercent, 0), 100) / 100) /
        totalPasses) *
        100,
    );
    const info: MultiModelProgressInfo = {
      modelIndex,
      totalModels: models.length,
      modelId,
      pass,
      totalPasses,
      modelPercent,
      overallPercent: Math.round(overallFraction * 100),
      completedModels,
    };

    ui.send(
      ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_PROGRESS,
      info,
    );
    ui.setProgressBar(overallFraction);
  };

  const runModelWithRetry = async (
    modelIndex: number,
    modelId: string,
    outFile: string,
    completedModels: number,
  ): Promise<void> => {
    const isDefaultModel = modelId in MODELS;
    const resolvedModelsPath = isDefaultModel
      ? modelsPath
      : (savedCustomModelsPath ?? modelsPath);

    const runPass = (args: string[], pass: number) =>
      runUpscayl({
        job,
        args,
        label: modelId,
        onPercent: (percent) =>
          emitProgress(modelIndex, modelId, pass, percent, completedModels),
      });

    await runWithTileRetry(
      job,
      tileSize,
      async (currentTileSize) => {
        emitProgress(modelIndex, modelId, 1, 0, completedModels);
        const common = {
          outFile,
          modelsPath: resolvedModelsPath,
          model: modelId,
          scale,
          gpuId,
          saveImageAs,
          customWidth,
          tileSize: currentTileSize,
          threads,
        };

        if (!doubleUpscale) {
          await runPass(
            getSingleImageArguments({
              ...common,
              inputDir: path.dirname(preparedImage),
              fileNameWithExt: path.basename(preparedImage),
              compression,
              ttaMode,
            }),
            1,
          );
          return;
        }

        await runPass(
          getDoubleUpscaleArguments({
            ...common,
            inputDir: path.dirname(preparedImage),
            fullfileName: path.basename(preparedImage),
          }),
          1,
        );
        emitProgress(modelIndex, modelId, 2, 0, completedModels);
        await runPass(
          getDoubleUpscaleSecondPassArguments({
            ...common,
            compression,
            ttaMode,
          }),
          2,
        );
      },
      (smallerTileSize) =>
        ui.send(
          ELECTRON_COMMANDS.UPSCAYL_WARNING,
          `The GPU ran out of memory on "${modelId}". Retrying with a smaller tile size (${smallerTileSize}px)...`,
        ),
    );
  };

  logit(
    `🚀 Starting Multi-Model Compare (${models.length} models): `,
    models.join(", "),
  );

  for (let i = 0; i < models.length; i += 1) {
    if (job.stopped) break;

    const modelId = models[i];
    const baseFile = buildMultiModelOutputPath({
      outputDir,
      separator: slash,
      fileName,
      model: modelId,
      scale,
      useCustomWidth,
      customWidth,
      saveImageAs,
      doubleUpscale,
    });
    const output = resolveOutput(
      app.getPath("userData"),
      baseFile,
      imagePath,
      overwrite === true,
    );
    const outFile = output.file;

    if (outFile.length >= 255 && getPlatform() === "win") {
      const result: MultiModelResult = {
        modelId,
        outputPath: "",
        durationMs: 0,
        status: "error",
        error:
          "Output path exceeds the Windows 255-character limit. Shorten the filename or choose a shorter output folder.",
      };
      results.push(result);
      ui.send(
        ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_RESULT,
        result,
      );
      continue;
    }

    if (output.reuse) {
      logit(`✅ Reusing existing output for ${modelId}: `, outFile);
      emitProgress(i, modelId, totalPasses, 100, i + 1);
      const result: MultiModelResult = {
        modelId,
        outputPath: outFile,
        durationMs: 0,
        status: "done",
        cached: true,
      };
      results.push(result);
      ui.send(
        ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_RESULT,
        result,
      );
      continue;
    }

    const discardPartialOutput = trackPartialOutput(outFile);
    const modelStart = Date.now();
    try {
      await runModelWithRetry(i, modelId, outFile, i);
      if (!job.stopped && !fs.existsSync(outFile)) {
        throw new Error("The upscaler finished without creating an output file.");
      }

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

      if (!job.stopped && fs.existsSync(outFile)) {
        try {
          await transferMetadata(imagePath, outFile, payload.copyMetadata);
        } catch (metaError) {
          logit(`❌ Error copying metadata for ${modelId}: `, metaError);
          ui.send(
            ELECTRON_COMMANDS.METADATA_ERROR,
            String(metaError),
          );
        }
      }

      if (job.stopped) {
        await discardPartialOutput();
        break;
      }
      emitProgress(i, modelId, totalPasses, 100, i + 1);
      if (fs.existsSync(outFile)) output.record();

      const result: MultiModelResult = {
        modelId,
        outputPath: outFile,
        durationMs: Date.now() - modelStart,
        status: "done",
      };
      results.push(result);
      ui.send(
        ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_RESULT,
        result,
      );
      logit(
        `✅ Finished model ${i + 1}/${models.length} (${modelId}) in ${result.durationMs}ms`,
      );
    } catch (err: any) {
      await discardPartialOutput();
      if (job.stopped) {
        logit(`🛑 Stopped during model ${modelId}`);
        break;
      }

      const errorMessage =
        err instanceof Error ? err.message : String(err ?? "Unknown error");
      logit(`❌ Model ${modelId} failed: `, errorMessage);

      const result: MultiModelResult = {
        modelId,
        outputPath: "",
        durationMs: Date.now() - modelStart,
        status: "error",
        error: errorMessage,
      };
      results.push(result);
      ui.send(
        ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_RESULT,
        result,
      );
    }
  }

  finishJob(job);
  // A newer run already owns the progress bar and the result view.
  if (job.superseded) return;
  ui.setProgressBar(-1);

  const succeededCount = results.filter((r) => r.status === "done").length;
  const donePayload: MultiModelDonePayload = {
    results,
    stopped: job.stopped,
  };

  ui.send(
    ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_DONE,
    donePayload,
  );

  if (!job.stopped) {
    if (succeededCount > 0) {
      showNotification(
        "Upscayl-Next",
        `Compared ${succeededCount}/${models.length} models successfully!`,
      );
    } else if (results.length > 0) {
      sendError(
        results[0].error ??
          "All selected models failed during multi-model comparison.",
      );
    }
  }
};

export default multiModelUpscayl;
