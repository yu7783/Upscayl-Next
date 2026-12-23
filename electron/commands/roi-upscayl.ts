import fs from "fs";
import os from "os";
import path from "path";
import sharp from "sharp";
import { BrowserWindow } from "electron";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import decodePath from "../../common/decode-path";
import { MODELS } from "../../common/models-list";
import {
  calculateMultiModelProgress,
  normalizeModelSelection,
} from "../../common/multi-model-helpers";
import { clampRoiRect } from "../../common/roi-helpers";
import {
  MultiModelProgressInfo,
  MultiModelResult,
  RoiUpscaylDonePayload,
  RoiUpscaylPayload,
} from "../../common/types/types";
import { getMainWindow } from "../main-window";
import { commandOutcome, windowUi } from "../utils/window-ui";
import {
  registerTempDir,
  savedCustomModelsPath,
  unregisterTempDir,
} from "../utils/config-variables";
import {
  getDoubleUpscaleArguments,
  getDoubleUpscaleSecondPassArguments,
  getSingleImageArguments,
} from "../utils/get-arguments";
import { modelsPath } from "../utils/get-resource-paths";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import { runUpscayl, runWithTileRetry } from "../utils/run-upscayl";
import { keepsTransparency, writeCleanEdges } from "../utils/transparent-input";
import { runFaceRestore } from "./face-restore";

/** Folder of the last preview. The window shows its files until the next one. */
let previousTempDir = "";

const removePreviousPreview = () => {
  const dir = previousTempDir;
  previousTempDir = "";
  if (!dir) return;
  // A preview that was just stopped can hold a file a little longer.
  fs.promises
    .rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
    .then(() => unregisterTempDir(dir))
    .catch((error) => logit("⚠️ Could not remove the old preview: ", error));
};

const roiUpscayl = async (_event: unknown, payload: RoiUpscaylPayload) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  const ui = windowUi(mainWindow);
  const outcome = commandOutcome(ui);
  await outcome.guard(() => previewRegion(payload, mainWindow, ui, outcome));
};

const previewRegion = async (
  payload: RoiUpscaylPayload,
  mainWindow: BrowserWindow,
  ui: ReturnType<typeof windowUi>,
  outcome: ReturnType<typeof commandOutcome>,
) => {
  const sendError = outcome.fail;

  const models = normalizeModelSelection(payload.models ?? []);
  if (models.length === 0) {
    sendError("Please select at least one model for ROI preview.");
    return;
  }

  const imagePath = decodePath(payload.imagePath);
  if (!fs.existsSync(imagePath) || !fs.statSync(imagePath).isFile()) {
    sendError(`The selected image path is not a valid file: ${imagePath}`);
    return;
  }

  const job = outcome.start(startJob("interactive"));
  let clamped: ReturnType<typeof clampRoiRect> = null;
  let tempDir = "";
  let cropInputPath = "";

  try {
    // The region was drawn on the photo as displayed, so turn it upright first.
    const { autoOrient } = await sharp(imagePath).metadata();
    clamped = clampRoiRect(payload.roi, autoOrient.width, autoOrient.height);
    if (!clamped) {
      sendError(
        "Selected ROI region is too small (minimum 16×16 px). Draw a larger area.",
      );
      return;
    }

    tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-roi-"));
    registerTempDir(tempDir);
    removePreviousPreview();
    previousTempDir = tempDir;
    cropInputPath = path.join(tempDir, "roi_crop.png");

    await sharp(imagePath)
      .autoOrient()
      .extract({
        left: clamped.x,
        top: clamped.y,
        width: clamped.width,
        height: clamped.height,
      })
      .png()
      .toFile(cropInputPath);
    if (keepsTransparency(payload.saveImageAs)) {
      const cleaned = path.join(tempDir, "roi_clean.png");
      if (await writeCleanEdges(cropInputPath, cleaned)) {
        fs.renameSync(cleaned, cropInputPath);
      }
    }
  } catch (err: any) {
    sendError(`Failed to crop ROI region: ${err?.message ?? err}`);
    return;
  }

  const scale = payload.scale;
  const useCustomWidth = payload.useCustomWidth;
  const customWidth = useCustomWidth ? payload.customWidth : "";
  const gpuId = payload.gpuId;
  const saveImageAs = payload.saveImageAs;
  const compression = payload.compression;
  const tileSize = payload.tileSize;
  const ttaMode = payload.ttaMode;
  const doubleUpscale = payload.doubleUpscale === true;
  const totalPasses = doubleUpscale ? 2 : 1;
  const threads = payload.threads?.trim() || undefined;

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
    const info: MultiModelProgressInfo = {
      modelIndex,
      totalModels: models.length,
      modelId,
      pass,
      totalPasses,
      modelPercent: Math.round(
        ((pass - 1 + Math.min(Math.max(passPercent, 0), 100) / 100) /
          totalPasses) *
          100,
      ),
      overallPercent: Math.round(overallFraction * 100),
      completedModels,
    };
    ui.send(
      ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_PROGRESS,
      info,
    );
    ui.setProgressBar(overallFraction);
  };

  for (let i = 0; i < models.length; i += 1) {
    if (job.stopped) break;
    const modelId = models[i];
    const isDefaultModel = modelId in MODELS;
    const resolvedModelsPath = isDefaultModel
      ? modelsPath
      : (savedCustomModelsPath ?? modelsPath);
    const outFile = path.join(tempDir, `roi_${i}_${modelId}.${saveImageAs}`);

    const startMs = Date.now();
    const runPass = (args: string[], pass: number) =>
      runUpscayl({
        job,
        args,
        label: modelId,
        onPercent: (percent) => emitProgress(i, modelId, pass, percent, i),
      });

    try {
      await runWithTileRetry(job, tileSize, async (currentTileSize) => {
        emitProgress(i, modelId, 1, 0, i);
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
              inputDir: tempDir,
              fileNameWithExt: "roi_crop.png",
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
            inputDir: tempDir,
            fullfileName: "roi_crop.png",
          }),
          1,
        );
        emitProgress(i, modelId, 2, 0, i);
        await runPass(
          getDoubleUpscaleSecondPassArguments({
            ...common,
            compression,
            ttaMode,
          }),
          2,
        );
      });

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

      emitProgress(i, modelId, totalPasses, 100, i + 1);
      results.push({
        modelId,
        outputPath: outFile,
        durationMs: Date.now() - startMs,
        status: "done",
      });
    } catch (err: any) {
      if (job.stopped) break;
      results.push({
        modelId,
        outputPath: "",
        durationMs: Date.now() - startMs,
        status: "error",
        error: err?.message ?? String(err),
      });
    }
  }

  finishJob(job);
  // A newer run already owns the progress bar and the result view.
  if (job.superseded) return;
  ui.setProgressBar(-1);
  const donePayload: RoiUpscaylDonePayload = {
    cropInputPath,
    roi: clamped,
    results,
    stopped: job.stopped,
  };
  outcome.done(ELECTRON_COMMANDS.ROI_UPSCAYL_DONE, donePayload);
};

export default roiUpscayl;
