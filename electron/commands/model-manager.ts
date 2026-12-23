import fs from "fs";
import path from "path";
import { app } from "electron";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import {
  CatalogModelEntry,
  CatalogModelStatus,
  MODEL_CATALOG,
} from "../../common/model-catalog";
import {
  ModelManagerListResponse,
  ModelManagerProgressInfo,
} from "../../common/types/types";
import { getMainWindow } from "../main-window";
import {
  savedCustomModelsPath,
  setSavedCustomModelsPath,
} from "../utils/config-variables";
import { downloadFileWithRedirects } from "../utils/download-file";
import getModels from "../utils/get-models";
import logit from "../utils/logit";

export function resolveManagedModelsDir(): string {
  if (savedCustomModelsPath && savedCustomModelsPath.trim().length > 0) {
    try {
      fs.mkdirSync(savedCustomModelsPath, { recursive: true });
      return savedCustomModelsPath;
    } catch (error) {
      // For example a USB drive that is no longer connected.
      logit("⚠️ The custom models folder is unavailable: ", error);
    }
  }
  const fallbackDir = path.join(app.getPath("userData"), "custom-models");
  fs.mkdirSync(fallbackDir, { recursive: true });
  return fallbackDir;
}

function getCatalogWithStatus(modelsDir: string): CatalogModelStatus[] {
  return MODEL_CATALOG.map((entry) => {
    const installedFiles = entry.files
      .map((f) => path.join(modelsDir, f.filename))
      .filter((p) => fs.existsSync(p) && fs.statSync(p).size > 0);
    const installed = installedFiles.length === entry.files.length;
    return {
      ...entry,
      installed,
      installedFiles,
    };
  });
}

async function refreshRendererCustomModels(modelsDir: string): Promise<void> {
  setSavedCustomModelsPath(modelsDir);
  const mainWindow = getMainWindow();
  if (!mainWindow || mainWindow.isDestroyed()) return;
  try {
    const models = await getModels(modelsDir, { silent: true });
    // The window may have been closed while the folder was read.
    if (mainWindow.isDestroyed()) return;
    mainWindow.webContents.send(
      ELECTRON_COMMANDS.CUSTOM_MODEL_FILES_LIST,
      models,
    );
  } catch (err) {
    logit("⚠️ Failed to refresh custom models list: ", err);
  }
}

let activeInstallId: string | null = null;

export async function handleModelManagerList(): Promise<ModelManagerListResponse> {
  const modelsDir = resolveManagedModelsDir();
  return {
    modelsDir,
    entries: getCatalogWithStatus(modelsDir),
  };
}

export async function handleModelManagerInstall(
  _event: unknown,
  modelId: string,
): Promise<ModelManagerListResponse> {
  if (activeInstallId) {
    throw new Error(
      `Another model installation is already in progress (${activeInstallId}).`,
    );
  }
  const entry: CatalogModelEntry | undefined = MODEL_CATALOG.find(
    (m) => m.id === modelId,
  );
  if (!entry) {
    throw new Error(`Unknown catalog model: ${modelId}`);
  }

  activeInstallId = entry.id;
  const modelsDir = resolveManagedModelsDir();
  const mainWindow = getMainWindow();

  logit(`⬇️ Installing model "${entry.name}" into ${modelsDir}`);

  try {
    for (let i = 0; i < entry.files.length; i += 1) {
      const file = entry.files[i];
      const dest = path.join(modelsDir, file.filename);
      await downloadFileWithRedirects(
        file.url,
        dest,
        file.sha256,
        (downloadedBytes, totalBytes) => {
          if (!mainWindow || mainWindow.isDestroyed()) return;
          const fileFraction =
            totalBytes > 0 ? Math.min(1, downloadedBytes / totalBytes) : 0;
          const overallPercent = Math.round(
            ((i + fileFraction) / entry.files.length) * 100,
          );
          const info: ModelManagerProgressInfo = {
            modelId: entry.id,
            fileIndex: i + 1,
            totalFiles: entry.files.length,
            currentFile: file.filename,
            downloadedBytes,
            totalBytes,
            percent: overallPercent,
          };
          mainWindow.webContents.send(
            ELECTRON_COMMANDS.MODEL_MANAGER_PROGRESS,
            info,
          );
        },
      );
    }

    await refreshRendererCustomModels(modelsDir);
    logit(`✅ Installed model "${entry.name}"`);

    return {
      modelsDir,
      entries: getCatalogWithStatus(modelsDir),
    };
  } finally {
    activeInstallId = null;
  }
}

export async function handleModelManagerDelete(
  _event: unknown,
  modelId: string,
): Promise<ModelManagerListResponse> {
  const entry = MODEL_CATALOG.find((m) => m.id === modelId);
  if (!entry) {
    throw new Error(`Unknown catalog model: ${modelId}`);
  }

  const modelsDir = resolveManagedModelsDir();
  for (const file of entry.files) {
    const target = path.join(modelsDir, file.filename);
    try {
      if (fs.existsSync(target)) {
        fs.unlinkSync(target);
      }
    } catch (err) {
      logit("⚠️ Could not delete model file: ", target, err);
    }
  }

  await refreshRendererCustomModels(modelsDir);
  logit(`🗑️ Deleted model "${entry.name}" from ${modelsDir}`);

  return {
    modelsDir,
    entries: getCatalogWithStatus(modelsDir),
  };
}
