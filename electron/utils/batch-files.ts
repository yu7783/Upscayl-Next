import fs from "fs";
import os from "os";
import path from "path";
import {
  BatchOutput,
  mapBatchOutputs,
} from "../../common/batch-output-helpers";
import { registerTempDir, unregisterTempDir } from "./config-variables";
import logit from "./logit";

const listFiles = (dir: string): string[] =>
  fs
    .readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => entry.name);

/** Modification times before a run, to recognise the files the run wrote. */
export function snapshotFolder(dir: string): Map<string, number> {
  return new Map(
    listFiles(dir).map((name) => [
      name,
      fs.statSync(path.join(dir, name)).mtimeMs,
    ]),
  );
}

/**
 * Input/output pairs of `inputNames` written since `before`. Results of earlier runs in the
 * same folder are left out so post-processing is never applied to them twice.
 */
export function listNewBatchOutputs(
  inputNames: readonly string[],
  outputDir: string,
  format: string,
  before: Map<string, number>,
): BatchOutput[] {
  const after = snapshotFolder(outputDir);
  return mapBatchOutputs(inputNames, format).filter(
    ({ output }) =>
      after.has(output) && after.get(output) !== before.get(output),
  );
}

/**
 * Folder for the first pass of a double upscale. Preferably on the output
 * volume, so intermediate images are not copied between drives.
 */
export function createIntermediateDir(outputBasePath: string): string {
  let dir: string;
  try {
    const base = path.join(outputBasePath, ".upscayl-tmp");
    fs.mkdirSync(base, { recursive: true });
    dir = fs.mkdtempSync(path.join(base, "batch-double-"));
  } catch {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-batch-double-"));
  }
  registerTempDir(dir);
  logit("🗂 Using temporary folder for double pass: ", dir);
  return dir;
}

export function removeIntermediateDir(dir: string): void {
  if (!dir) return;
  try {
    fs.rmSync(dir, { recursive: true, force: true });
    unregisterTempDir(dir);
    const parent = path.dirname(dir);
    if (path.basename(parent) === ".upscayl-tmp") fs.rmdirSync(parent);
  } catch (error) {
    // The parent is kept while another job still uses it.
    logit("⚠️ Could not remove temporary folder: ", error);
  }
}
