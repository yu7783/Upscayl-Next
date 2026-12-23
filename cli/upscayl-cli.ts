#!/usr/bin/env node
import { spawn, spawnSync } from "child_process";
import crypto from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import sharp from "sharp";
import {
  blendRgbaBuffers,
  buildBlendOutputPath,
  clampBlendAlpha,
} from "../common/blend-helpers";
import { formatCliHelp, parseCliArgs } from "../common/cli-parser";
import {
  filterModelCatalog,
  MODEL_CATALOG,
} from "../common/model-catalog";
import { isComicArchive } from "../common/batch-folder-helpers";
import { BatchOutput, mapBatchOutputs } from "../common/batch-output-helpers";
import { resolveModelRuntime } from "../common/model-runtime";
import { MODELS } from "../common/models-list";
import { buildMultiModelOutputPath } from "../common/multi-model-helpers";
import { isGifPath } from "../common/gif-helpers";
import { parseSourceStreams } from "../common/media-streams";
import { isHdrSource, resolveSourceColor } from "../common/video-color";
import {
  assertSeparateFolders,
  collectBatchFolders,
} from "../electron/utils/batch-folders";
import {
  extractComicPages,
  writeUpscaledComic,
} from "../electron/utils/comic-archive";
import {
  closeMetadataTool,
  transferMetadata,
} from "../electron/utils/copy-metadata";
import { findManagedBinary } from "../electron/utils/ffmpeg-location";
import { findExecutable } from "../electron/utils/find-executable";
import { upscaleGif } from "../electron/utils/gif-upscale";
import { resolveOutput } from "../electron/utils/output-index";
import {
  keepsTransparency,
  prepareFolderEdges,
  writeCleanEdges,
} from "../electron/utils/transparent-input";
import {
  buildVideoEncodeArgs,
  buildVideoExtractArgs,
  buildVideoOutputFilename,
  findVideoStream,
  isEmptyTrimRange,
  parseFrameRate,
  parseTimeInput,
  resolveVideoTrimRange,
  scaleRationalFps,
} from "../common/video-upscayl-helpers";

const readPackageVersion = (): string => {
  try {
    const pkgPath = path.resolve(__dirname, "..", "..", "package.json");
    const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
    return pkg.version || "2.1.1";
  } catch {
    return "2.1.1";
  }
};

const resolveRepoRoot = (): string => {
  return path.resolve(__dirname, "..", "..");
};

const resolveBundledModelsDir = (): string => {
  const candidates = [
    path.join(resolveRepoRoot(), "resources", "models"),
    process.resourcesPath ? path.join(process.resourcesPath, "models") : "",
  ].filter(Boolean);
  for (const dir of candidates) {
    if (fs.existsSync(dir)) return dir;
  }
  return candidates[0];
};

const resolveUpscaylBinary = (): string | null => {
  const plat =
    process.platform === "win32"
      ? "win"
      : process.platform === "darwin"
        ? "mac"
        : "linux";
  const binName = process.platform === "win32" ? "upscayl-bin.exe" : "upscayl-bin";
  const explicit = process.env.UPSCAYL_BIN || "";
  const candidates = [
    explicit && fs.existsSync(explicit)
      ? path.resolve(explicit)
      : findExecutable(explicit) || "",
    path.join(resolveRepoRoot(), "resources", plat, "bin", binName),
    process.resourcesPath ? path.join(process.resourcesPath, "bin", binName) : "",
  ].filter(Boolean);

  return (
    candidates.find((candidate) => fs.existsSync(candidate)) ??
    findExecutable(binName)
  );
};

const runCommand = (
  bin: string,
  args: string[],
  env?: NodeJS.ProcessEnv,
): Promise<void> =>
  new Promise((resolve, reject) => {
    const child = spawn(bin, args, {
      stdio: ["ignore", "inherit", "inherit"],
      env: env ?? process.env,
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${path.basename(bin)} exited with code ${code}`));
    });
  });

/** The app's userData folder, which holds its FFmpeg copy and output index. */
const resolveUserDataDir = (): string => {
  const home = os.homedir();
  const base =
    process.platform === "win32"
      ? process.env.APPDATA || path.join(home, "AppData", "Roaming")
      : process.platform === "darwin"
        ? path.join(home, "Library", "Application Support")
        : process.env.XDG_CONFIG_HOME || path.join(home, ".config");
  return path.join(base, "Upscayl-Next");
};

/** A tool named in the environment: a bare name is looked up in PATH. */
const fromEnv = (name: string): string | null => {
  const value = process.env[name]?.trim();
  if (!value) return null;
  if (!/[\\/]/.test(value)) return findExecutable(value);
  return path.resolve(value);
};

/** PATH first, then the copy that was installed from inside the app. */
const findFfmpegTool = (tool: "ffmpeg" | "ffprobe"): string | null => {
  const found = findExecutable(tool);
  if (found && spawnSync(found, ["-version"], { timeout: 10000 }).status === 0) {
    return found;
  }
  return findManagedBinary(resolveUserDataDir(), tool) ?? found;
};

/** Same lookup order as the app: explicit path, venv, then PATH. */
const resolvePython = (): string | null => {
  const venvPython =
    process.platform === "win32"
      ? path.join(".venv", "Scripts", "python.exe")
      : path.join(".venv", "bin", "python");
  const explicit = fromEnv("UPSCAYL_PYTHON");
  if (explicit) return explicit;
  const venvRoots = [resolveNativeDir()];
  if (process.platform === "win32" && process.env.LOCALAPPDATA) {
    venvRoots.push(
      path.join(process.env.LOCALAPPDATA, "Upscayl-Next", "native"),
    );
  }
  for (const root of venvRoots) {
    const local = path.join(root, venvPython);
    if (fs.existsSync(local)) return local;
  }
  const commands =
    process.platform === "win32" ? ["python", "py"] : ["python3", "python"];
  for (const command of commands) {
    const found = findExecutable(command);
    if (found && spawnSync(found, ["--version"], { timeout: 10000 }).status === 0) {
      return found;
    }
  }
  return null;
};

const resolveNativeDir = (): string => {
  const packaged = process.resourcesPath
    ? path.join(process.resourcesPath, "native")
    : "";
  return packaged && fs.existsSync(packaged)
    ? packaged
    : path.join(resolveRepoRoot(), "native");
};

/**
 * Run one upscale with the engine the model needs: upscayl-bin for NCNN models
 * and the Python worker, which takes the same arguments, for everything else.
 */
const runUpscaler = async (
  bin: string,
  modelsDir: string,
  model: string,
  args: string[],
): Promise<void> => {
  const base = path.join(modelsDir, model.replace(/\.(param|bin)$/i, ""));
  const runtime = resolveModelRuntime(model, {
    hasNcnnFiles:
      fs.existsSync(`${base}.param`) && fs.existsSync(`${base}.bin`),
  });
  if (runtime === "ncnn") {
    await runCommand(bin, args);
    return;
  }
  const nativeDir = resolveNativeDir();
  const python = resolvePython();
  if (!python) {
    throw new Error(
      `The model "${model}" needs the AI backend (see native/README.md), but Python was not found.`,
    );
  }
  await runCommand(
    python,
    [path.join(nativeDir, "upscayl_native", "__main__.py"), ...args],
    { ...process.env, PYTHONUNBUFFERED: "1", PYTHONIOENCODING: "utf-8" },
  );
};

/**
 * Results are written here first. A failed run must not leave a file that the
 * next one skips as "already exists", and an old result must not count as new.
 */
const temporaryName = (target: string) =>
  path.join(
    path.dirname(target),
    `.upscayl-tmp-${crypto.randomBytes(4).toString("hex")}${path.extname(target)}`,
  );

const hasContent = (file: string) =>
  fs.existsSync(file) && fs.statSync(file).size > 0;

/** upscayl-bin can report an error and still exit with code 0. */
const assertCreated = (file: string, name = file) => {
  if (!hasContent(file)) {
    throw new Error(`No output file was created: ${name}`);
  }
};

/** False for the half written image of a crashed run. */
const isCompleteImage = async (file: string) => {
  try {
    await sharp(file, { failOn: "truncated" }).stats();
    return true;
  } catch {
    return false;
  }
};

/** Run `write` on a temporary file and move it to `target` if it succeeded. */
const writeThenRename = async (
  target: string,
  write: (temporary: string) => Promise<void>,
) => {
  const temporary = temporaryName(target);
  try {
    await write(temporary);
    assertCreated(temporary, target);
    fs.renameSync(temporary, target);
  } finally {
    fs.rmSync(temporary, { force: true });
  }
};

/** Returns a restore function, or null when GFPGAN is not installed. */
const createFaceRestorer = (
  strengthPercent: number,
): ((file: string) => Promise<void>) | null => {
  const python = resolvePython();
  const script = path.join(resolveNativeDir(), "upscayl_native", "face_restore.py");
  if (!python || !fs.existsSync(script)) return null;
  const check = spawnSync(python, [script, "--check"], {
    encoding: "utf8",
    timeout: 30000,
  });
  try {
    if (!JSON.parse(check.stdout).available) return null;
  } catch {
    return null;
  }
  return async (file) => {
    const { dir, name, ext } = path.parse(file);
    const temp = path.join(dir, `${name}.__facerestore__${ext}`);
    try {
      await runCommand(python, [
        script,
        "--input",
        file,
        "--output",
        temp,
        "--strength",
        (strengthPercent / 100).toFixed(2),
      ]);
      fs.renameSync(temp, file);
    } finally {
      fs.rmSync(temp, { force: true });
    }
  };
};

const buildBinArgs = ({
  inputPath,
  outputPath,
  modelsDir,
  model,
  scale,
  format,
  compression,
  tileSize,
  gpuId,
  threads,
  tta,
  customWidth,
}: {
  inputPath: string;
  outputPath: string;
  modelsDir: string;
  model: string;
  scale: string;
  format: string;
  compression: number;
  tileSize: number;
  gpuId: string;
  threads?: string;
  tta: boolean;
  customWidth?: number;
}): string[] => {
  const args = [
    "-i",
    inputPath,
    "-o",
    outputPath,
    ...(scale ? ["-s", scale] : []),
    "-m",
    modelsDir,
    "-n",
    model,
    "-f",
    format,
    "-c",
    String(compression),
  ];
  if (customWidth && customWidth > 0) {
    args.push("-w", String(customWidth));
  }
  if (tileSize > 0) {
    args.push("-t", String(tileSize));
  }
  if (gpuId.trim()) {
    args.push("-g", gpuId.trim());
  }
  if (threads?.trim()) {
    args.push("-j", threads.trim());
  }
  if (tta) {
    args.push("-x");
  }
  return args;
};

/**
 * `output` is what the upscaler writes. `target` is the final name when that
 * one already holds the result of another source.
 */
type PendingOutput = BatchOutput & { target?: string; record?: () => void };

export async function runCli(argv: string[]): Promise<number> {
  try {
    return await runCommandLine(argv);
  } finally {
    await closeMetadataTool();
  }
}

async function runCommandLine(argv: string[]): Promise<number> {
  const parsed = parseCliArgs(argv);
  const version = readPackageVersion();

  if (parsed.errors.length > 0) {
    for (const err of parsed.errors) {
      console.error(`Error: ${err}`);
    }
    return 2;
  }

  if (parsed.command === "video" || parsed.command === "blend") {
    const unsupported = [
      parsed.faceRestore ? "--face-restore" : "",
      parsed.doubleUpscale ? "--double" : "",
    ].filter(Boolean);
    if (unsupported.length > 0) {
      console.error(
        `Error: ${unsupported.join(" and ")} cannot be used with "${parsed.command}".`,
      );
      return 2;
    }
  }

  const skipExisting = (file: string): boolean => {
    if (parsed.overwrite || !fs.existsSync(file)) return false;
    console.log(`Skipped, already exists (use --overwrite): ${file}`);
    return true;
  };

  if (parsed.command === "help") {
    console.log(formatCliHelp(version));
    return 0;
  }

  if (parsed.command === "version") {
    console.log(`upscayl-next v${version} (Sirius)`);
    return 0;
  }

  if (parsed.command === "models") {
    const query = (parsed.search || "").trim().toLowerCase();
    console.log("Bundled Models:");
    for (const id of Object.keys(MODELS)) {
      if (!query || id.toLowerCase().includes(query)) {
        console.log(`  - ${id}`);
      }
    }
    console.log("\nDownloadable Catalog Models:");
    const filtered = filterModelCatalog(MODEL_CATALOG, { query: parsed.search });
    for (const entry of filtered) {
      console.log(
        `  - ${entry.id} (${entry.engine}, ${entry.scale}x, ~${entry.sizeMB}MB) [${entry.tags.join(", ")}]`,
      );
    }
    return 0;
  }

  if (parsed.command === "blend") {
    if (!parsed.imageA || !parsed.imageB || !parsed.output) {
      console.error("Usage: upscayl-next blend --a <imgA> --b <imgB> -o <outputDir> [--alpha 50]");
      return 2;
    }
    const imgA = path.resolve(parsed.imageA);
    const imgB = path.resolve(parsed.imageB);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const { percent, alpha } = clampBlendAlpha(parsed.alpha);
    const metaB = await sharp(imgB).metadata();
    if (!metaB.width || !metaB.height) {
      console.error("Could not determine dimensions of Image B.");
      return 1;
    }
    const [rawA, rawB] = await Promise.all([
      sharp(imgA)
        .resize(metaB.width, metaB.height, { fit: "fill", kernel: sharp.kernel.lanczos3 })
        .ensureAlpha()
        .raw()
        .toBuffer(),
      sharp(imgB).ensureAlpha().raw().toBuffer(),
    ]);
    const outBuf = blendRgbaBuffers(rawA, rawB, alpha);
    const baseFile = buildBlendOutputPath({
      outputDir: outDir,
      separator: path.sep,
      baseName: path.parse(imgB).name,
      labelA: path.parse(imgA).name,
      labelB: path.parse(imgB).name,
      alphaPercent: percent,
      saveImageAs: parsed.format,
    });
    const output = resolveOutput(
      resolveUserDataDir(),
      baseFile,
      [imgA, imgB],
      parsed.overwrite,
    );
    const outFile = output.file;
    if (skipExisting(outFile)) return 0;
    let pipeline = sharp(Buffer.from(outBuf), {
      raw: { width: metaB.width, height: metaB.height, channels: 4 },
    });
    const quality = Math.max(1, Math.min(100, 100 - parsed.compression));
    if (parsed.format === "jpg") {
      pipeline = pipeline.flatten({ background: "#000000" }).jpeg({ quality });
    } else if (parsed.format === "webp") {
      pipeline = pipeline.webp({ quality });
    } else {
      pipeline = pipeline.png({
        compressionLevel: Math.min(9, Math.round((parsed.compression / 100) * 9)),
      });
    }
    await writeThenRename(outFile, async (temporary) => {
      await pipeline.toFile(temporary);
      // Like the app: keep the EXIF orientation of the photo.
      await transferMetadata(imgB, temporary, false);
    });
    output.record();
    console.log(`Blended image saved: ${outFile}`);
    return 0;
  }

  const bin = resolveUpscaylBinary();
  if (!bin) {
    console.error(
      "Error: upscayl-bin executable not found. Set UPSCAYL_BIN or run from an Upscayl-Next installation.",
    );
    return 1;
  }

  const resolveModelsDir = (modelId: string) =>
    modelId in MODELS
      ? resolveBundledModelsDir()
      : parsed.customModelsDir || resolveBundledModelsDir();

  const restoreFaces = parsed.faceRestore
    ? createFaceRestorer(parsed.faceStrength)
    : undefined;
  if (restoreFaces === null) {
    console.error(
      "Error: --face-restore needs GFPGAN. Run `npm run native:setup` first (see native/README.md).",
    );
    return 1;
  }

  const finishImage = async (original: string, outFile: string) => {
    await restoreFaces?.(outFile);
    await transferMetadata(original, outFile, false);
  };

  /** Upscale a file or a folder once, or twice with --double. */
  const upscale = async (
    inputPath: string,
    outputPath: string,
    model: string,
    intermediatePath: string,
  ) => {
    // As in the app, --width applies to the last pass only. Otherwise the
    // second pass would shrink an already resized image again.
    const runPass = (from: string, to: string, last = true) =>
      runUpscaler(
        bin,
        resolveModelsDir(model),
        model,
        buildBinArgs({
          inputPath: from,
          outputPath: to,
          modelsDir: resolveModelsDir(model),
          model,
          scale: !last && parsed.customWidth ? "" : parsed.scale,
          format: parsed.format,
          compression: parsed.compression,
          tileSize: parsed.tileSize,
          gpuId: parsed.gpuId,
          threads: parsed.threads,
          tta: parsed.tta,
          customWidth: last ? parsed.customWidth : undefined,
        }),
      );
    if (!parsed.doubleUpscale) {
      await runPass(inputPath, outputPath);
      return;
    }
    await runPass(inputPath, intermediatePath, false);
    await runPass(intermediatePath, outputPath);
  };

  const upscaleImages = async (
    inDir: string,
    outDir: string,
    images: PendingOutput[],
    wholeFolder: boolean,
  ) => {
    const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-cli-batch-"));
    const makeDir = (name: string) => {
      const dir = path.join(workDir, name);
      fs.mkdirSync(dir);
      return dir;
    };
    try {
      // The binary always processes a whole folder. Give it one that holds only
      // the pending images, named after their outputs.
      let source = inDir;
      let names = images.map(({ input }) => input);
      if (!wholeFolder) {
        source = makeDir("in");
        names = images.map(({ input, output }) => {
          const name = path.parse(output).name + path.extname(input);
          fs.copyFileSync(path.join(inDir, input), path.join(source, name));
          return name;
        });
      }
      source = await prepareFolderEdges(
        source,
        names,
        parsed.format,
        makeDir("edges"),
      );
      await writeBatch(source, inDir, outDir, images, makeDir("pass1"));
    } finally {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
  };

  /**
   * Upscale `source` into a temporary folder of `outDir` and move the results
   * that are complete into place.
   */
  const writeBatch = async (
    source: string,
    inDir: string,
    outDir: string,
    images: PendingOutput[],
    passDir: string,
  ) => {
    // Folders of this name are never collected as input.
    const tempRoot = path.join(outDir, ".upscayl-tmp");
    fs.mkdirSync(tempRoot, { recursive: true });
    const stage = fs.mkdtempSync(path.join(tempRoot, "cli-"));
    try {
      let failure: unknown;
      try {
        await upscale(source, stage, parsed.model, passDir);
      } catch (error) {
        failure = error;
      }
      const missing: string[] = [];
      for (const { input, output, target, record } of images) {
        const result = path.join(stage, output);
        if (!hasContent(result)) {
          missing.push(input);
          continue;
        }
        // After a crash, keep only what was written completely.
        if (failure && !(await isCompleteImage(result))) continue;
        await finishImage(path.join(inDir, input), result);
        fs.renameSync(result, path.join(outDir, target ?? output));
        record?.();
      }
      if (failure) throw failure;
      if (missing.length > 0) {
        throw new Error(`No output file was created for: ${missing.join(", ")}`);
      }
    } finally {
      fs.rmSync(stage, { recursive: true, force: true });
      try {
        fs.rmdirSync(tempRoot);
      } catch {
        // Another run still uses it.
      }
    }
  };

  const upscaleComic = async (file: string, target: string) => {
    const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-cli-cbz-"));
    try {
      const pagesDir = path.join(workDir, "pages");
      const upscaledDir = path.join(workDir, "upscaled");
      fs.mkdirSync(pagesDir);
      fs.mkdirSync(upscaledDir);
      const pages = await extractComicPages(file, pagesDir);
      if (pages.size === 0) {
        throw new Error(`No PNG, JPG or WebP pages were found in: ${file}`);
      }
      const outputs = mapBatchOutputs(
        Array.from(pages.values()),
        parsed.format,
      );
      await upscaleImages(pagesDir, upscaledDir, outputs, true);
      const outputOf = new Map(outputs.map((o) => [o.input, o.output]));
      const upscaled = new Map<string, string>();
      pages.forEach((page, name) =>
        upscaled.set(name, path.join(upscaledDir, outputOf.get(page)!)),
      );
      await writeUpscaledComic({
        source: file,
        target,
        upscaled,
        format: parsed.format,
      });
    } finally {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
  };

  /** Single images: hidden colours of cut-out pictures must not stain edges. */
  const upscaleImage = async (inFile: string, outFile: string, model: string) => {
    const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-cli-img-"));
    try {
      const copy = path.join(workDir, "input.png");
      const useCopy =
        keepsTransparency(parsed.format) && (await writeCleanEdges(inFile, copy));
      await writeThenRename(outFile, async (temporary) => {
        await upscale(
          useCopy ? copy : inFile,
          temporary,
          model,
          path.join(workDir, `pass1.${parsed.format}`),
        );
        assertCreated(temporary, outFile);
        await finishImage(inFile, temporary);
      });
    } finally {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
  };

  if (parsed.command === "image") {
    if (!parsed.input || !parsed.output) {
      console.error("Usage: upscayl-next image -i <file> -o <outputDir> [options]");
      return 2;
    }
    const inFile = path.resolve(parsed.input);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const baseName = path.parse(inFile).name;
    const baseFile = buildMultiModelOutputPath({
      outputDir: outDir,
      separator: path.sep,
      fileName: baseName,
      model: parsed.model,
      scale: parsed.scale,
      useCustomWidth: Boolean(parsed.customWidth),
      customWidth: parsed.customWidth ? String(parsed.customWidth) : "",
      saveImageAs: parsed.format,
      doubleUpscale: parsed.doubleUpscale,
    });
    const output = resolveOutput(
      resolveUserDataDir(),
      baseFile,
      inFile,
      parsed.overwrite,
    );
    const outFile = output.file;
    if (skipExisting(outFile)) return 0;
    await upscaleImage(inFile, outFile, parsed.model);
    output.record();
    console.log(`Saved: ${outFile}`);
    return 0;
  }

  if (parsed.command === "batch") {
    if (!parsed.input || !parsed.output) {
      console.error("Usage: upscayl-next batch -i <inputDir|comic.cbz> -o <outputDir> [options]");
      return 2;
    }
    const input = path.resolve(parsed.input);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const singleComic = isComicArchive(input) && fs.statSync(input).isFile();
    const inDir = singleComic ? path.dirname(input) : input;
    const folders = singleComic
      ? [{ relative: "", images: [], comics: [path.basename(input)] }]
      : collectBatchFolders(inDir, {
          recursive: parsed.recursive,
          excludedDirs: [outDir],
        });
    if (folders.length === 0) {
      throw new Error(`No PNG, JPG, WebP or CBZ files were found in: ${input}`);
    }
    assertSeparateFolders(inDir, outDir, folders);
    for (const { relative, images, comics } of folders) {
      const sourceDir = path.join(inDir, relative);
      const targetDir = path.join(outDir, relative);
      fs.mkdirSync(targetDir, { recursive: true });
      const outputs = mapBatchOutputs(images, parsed.format);
      // Another input folder may have left results of the same names here.
      const names = new Set(outputs.map(({ output }) => output.toLowerCase()));
      const pending: PendingOutput[] = [];
      for (const { input, output } of outputs) {
        const result = resolveOutput(
          resolveUserDataDir(),
          path.join(targetDir, output),
          path.join(sourceDir, input),
          parsed.overwrite,
          {
            isTaken: (file) => {
              const name = path.basename(file).toLowerCase();
              return names.has(name);
            },
          },
        );
        if (skipExisting(result.file)) continue;
        const target = path.basename(result.file);
        names.add(target.toLowerCase());
        pending.push({ input, output, target, record: result.record });
      }
      if (pending.length > 0) {
        await upscaleImages(
          sourceDir,
          targetDir,
          pending,
          pending.length === outputs.length,
        );
      }
      for (const comic of comics) {
        const source = path.join(sourceDir, comic);
        const result = resolveOutput(
          resolveUserDataDir(),
          path.join(targetDir, comic),
          source,
          parsed.overwrite,
          // "name (1).cbz" may be another book of this folder.
          { isTaken: (file) => comics.includes(path.basename(file)) },
        );
        const target = result.file;
        if (skipExisting(target)) continue;
        await upscaleComic(source, target);
        result.record();
        console.log(`Saved: ${target}`);
      }
    }
    console.log(`Batch upscaled into: ${outDir}`);
    return 0;
  }

  if (parsed.command === "compare") {
    if (!parsed.input || !parsed.output || parsed.models.length < 2) {
      console.error(
        "Usage: upscayl-next compare -i <file> -o <outputDir> --models m1,m2,...",
      );
      return 2;
    }
    const inFile = path.resolve(parsed.input);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const baseName = path.parse(inFile).name;
    for (const modelId of parsed.models) {
      const baseFile = buildMultiModelOutputPath({
        outputDir: outDir,
        separator: path.sep,
        fileName: baseName,
        model: modelId,
        scale: parsed.scale,
        useCustomWidth: Boolean(parsed.customWidth),
        customWidth: parsed.customWidth ? String(parsed.customWidth) : "",
        saveImageAs: parsed.format,
        doubleUpscale: parsed.doubleUpscale,
      });
      console.log(`Running model: ${modelId}...`);
      const output = resolveOutput(
        resolveUserDataDir(),
        baseFile,
        inFile,
        parsed.overwrite,
      );
      const outFile = output.file;
      if (skipExisting(outFile)) continue;
      await upscaleImage(inFile, outFile, modelId);
      output.record();
      console.log(`  -> ${outFile}`);
    }
    return 0;
  }

  if (parsed.command === "video") {
    if (!parsed.input || !parsed.output) {
      console.error("Usage: upscayl-next video -i <video> -o <outputDir> [options]");
      return 2;
    }
    const inVideo = path.resolve(parsed.input);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const ffmpeg = fromEnv("FFMPEG_PATH") || findFfmpegTool("ffmpeg");
    const ffprobe = fromEnv("FFPROBE_PATH") || findFfmpegTool("ffprobe");
    if (!ffmpeg || !ffprobe) {
      console.error("Error: FFmpeg (ffmpeg and ffprobe) is not installed.");
      return 1;
    }
    const probe = spawnSync(
      ffprobe,
      ["-v", "error", "-print_format", "json", "-show_streams", "-show_format", inVideo],
      { encoding: "utf8" },
    );
    if (probe.status !== 0) {
      console.error("Error: ffprobe failed or is not installed.");
      return 1;
    }
    const probeJson = JSON.parse(probe.stdout);
    const vStream = findVideoStream(probeJson.streams || []);
    if (!vStream) {
      console.error(`Error: no video found in ${inVideo}`);
      return 1;
    }
    const hasAudio = (probeJson.streams || []).some((s: any) => s.codec_type === "audio");
    const duration = Number(probeJson.format?.duration || 0);
    const { rational: fpsRational } = parseFrameRate({
      avgFrameRate: vStream?.avg_frame_rate,
      rFrameRate: vStream?.r_frame_rate,
      duration,
    });
    if (
      isEmptyTrimRange({
        startSeconds: parseTimeInput(parsed.start),
        endSeconds: parseTimeInput(parsed.end),
        duration,
      })
    ) {
      console.error(
        "Error: the time range is empty. --start must be before --end and within the video.",
      );
      return 2;
    }
    const trimRange = resolveVideoTrimRange({
      startSeconds: parseTimeInput(parsed.start),
      endSeconds: parseTimeInput(parsed.end),
      duration,
    });
    if (isGifPath(inVideo) && !parsed.container) {
      const size = parsed.customWidth
        ? `${parsed.customWidth}px`
        : `${parsed.scale}x`;
      const gifFile = path.join(
        outDir,
        `${path.parse(inVideo).name}_upscayl_${parsed.model}_${size}.gif`,
      );
      if (skipExisting(gifFile)) return 0;
      const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-cli-gif-"));
      try {
        await writeThenRename(gifFile, async (temporary) => {
        await upscaleGif({
          input: inVideo,
          outputFile: temporary,
          workDir,
          ffprobe,
          trim: trimRange,
          runFfmpeg: (args) => runCommand(ffmpeg, args),
          upscaleFolder: (inputPath, outputPath) =>
            runUpscaler(
              bin,
              resolveModelsDir(parsed.model),
              parsed.model,
              buildBinArgs({
                inputPath,
                outputPath,
                modelsDir: resolveModelsDir(parsed.model),
                model: parsed.model,
                scale: parsed.scale,
                format: "png",
                compression: 0,
                tileSize: parsed.tileSize,
                gpuId: parsed.gpuId,
                threads: parsed.threads,
                tta: parsed.tta,
                customWidth: parsed.customWidth,
              }),
            ),
        });
        });
      } finally {
        fs.rmSync(workDir, { recursive: true, force: true });
      }
      console.log(`GIF saved: ${gifFile}`);
      return 0;
    }
    const outFile = path.join(
      outDir,
      buildVideoOutputFilename({
        inputName: path.parse(inVideo).name,
        model: parsed.model,
        scale: parsed.scale,
        useCustomWidth: Boolean(parsed.customWidth),
        customWidth: parsed.customWidth ? String(parsed.customWidth) : "",
        codec: parsed.codec,
        container: parsed.container,
        trimRange,
        interpolationFactor: parsed.fpsMult,
      }),
    );
    if (skipExisting(outFile)) return 0;
    const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-cli-vid-"));
    try {
      const rawDir = path.join(tempDir, "raw");
      const upDir = path.join(tempDir, "up");
      fs.mkdirSync(rawDir, { recursive: true });
      fs.mkdirSync(upDir, { recursive: true });
      // Convert the colours of the source explicitly, as the app does.
      const sourceColor = resolveSourceColor(vStream);
      let toneMap = false;
      if (isHdrSource(sourceColor)) {
        const listed = spawnSync(ffmpeg, ["-hide_banner", "-filters"], {
          encoding: "utf8",
          timeout: 10000,
        });
        toneMap = [" zscale ", " tonemap "].every((name) =>
          listed.stdout?.includes(name),
        );
        if (!toneMap) {
          console.warn(
            "Warning: this FFmpeg build cannot tone-map HDR video. Colours may look washed out.",
          );
        }
      }
      console.log("1/3 Extracting frames...");
      await runCommand(
        ffmpeg,
        buildVideoExtractArgs({
          inputVideo: inVideo,
          outputPattern: path.join(rawDir, "frame_%08d.jpg"),
          fpsRational,
          intermediateFormat: "jpg",
          trimStartSeconds: trimRange?.start ?? null,
          trimDurationSeconds: trimRange?.duration ?? null,
          sourceColor,
          toneMap,
        }),
      );
      console.log("2/3 Upscaling frames...");
      await runUpscaler(
        bin,
        resolveModelsDir(parsed.model),
        parsed.model,
        buildBinArgs({
          inputPath: rawDir,
          outputPath: upDir,
          modelsDir: resolveModelsDir(parsed.model),
          model: parsed.model,
          scale: parsed.scale,
          format: "jpg",
          compression: 0,
          tileSize: parsed.tileSize,
          gpuId: parsed.gpuId,
          threads: parsed.threads,
          tta: parsed.tta,
          customWidth: parsed.customWidth,
        }),
      );
      // FFmpeg would silently encode a shorter or stuttering video.
      const frames = fs.readdirSync(rawDir).filter((n) => n.endsWith(".jpg"));
      const lost = frames.filter((name) => !hasContent(path.join(upDir, name)));
      if (frames.length === 0 || lost.length > 0) {
        throw new Error(
          frames.length === 0
            ? "No frames could be extracted from the video."
            : `${lost.length} of ${frames.length} frames were not upscaled.`,
        );
      }
      console.log("3/3 Encoding video...");
      await writeThenRename(outFile, (temporary) => runCommand(
        ffmpeg,
        buildVideoEncodeArgs({
          fpsRational,
          inputVideo: inVideo,
          outputFile: temporary,
          codec: parsed.codec,
          container: parsed.container,
          quality: parsed.quality,
          keepAudio: parsed.keepAudio,
          hasAudio,
          sourceStreams: parseSourceStreams(probeJson.streams || []),
          usePipe: false,
          framesPattern: path.join(upDir, "frame_%08d.jpg"),
          intermediateFormat: "jpg",
          trimStartSeconds: trimRange?.start ?? null,
          trimDurationSeconds: trimRange?.duration ?? null,
          ffmpegInterpolateFps:
            parsed.fpsMult > 1 ? scaleRationalFps(fpsRational, parsed.fpsMult) : null,
          interpolatedFrameCount: frames.length * parsed.fpsMult,
        }),
      ));
      console.log(`Video saved: ${outFile}`);
      return 0;
    } finally {
      fs.rmSync(tempDir, { recursive: true, force: true });
    }
  }

  console.log(formatCliHelp(version));
  return 0;
}

if (require.main === module) {
  runCli(process.argv.slice(2))
    .then((code) => process.exit(code))
    .catch((err) => {
      console.error(err?.message ?? err);
      process.exit(1);
    });
}
