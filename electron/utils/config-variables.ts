/**
 * This file contains all the global local storage variables that need to be accessed on startup or during the app lifecycle. These are the variables that are not sent by the renderer process but are the localstorage variables used by the main process.
 * Our goal is to send as many variables as possible from the renderer process to the main process to avoid using local storage variables.
 */

import fs from "fs";
import logit from "./logit";
import { readLocalStorage } from "./read-local-storage";

/**
 * The saved image path so that the select image dialog can open to the last used path.
 */
export let savedImagePath: string | undefined = "";
export function setSavedImagePath(value: string | undefined): void {
  savedImagePath = value;
  logit("🖼️ Updating Image Path: ", savedImagePath);
}

/**
 * The saved folder path so that the select folder to upscayl dialog can open to the last used path.
 */
export let savedBatchUpscaylFolderPath: string | undefined = undefined;
export function setSavedBatchUpscaylFolderPath(
  value: string | undefined,
): void {
  savedBatchUpscaylFolderPath = value;
  logit("📁 Updating Folder Path: ", savedBatchUpscaylFolderPath);
}

/**
 * The saved custom models folder path so that we can load the list of custom models from that folder on startup.
 */
export let savedCustomModelsPath: string | undefined = undefined;
export function setSavedCustomModelsPath(value: string | undefined): void {
  savedCustomModelsPath = value;
  logit("📁 Updating Custom Models Folder Path: ", savedCustomModelsPath);
}

/**
 * Temporary working directories created by active pipelines (e.g. video frames)
 * so they can be cleaned up automatically if the app quits mid-run.
 */
const activeTempDirs = new Set<string>();

export function registerTempDir(dirPath: string): void {
  activeTempDirs.add(dirPath);
}

export function unregisterTempDir(dirPath: string): void {
  activeTempDirs.delete(dirPath);
}

export function cleanupAllTempDirs(): void {
  for (const dirPath of Array.from(activeTempDirs)) {
    try {
      fs.rmSync(dirPath, { recursive: true, force: true });
      activeTempDirs.delete(dirPath);
      logit("🧹 Cleaned up temp dir on exit: ", dirPath);
    } catch (error) {
      logit("⚠️ Failed to clean up temp dir on exit: ", dirPath, error);
    }
  }
}

/**
 * The turn off notifications variable, so that we can load this value on startup.
 */
export let turnOffNotifications: boolean = false;
export function setTurnOffNotifications(value: boolean): void {
  turnOffNotifications = value;
  logit("🔕 Updating Turn Off Notifications: ", turnOffNotifications);
}

// LOCAL STORAGE
export function fetchLocalStorage(): void {
  readLocalStorage("customModelsPath").then((value) => {
    if (typeof value === "string" && value) setSavedCustomModelsPath(value);
  });
  readLocalStorage("turnOffNotifications").then((value) => {
    setTurnOffNotifications(value === true);
  });
}
