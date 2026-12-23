import { app } from "electron";
import fs from "fs";
import path from "path";
import { VideoSessionManifest } from "../../common/types/types";
import logit from "../utils/logit";

const MANIFEST_FILENAME = "manifest.json";
/** The form of the ids the app creates. */
const SESSION_ID = /^vid_(\d+)_[0-9a-f]+$/;

export function getVideoSessionsRoot(): string {
  const dir = path.join(app.getPath("userData"), "video-sessions");
  if (!fs.existsSync(dir)) {
    fs.mkdirSync(dir, { recursive: true });
  }
  return dir;
}

export function getVideoSessionDir(sessionId: string): string {
  // Anything else, such as "" or "..", could name the root of all sessions,
  // which discarding would delete as a whole.
  if (!SESSION_ID.test(sessionId)) {
    throw new Error(`Invalid video session id: ${sessionId}`);
  }
  return path.join(getVideoSessionsRoot(), sessionId);
}

const heldSessions = new Map<string, Promise<void>>();

/**
 * Wait until nobody works in the session folder, then reserve it.
 * Resuming right after a stop would otherwise share the folder with the old
 * run while that run is still deleting its temporary chunks.
 */
export async function holdVideoSession(sessionId: string): Promise<() => void> {
  while (heldSessions.has(sessionId)) {
    await heldSessions.get(sessionId);
  }
  let resolveHold: () => void = () => {};
  heldSessions.set(
    sessionId,
    new Promise<void>((resolve) => {
      resolveHold = resolve;
    }),
  );
  return () => {
    heldSessions.delete(sessionId);
    resolveHold();
  };
}

const ORPHAN_MAX_AGE_MS = 24 * 60 * 60 * 1000;

/**
 * Delete session folders without a manifest. They were left behind when a run
 * ended while extracting frames, cannot be resumed and are never listed.
 */
export function removeOrphanedVideoSessions(now = Date.now()): void {
  try {
    const root = getVideoSessionsRoot();
    for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
      const createdAt = Number(entry.name.match(SESSION_ID)?.[1]);
      if (!entry.isDirectory() || !createdAt) continue;
      if (now - createdAt < ORPHAN_MAX_AGE_MS) continue;
      if (fs.existsSync(path.join(root, entry.name, MANIFEST_FILENAME))) continue;
      discardVideoSession(entry.name);
    }
  } catch (error) {
    logit("⚠️ Failed to clean up old video sessions:", error);
  }
}

export function saveVideoSessionManifest(manifest: VideoSessionManifest): void {
  const dir = getVideoSessionDir(manifest.sessionId);
  fs.mkdirSync(dir, { recursive: true });
  const target = path.join(dir, MANIFEST_FILENAME);
  const tmp = `${target}.tmp`;
  fs.writeFileSync(tmp, JSON.stringify(manifest, null, 2), "utf8");
  fs.renameSync(tmp, target);
}

/** A damaged or edited manifest must not be resumed. */
const isValidManifest = (value: any, sessionId: string): boolean => {
  if (!value || typeof value !== "object" || value.sessionId !== sessionId) {
    return false;
  }
  const texts = [
    "inputVideo",
    "outputBasePath",
    "outputFile",
    "model",
    "scale",
    "customWidth",
    "gpuId",
  ];
  const isCount = (n: unknown) => Number.isInteger(n) && (n as number) > 0;
  return (
    texts.every((key) => typeof value[key] === "string") &&
    // Ends up in FFmpeg filters.
    typeof value.fpsRational === "string" &&
    /^\d+(\.\d+)?(\/\d+)?$/.test(value.fpsRational) &&
    Number.isFinite(value.fps) &&
    Number.isFinite(value.duration) &&
    ["jpg", "png"].includes(value.intermediateFormat) &&
    [undefined, 1, 2, 4].includes(value.frameInterpolation) &&
    isCount(value.totalFrames) &&
    isCount(value.chunkSize) &&
    value.totalChunks === Math.ceil(value.totalFrames / value.chunkSize) &&
    Array.isArray(value.completedChunks) &&
    value.completedChunks.every(
      (index: unknown) => isCount(index) && (index as number) <= value.totalChunks,
    )
  );
};

export function loadVideoSessionManifest(
  sessionId: string,
): VideoSessionManifest | null {
  try {
    const manifestPath = path.join(
      getVideoSessionDir(sessionId),
      MANIFEST_FILENAME,
    );
    if (!fs.existsSync(manifestPath)) return null;
    const raw = fs.readFileSync(manifestPath, "utf8");
    const manifest = JSON.parse(raw);
    if (!isValidManifest(manifest, sessionId)) {
      logit("⚠️ Ignoring invalid video session manifest:", sessionId);
      return null;
    }
    return manifest as VideoSessionManifest;
  } catch (error) {
    logit("⚠️ Failed to read video session manifest:", sessionId, error);
    return null;
  }
}

export function listVideoSessions(): VideoSessionManifest[] {
  const root = getVideoSessionsRoot();
  const sessions: VideoSessionManifest[] = [];
  try {
    const entries = fs.readdirSync(root, { withFileTypes: true });
    for (const entry of entries) {
      if (!entry.isDirectory() || !SESSION_ID.test(entry.name)) continue;
      const manifest = loadVideoSessionManifest(entry.name);
      if (manifest && fs.existsSync(manifest.inputVideo)) {
        sessions.push(manifest);
      }
    }
  } catch (error) {
    logit("⚠️ Failed to list video sessions:", error);
  }
  return sessions.sort((a, b) => b.updatedAt - a.updatedAt);
}

export function discardVideoSession(sessionId: string): boolean {
  try {
    const dir = getVideoSessionDir(sessionId);
    if (fs.existsSync(dir)) {
      fs.rmSync(dir, { recursive: true, force: true });
      logit("🧹 Discarded video session:", sessionId);
    }
    return true;
  } catch (error) {
    logit("⚠️ Failed to discard video session:", sessionId, error);
    return false;
  }
}

export const handleListVideoSessions = async (): Promise<
  VideoSessionManifest[]
> => listVideoSessions();

export const handleDiscardVideoSession = async (
  _event: any,
  sessionId: string,
): Promise<boolean> => {
  const release = await holdVideoSession(sessionId);
  try {
    return discardVideoSession(sessionId);
  } finally {
    release();
  }
};
