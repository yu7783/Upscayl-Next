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
import { mapBatchOutputs } from "../common/batch-output-helpers";
import { MODELS } from "../common/models-list";
import { buildMultiModelOutputPath } from "../common/multi-model-helpers";
import {
  buildVideoEncodeArgs,
  buildVideoExtractArgs,
  buildVideoOutputFilename,
  parseFrameRate,
  parseTimeInput,
  resolveVideoTrimRange,
  scaleRationalFps,
} from "../common/video-upscayl-helpers";

const readPackageVersion = (): string => {
  try {
    const pkgPath = path.resolve(__dirname, "..", "..", "package.json");
    const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
    return pkg.version || "2.0.1";
  } catch {
    return "2.0.1";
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

const runCommand = (bin: string, args: string[]): Promise<void> =>
  new Promise((resolve, reject) => {
    const child = spawn(bin, args, { stdio: ["ignore", "inherit", "inherit"] });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${path.basename(bin)} exited with code ${code}`));
    });
  });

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

  /** Upscale a file or a folder once, or twice with --double. */
  const upscale = async (
    inputPath: string,
    outputPath: string,
    model: string,
    intermediatePath: string,
  ) => {
    const runPass = (from: string, to: string) =>
      runCommand(
        bin,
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

  if (parsed.command === "image") {
    if (!parsed.input || !parsed.output) {
      console.error("Usage: upscayl-next image -i <file> -o <outputDir> [options]");
      return 2;
    }
    const inFile = path.resolve(parsed.input);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const baseName = path.parse(inFile).name;
    const outFile = path.join(
      outDir,
      `${baseName}_upscayl_${parsed.customWidth ? `${parsed.customWidth}px_` : `${parsed.scale}x_`}${parsed.model}.${parsed.format}`,
    );
    if (skipExisting(outFile)) return 0;
    await upscale(inFile, outFile, parsed.model, outFile);
    await restoreFaces?.(outFile);
    console.log(`Saved: ${outFile}`);
    return 0;
  }

  if (parsed.command === "batch") {
    if (!parsed.input || !parsed.output) {
      console.error("Usage: upscayl-next batch -i <inputDir> -o <outputDir> [options]");
      return 2;
    }
    const inDir = path.resolve(parsed.input);
    const outDir = path.resolve(parsed.output);
    fs.mkdirSync(outDir, { recursive: true });
    const images = mapBatchOutputs(
      fs
        .readdirSync(inDir, { withFileTypes: true })
        .filter((entry) => entry.isFile())
        .map((entry) => entry.name),
      parsed.format,
    );
    const pending = images.filter(
      ({ output }) => !skipExisting(path.join(outDir, output)),
    );
    if (images.length > 0 && pending.length === 0) return 0;

    const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-cli-batch-"));
    try {
      // The binary always processes a whole folder. Give it one that holds only
      // the pending images, named after their outputs.
      let source = inDir;
      if (pending.length < images.length) {
        source = path.join(workDir, "in");
        fs.mkdirSync(source);
        for (const { input, output } of pending) {
          fs.copyFileSync(
            path.join(inDir, input),
            path.join(source, path.parse(output).name + path.extname(input)),
          );
        }
      }
      const intermediate = path.join(workDir, "pass1");
      fs.mkdirSync(intermediate);
      await upscale(source, outDir, parsed.model, intermediate);
    } finally {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
    if (restoreFaces) {
      for (const { output } of pending) {
        const file = path.join(outDir, output);
        if (fs.existsSync(file)) await restoreFaces(file);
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
      await upscale(inFile, outFile, modelId, outFile);
      await restoreFaces?.(outFile);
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
    const ffmpeg = process.env.FFMPEG_PATH || "ffmpeg";
    const ffprobe = process.env.FFPROBE_PATH || "ffprobe";
    const probe = spawnSync(
      ffprobe,
      ["-v", "error", "-print_format", "json", "-show_streams", "-show_format", inVideo],
      { encoding: "utf8" },
    );
    if (probe.status !== 0) {
      console.error("Error: ffprobe failed or is not installed on PATH.");
      return 1;
    }
    const probeJson = JSON.parse(probe.stdout);
    const vStream = (probeJson.streams || []).find((s: any) => s.codec_type === "video");
    const hasAudio = (probeJson.streams || []).some((s: any) => s.codec_type === "audio");
    const duration = Number(probeJson.format?.duration || 0);
    const { rational: fpsRational } = parseFrameRate({
      avgFrameRate: vStream?.avg_frame_rate,
      rFrameRate: vStream?.r_frame_rate,
      duration,
    });
    const trimRange = resolveVideoTrimRange({
      startSeconds: parseTimeInput(parsed.start),
      endSeconds: parseTimeInput(parsed.end),
      duration,
    });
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
      await runCommand(
        bin,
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
