import fs from "fs";
import os from "os";
import path from "path";
import {
  buildBatchFolderName,
  isComicArchive,
} from "../../common/batch-folder-helpers";
import { BatchOutput, mapBatchOutputs } from "../../common/batch-output-helpers";
import getModelScale from "../../common/check-model-scale";
import countOccurrences from "../../common/count-occurrences";
import decodePath from "../../common/decode-path";
import { MODELS } from "../../common/models-list";
import getThreadCount from "../../common/thread-count";
import { BatchUpscaylPayload } from "../../common/types/types";
import { runFaceRestore } from "../commands/face-restore";
import {
  createIntermediateDir,
  listNewBatchOutputs,
  removeIntermediateDir,
  snapshotFolder,
} from "./batch-files";
import { assertSeparateFolders, collectBatchFolders } from "./batch-folders";
import {
  countComicPages,
  extractComicPages,
  writeUpscaledComic,
} from "./comic-archive";
import { savedCustomModelsPath } from "./config-variables";
import { transferMetadata } from "./copy-metadata";
import { getBatchArguments } from "./get-arguments";
import { modelsPath } from "./get-resource-paths";
import { JobContext } from "./job-context";
import logit from "./logit";
import { runUpscayl, runWithTileRetry } from "./run-upscayl";
import { prepareFolderEdges } from "./transparent-input";

export type BatchProgress = {
  pass: number;
  totalPasses: number;
  completed: number;
  total: number;
  /** Progress of the whole batch from 0 to 1. */
  fraction: number;
};

export type BatchCallbacks = {
  onProgress?: (progress: BatchProgress) => void;
  onText?: (text: string) => void;
  onWarning?: (message: string) => void;
  onMetadataError?: (message: string) => void;
};

const METADATA_CONCURRENCY = 8;

const requireFolder = (dir: string, kind: "input" | "output") => {
  let isFolder: boolean;
  try {
    isFolder = fs.statSync(dir).isDirectory();
  } catch {
    throw new Error(`The ${kind} folder does not exist or cannot be read: ${dir}`);
  }
  if (!isFolder) throw new Error(`The ${kind} path is not a folder: ${dir}`);
};

/**
 * Upscale a folder, optionally with its subfolders, or a comic archive.
 * Shared by the main button and the job queue. Returns the result folder.
 */
export async function runBatchUpscale(
  job: JobContext,
  payload: BatchUpscaylPayload,
  callbacks: BatchCallbacks = {},
): Promise<string> {
  // decodePath("") normalises to ".", which would silently write into the
  // process working directory. Fail loudly instead so the user picks a folder.
  if (!payload.outputPath?.trim()) {
    throw new Error(
      "Please choose an output folder before starting a batch upscale.",
    );
  }
  const input = decodePath(payload.batchFolderPath);
  const outputBase = decodePath(payload.outputPath);
  const { model, saveImageAs, scale } = payload;
  const customWidth = payload.useCustomWidth ? payload.customWidth : "";
  const totalPasses = payload.doubleUpscale ? 2 : 1;
  const singleComic = isComicArchive(input) && fs.statSync(input).isFile();
  const inputDir = singleComic ? path.dirname(input) : input;
  requireFolder(inputDir, "input");
  requireFolder(outputBase, "output");

  const outputRoot = path.join(
    outputBase,
    buildBatchFolderName({
      saveImageAs,
      model,
      scale,
      useCustomWidth: payload.useCustomWidth,
      customWidth,
    }),
  );
  const selectedFiles = payload.files ? new Set(payload.files) : null;
  const folders = singleComic
    ? [{ relative: "", images: [], comics: [path.basename(input)] }]
    : collectBatchFolders(inputDir, {
        recursive: payload.includeSubfolders === true && !selectedFiles,
        excludedDirs: [outputRoot],
      });
  if (selectedFiles) {
    folders.splice(0, folders.length, {
      relative: "",
      images: (folders.find(({ relative }) => relative === "")?.images ?? []).filter(
        (name) => selectedFiles.has(name),
      ),
      comics: [],
    });
  }

  assertSeparateFolders(inputDir, outputRoot, folders);

  const pageCounts = new Map<string, number>();
  let total = 0;
  for (const { relative, images, comics } of folders) {
    total += images.length;
    for (const comic of comics) {
      job.throwIfStopped();
      const file = path.join(inputDir, relative, comic);
      let pages = 0;
      try {
        pages = await countComicPages(file);
      } catch (error: any) {
        const message = `Could not read ${comic}: ${error?.message ?? error}`;
        if (singleComic) throw new Error(message);
        callbacks.onWarning?.(message);
      }
      pageCounts.set(file, pages);
      total += pages;
    }
  }
  if (total === 0) {
    throw new Error(
      `No PNG, JPG or WebP images were found in: ${input}` +
        (singleComic || payload.includeSubfolders
          ? ""
          : ". Turn on subfolders if the images are inside other folders."),
    );
  }

  const resolvedModels =
    model in MODELS ? modelsPath : (savedCustomModelsPath ?? modelsPath);
  let tileSize = payload.tileSize;
  let finishedImages = 0;
  let faceRestoreAvailable = payload.faceRestore === true;

  const reportProgress = (pass: number, count: number, completed: number) => {
    const done = Math.min(completed, count);
    callbacks.onProgress?.({
      pass,
      totalPasses,
      completed: Math.min(finishedImages + done, total),
      total,
      fraction: Math.min(
        1,
        (finishedImages + ((pass - 1) * count + done) / totalPasses) / total,
      ),
    });
  };

  /** Upscale all images directly inside `sourceDir` into `targetDir`. */
  const upscaleFolder = async (
    sourceDir: string,
    images: readonly string[],
    targetDir: string,
  ): Promise<BatchOutput[]> => {
    fs.mkdirSync(targetDir, { recursive: true });
    const before = snapshotFolder(targetDir);
    const threads =
      payload.threads?.trim() ||
      getThreadCount({
        totalImages: images.length,
        cpuCount: os.cpus().length,
      });
    const temporaryDirs: string[] = [];
    const temporaryDir = () => {
      const dir = createIntermediateDir(outputBase);
      temporaryDirs.push(dir);
      return dir;
    };
    try {
      const preparedDir = await prepareFolderEdges(
        sourceDir,
        images,
        saveImageAs,
        temporaryDir(),
        () => job.throwIfStopped(),
        selectedFiles !== null,
      );
      const firstPassDir = totalPasses > 1 ? temporaryDir() : targetDir;
      for (let pass = 1; pass <= totalPasses; pass += 1) {
        await runWithTileRetry(
          job,
          tileSize,
          async (currentTileSize) => {
            // Later passes and folders continue with the size that worked.
            tileSize = currentTileSize;
            let completed = 0;
            reportProgress(pass, images.length, 0);
            // As for single images, the width applies to the last pass only.
            // Without it the earlier pass runs at the scale of the model.
            const earlier = pass < totalPasses && customWidth !== "";
            await runUpscayl({
              job,
              label: path.basename(sourceDir),
              args: getBatchArguments({
                inputDir: pass === 1 ? preparedDir : firstPassDir,
                outputDir: pass === totalPasses ? targetDir : firstPassDir,
                modelsPath: resolvedModels,
                model,
                gpuId: payload.gpuId,
                saveImageAs,
                scale: earlier ? getModelScale(model) : scale,
                customWidth: earlier ? "" : customWidth,
                compression: payload.compression,
                tileSize: currentTileSize,
                ttaMode: payload.ttaMode,
                threads,
              }),
              onText: (text) => {
                callbacks.onText?.(text);
                const finished = countOccurrences(text, "Successful");
                if (finished === 0) return;
                completed += finished;
                reportProgress(pass, images.length, completed);
              },
            });
          },
          (smallerTileSize) =>
            callbacks.onWarning?.(
              `The GPU ran out of memory (vkAllocateMemory failed). Retrying batch pass ${pass}/${totalPasses} with a smaller tile size (${smallerTileSize}px)...`,
            ),
        );
      }
    } finally {
      temporaryDirs.forEach(removeIntermediateDir);
    }
    return listNewBatchOutputs(images, targetDir, saveImageAs, before);
  };

  const finishOutputs = async (
    sourceDir: string,
    targetDir: string,
    outputs: BatchOutput[],
  ) => {
    for (const { output } of outputs) {
      if (!faceRestoreAvailable) break;
      job.throwIfStopped();
      const result = await runFaceRestore(
        job,
        path.join(targetDir, output),
        payload.faceRestoreStrength,
      );
      if (!result.applied && result.warning) {
        // The reason is the same for every image, so say it once.
        faceRestoreAvailable = false;
        callbacks.onWarning?.(result.warning);
      }
    }
    // In small groups: thousands of open files at once would fail.
    for (let i = 0; i < outputs.length; i += METADATA_CONCURRENCY) {
      job.throwIfStopped();
      await Promise.all(
        outputs
          .slice(i, i + METADATA_CONCURRENCY)
          .map(async ({ input: original, output }) => {
            try {
              await transferMetadata(
                path.join(sourceDir, original),
                path.join(targetDir, output),
                payload.copyMetadata,
              );
            } catch (error) {
              logit("❌ Error copying metadata: ", error);
              callbacks.onMetadataError?.(String(error));
            }
          }),
      );
    }
  };

  const upscaleComic = async (file: string, target: string) => {
    const pagesDir = createIntermediateDir(outputBase);
    const upscaledDir = createIntermediateDir(outputBase);
    try {
      const pages = await extractComicPages(file, pagesDir, () =>
        job.throwIfStopped(),
      );
      const numbered = Array.from(pages.values());
      const outputs = await upscaleFolder(pagesDir, numbered, upscaledDir);
      await finishOutputs(pagesDir, upscaledDir, outputs);
      const outputOf = new Map(
        mapBatchOutputs(numbered, saveImageAs).map((o) => [o.input, o.output]),
      );
      const upscaled = new Map<string, string>();
      pages.forEach((page, name) => {
        const result = path.join(upscaledDir, outputOf.get(page)!);
        if (!fs.existsSync(result)) {
          throw new Error(`A page could not be upscaled: ${name}`);
        }
        upscaled.set(name, result);
      });
      job.throwIfStopped();
      fs.mkdirSync(path.dirname(target), { recursive: true });
      await writeUpscaledComic({
        source: file,
        target,
        upscaled,
        format: saveImageAs,
      });
    } finally {
      removeIntermediateDir(pagesDir);
      removeIntermediateDir(upscaledDir);
    }
  };

  let succeeded = false;
  let lastError: Error | null = null;
  for (const { relative, images, comics } of folders) {
    const sourceDir = path.join(inputDir, relative);
    const targetDir = path.join(outputRoot, relative);
    if (images.length > 0) {
      const outputs = await upscaleFolder(sourceDir, images, targetDir);
      await finishOutputs(sourceDir, targetDir, outputs);
      finishedImages += images.length;
      succeeded = true;
    }
    for (const comic of comics) {
      const file = path.join(sourceDir, comic);
      const pageCount = pageCounts.get(file) ?? 0;
      if (pageCount === 0) continue;
      try {
        await upscaleComic(file, path.join(targetDir, comic));
        succeeded = true;
      } catch (error: any) {
        // One damaged book must not end a batch of many.
        if (job.stopped || singleComic) throw error;
        lastError = new Error(`${comic}: ${error?.message ?? error}`);
        callbacks.onWarning?.(lastError.message);
      }
      finishedImages += pageCount;
    }
  }
  job.throwIfStopped();
  if (!succeeded && lastError) throw lastError;
  return outputRoot;
}
