#!/usr/bin/env node
import { spawn, spawnSync } from "child_process";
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
import { collectBatchFolders } from "../electron/utils/batch-folders";
import {
  extractComicPages,
  writeUpscaledComic,
} from "../electron/utils/comic-archive";
import {
  closeMetadataTool,
  transferMetadata,
} from "../electron/utils/copy-metadata";
import { findManagedBinary } from "../electron/utils/ffmpeg-location";
import { upscaleGif } from "../electron/utils/gif-upscale";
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
    return pkg.version || "2.1.0";
  } catch {
    return "2.1.0";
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
  const candidates = [
    process.env.UPSCAYL_BIN || "",
    path.join(resolveRepoRoot(), "resources", plat, "bin", binName),
    process.resourcesPath ? path.join(process.resourcesPath, "bin", binName) : "",
    binName,
  ].filter(Boolean);

  for (const candidate of candidates) {
    if (candidate === binName) {
      const check = spawnSync(candidate, ["-h"], { encoding: "utf8", timeout: 3000 });
      if (check.error === undefined) return candidate;
    } else if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  return null;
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

/** PATH first, then the copy that was installed from inside the app. */
const findFfmpegTool = (tool: "ffmpeg" | "ffprobe"): string => {
  const check = spawnSync(tool, ["-version"], { timeout: 10000 });
  const appData = process.env.APPDATA;
  if (check.status === 0 || !appData) return tool;
  return findManagedBinary(path.join(appData, "Upscayl-Next"), tool) ?? tool;
};

/** Same lookup order as the app: explicit path, bundled venv, then PATH. */
const resolvePython = (): string | null => {
  const venvPython =
    process.platform === "win32"
      ? path.join(".venv", "Scripts", "python.exe")
      : path.join(".venv", "bin", "python");
  const explicit = process.env.UPSCAYL_PYTHON?.trim();
  if (explicit) return explicit;
  const local = path.join(resolveNativeDir(), venvPython);
  if (fs.existsSync(local)) return local;
  const commands =
    process.platform === "win32" ? ["python", "py"] : ["python3", "python"];
  return (
    commands.find(
      (command) => spawnSync(command, ["--version"], { timeout: 10000 }).status === 0,
    ) ?? null
  );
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

/** upscayl-bin can report an error and still exit with code 0. */
const assertCreated = (file: string) => {
  if (!fs.existsSync(file)) {
    throw new Error(`No output file was created: ${file}`);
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
    "-s",
    scale,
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
    const outFile = buildBlendOutputPath({
      outputDir: outDir,
      separator: path.sep,
      baseName: path.parse(imgB).name,
      labelA: path.parse(imgA).name,
      labelB: path.parse(imgB).name,
      alphaPercent: percent,
      saveImageAs: parsed.format,
    });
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
      pipeline = pipeline.png();
    }
    await pipeline.toFile(outFile);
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
    assertCreated(outFile);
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
    const runPass = (from: string, to: string) =>
      runUpscaler(
        bin,
        resolveModelsDir(model),
        model,
        buildBinArgs({
          inputPath: from,
          outputPath: to,
          modelsDir: resolveModelsDir(model),
          model,
          scale: parsed.scale,
          format: parsed.format,
          compression: parsed.compression,
          tileSize: parsed.tileSize,
          gpuId: parsed.gpuId,
          threads: parsed.threads,
          tta: parsed.tta,
          customWidth: parsed.customWidth,
        }),
      );
    if (!parsed.doubleUpscale) {
      await runPass(inputPath, outputPath);
      return;
    }
    await runPass(inputPath, intermediatePath);
    await runPass(intermediatePath, outputPath);
  };

  const upscaleImages = async (
    inDir: string,
    outDir: string,
    images: BatchOutput[],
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
      await upscale(source, outDir, parsed.model, makeDir("pass1"));
    } finally {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
    for (const { input, output } of images) {
      await finishImage(path.join(inDir, input), path.join(outDir, output));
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
      await upscale(useCopy ? copy : inFile, outFile, model, outFile);
    } finally {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
    await finishImage(inFile, outFile);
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
    const outFile = buildMultiModelOutputPath({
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
    if (skipExisting(outFile)) return 0;
    await upscaleImage(inFile, outFile, parsed.model);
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
    for (const { relative, images, comics } of folders) {
      const sourceDir = path.join(inDir, relative);
      const targetDir = path.join(outDir, relative);
      fs.mkdirSync(targetDir, { recursive: true });
      const outputs = mapBatchOutputs(images, parsed.format);
      const pending = outputs.filter(
        ({ output }) => !skipExisting(path.join(targetDir, output)),
      );
      if (pending.length > 0) {
        await upscaleImages(
          sourceDir,
          targetDir,
          pending,
          pending.length === outputs.length,
        );
      }
      for (const comic of comics) {
        const target = path.join(targetDir, comic);
        const source = path.join(sourceDir, comic);
        if (path.resolve(source) === target) {
          throw new Error(
            `The output folder must not be the folder of ${comic}.`,
          );
        }
        if (skipExisting(target)) continue;
        await upscaleComic(source, target);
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
      const outFile = buildMultiModelOutputPath({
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
      if (skipExisting(outFile)) continue;
      await upscaleImage(inFile, outFile, modelId);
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
    const ffmpeg = process.env.FFMPEG_PATH || findFfmpegTool("ffmpeg");
    const ffprobe = process.env.FFPROBE_PATH || findFfmpegTool("ffprobe");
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
        await upscaleGif({
          input: inVideo,
          outputFile: gifFile,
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
      console.log("3/3 Encoding video...");
      await runCommand(
        ffmpeg,
        buildVideoEncodeArgs({
          fpsRational,
          inputVideo: inVideo,
          outputFile: outFile,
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
          interpolatedFrameCount: fs.readdirSync(rawDir).length * parsed.fpsMult,
        }),
      );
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
