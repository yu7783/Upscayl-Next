import fs from "fs";
import path from "path";
import { shell } from "electron";
import {
  MultiModelTrashPayload,
  MultiModelTrashResult,
} from "../../common/types/types";
import logit from "../utils/logit";

// Paths arrive as they are on disk: "%20" in a name is part of the name.
const normalizeResolved = (p: string): string => {
  const resolved = path.resolve(p);
  return process.platform === "win32" ? resolved.toLowerCase() : resolved;
};

/**
 * Move rejected multi-model outputs to the OS Trash. A file that cannot go
 * there is reported as failed, never deleted for good. Protected paths such as
 * the original source image are left alone.
 */
export async function handleTrashMultiModelFiles(
  _event: unknown,
  payload: MultiModelTrashPayload,
): Promise<MultiModelTrashResult> {
  const protectedSet = new Set(
    (payload?.protectedPaths ?? [])
      .filter((p) => typeof p === "string" && p.trim().length > 0)
      .map(normalizeResolved),
  );

  const trashed: string[] = [];
  const failed: Array<{ path: string; error: string }> = [];

  for (const filePath of payload?.filePaths ?? []) {
    if (!filePath || typeof filePath !== "string") continue;

    if (protectedSet.has(normalizeResolved(filePath))) {
      failed.push({
        path: filePath,
        error: "Protected source file cannot be discarded.",
      });
      continue;
    }

    try {
      const stat = fs.lstatSync(filePath, { throwIfNoEntry: false });
      if (!stat) {
        // Already removed; treat as successfully discarded.
        trashed.push(filePath);
        continue;
      }
      if (!stat.isFile()) throw new Error("Only files can be discarded.");
      await shell.trashItem(path.resolve(filePath));
      trashed.push(filePath);
      logit("🗑️ Moved to Trash: ", filePath);
    } catch (error: any) {
      const message = error?.message ?? "Failed to discard file";
      failed.push({ path: filePath, error: message });
      logit("❌ Could not discard file: ", filePath, message);
    }
  }

  return { trashed, failed };
}
