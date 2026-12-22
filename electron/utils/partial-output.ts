import fs from "fs";
import logit from "./logit";

const fingerprint = (file: string): string => {
  try {
    const stat = fs.statSync(file);
    return `${stat.mtimeMs}:${stat.size}`;
  } catch {
    return "";
  }
};

/**
 * Remember `file` before a run. The returned function removes it if the run
 * changed it. Otherwise a stopped or failed run would leave a half finished
 * image behind, which the next run reuses because the file already exists.
 */
export function trackPartialOutput(file: string): () => Promise<void> {
  const before = fingerprint(file);
  return async () => {
    const now = fingerprint(file);
    if (!now || now === before) return;
    try {
      // A process that was just killed can hold the file a little longer.
      await fs.promises.rm(file, {
        force: true,
        maxRetries: 10,
        retryDelay: 200,
      });
      logit("🧹 Removed incomplete output: ", file);
    } catch (error) {
      logit("⚠️ Could not remove incomplete output: ", error);
    }
  };
}
