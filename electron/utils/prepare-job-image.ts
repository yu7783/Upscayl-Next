import fs from "fs";
import os from "os";
import path from "path";
import { registerTempDir, unregisterTempDir } from "./config-variables";
import { JobContext } from "./job-context";
import logit from "./logit";
import { keepsTransparency, writeCleanEdges } from "./transparent-input";

/**
 * The file the upscaler should read for `imagePath`: a copy with cleaner edges
 * for cut-out pictures, otherwise the image itself. The copy lives as long as
 * the job.
 */
export async function prepareJobImage(
  job: JobContext,
  imagePath: string,
  outputFormat: string,
): Promise<string> {
  if (!keepsTransparency(outputFormat) || !/\.(png|webp)$/i.test(imagePath)) {
    return imagePath;
  }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-alpha-"));
  registerTempDir(dir);
  job.onFinish(() => {
    // An upscaler that was just stopped can hold the file a little longer.
    fs.promises
      .rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
      .then(() => unregisterTempDir(dir))
      .catch((error) =>
        logit("⚠️ Could not remove temporary folder: ", error),
      );
  });
  const copy = path.join(dir, "input.png");
  return (await writeCleanEdges(imagePath, copy)) ? copy : imagePath;
}
