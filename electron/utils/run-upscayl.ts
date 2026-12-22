import {
  getFallbackTileSize,
  isVulkanMemoryError,
  VULKAN_MEMORY_ERROR_MESSAGE,
} from "../../common/vulkan-memory";
import { isUpscalerError } from "../../common/upscaler-output";
import { JobContext, STOPPED_ERROR } from "./job-context";
import logit from "./logit";
import { spawnUpscayl } from "./spawn-upscayl";

const VULKAN_OOM_ERROR = "__VULKAN_OOM__";
const MAX_MEMORY_RETRIES = 6;
const STDERR_TAIL_LIMIT = 800;

const lastLines = (stderrTail: string): string =>
  stderrTail
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .slice(-2)
    .join(" | ");

/** Explain why the upscaler ended without printing a recognised error. */
export function describeCrash(code: number | null, stderrTail: string): string {
  const detail = lastLines(stderrTail);
  return `The upscaler exited unexpectedly (exit ${code}).${detail ? ` ${detail}` : ""}`;
}

/**
 * Run upscayl-bin (or the Python worker) once for `job`.
 *
 * Rejects with STOPPED_ERROR when the job was stopped, and with an internal
 * out-of-memory marker that `runWithTileRetry` understands.
 */
export function runUpscayl({
  job,
  args,
  label,
  onPercent,
  onText,
}: {
  job: JobContext;
  args: string[];
  label: string;
  onPercent?: (percent: number) => void;
  onText?: (text: string) => void;
}): Promise<void> {
  return new Promise((resolve, reject) => {
    if (job.stopped) {
      reject(new Error(STOPPED_ERROR));
      return;
    }

    const child = spawnUpscayl(args, logit);
    job.track(child);
    let stderrTail = "";
    let settled = false;

    const fail = (error: Error) => {
      if (settled) return;
      settled = true;
      job.untrack(child);
      child.kill();
      reject(error);
    };

    child.process.stderr.on("data", (data: Buffer) => {
      if (settled) return;
      const text = data.toString();
      stderrTail = (stderrTail + text).slice(-STDERR_TAIL_LIMIT);
      logit(`[${label}]`, text);
      onText?.(text);

      const match = text.match(/(\d+(?:\.\d+)?)%/);
      if (match) onPercent?.(parseFloat(match[1]));

      if (isVulkanMemoryError(stderrTail)) {
        fail(new Error(VULKAN_OOM_ERROR));
      } else if (isUpscalerError(text)) {
        fail(new Error(lastLines(stderrTail) || text.trim()));
      }
    });

    child.process.on("error", (error) => {
      fail(isVulkanMemoryError(String(error)) ? new Error(VULKAN_OOM_ERROR) : error);
    });

    child.process.on("close", (code) => {
      if (settled) return;
      if (job.stopped) {
        fail(new Error(STOPPED_ERROR));
        return;
      }
      if (code !== 0) {
        const detail = lastLines(stderrTail);
        fail(
          new Error(
            `"${label}" failed (exit ${code}).${detail ? ` ${detail}` : ""}`,
          ),
        );
        return;
      }
      settled = true;
      resolve();
    });
  });
}

/** Retry `run` with smaller tiles while the GPU reports out-of-memory errors. */
export async function runWithTileRetry(
  job: JobContext,
  initialTileSize: number,
  run: (tileSize: number) => Promise<void>,
  onRetry?: (tileSize: number) => void,
): Promise<void> {
  let tileSize = initialTileSize;
  let retries = 0;
  while (true) {
    job.throwIfStopped();
    try {
      await run(tileSize);
      return;
    } catch (error: any) {
      if (job.stopped) throw new Error(STOPPED_ERROR);
      if (error?.message !== VULKAN_OOM_ERROR) throw error;
      const fallback = getFallbackTileSize(tileSize);
      if (fallback === null || retries >= MAX_MEMORY_RETRIES) {
        throw new Error(VULKAN_MEMORY_ERROR_MESSAGE);
      }
      retries += 1;
      tileSize = fallback;
      logit(`⚠️ Out of GPU memory. Retrying with tile size ${tileSize}px...`);
      onRetry?.(tileSize);
      // Give the driver a moment to release the failed allocation.
      await new Promise((resolve) => setTimeout(resolve, 750));
    }
  }
}
