import prepareNext from "electron-next";
import log from "electron-log";
import { app, ipcMain, protocol } from "electron";
import { ELECTRON_COMMANDS } from "../common/electron-commands";
import logit from "./utils/logit";
import openFolder, { openFileLocation } from "./commands/open-folder";
import stop from "./commands/stop";
import selectFolder from "./commands/select-folder";
import selectFile from "./commands/select-file";
import selectComic from "./commands/select-comic";
import { handleSyncExplorerMenu } from "./commands/explorer-menu";
import {
  claimSingleInstance,
  handleGetOpenedPaths,
  useSafeWorkingDirectory,
} from "./utils/opened-paths";
import selectVideo, { selectMultipleVideos } from "./commands/select-video";
import videoUpscayl, { resumeVideoSession } from "./commands/video-upscayl";
import batchVideoUpscayl from "./commands/batch-video-upscayl";
import {
  handleDiscardVideoSession,
  handleListVideoSessions,
  removeOrphanedVideoSessions,
} from "./commands/video-sessions";
import { cancelFfmpegInstall, handleInstallFfmpeg } from "./commands/ffmpeg-install";
import { handleCheckFfmpeg, handleGetVideoInfo } from "./commands/video-info";
import multiModelUpscayl from "./commands/multi-model-upscayl";
import { handleTrashMultiModelFiles } from "./commands/multi-model-manage";
import { handleBlendImages } from "./commands/blend-images";
import { handleCheckFaceRestore } from "./commands/face-restore";
import roiUpscayl from "./commands/roi-upscayl";
import {
  handleModelManagerDelete,
  handleModelManagerInstall,
  handleModelManagerList,
} from "./commands/model-manager";
import {
  handleQueueAdd,
  handleQueueCancel,
  handleQueueClear,
  handleQueueGet,
  handleQueuePause,
  handleQueueRemove,
  handleQueueReorder,
  handleQueueStart,
} from "./commands/job-queue";
import { runCli } from "../cli/upscayl-cli";
import getModelsList from "./commands/get-models-list";
import customModelsSelect from "./commands/custom-models-select";
import imageUpscayl from "./commands/image-upscayl";
import { createMainWindow } from "./main-window";
import electronIsDev from "electron-is-dev";
import { execPath, modelsPath } from "./utils/get-resource-paths";
import batchUpscayl from "./commands/batch-upscayl";
import doubleUpscayl from "./commands/double-upscayl";
import { FEATURE_FLAGS } from "../common/feature-flags";
import settings from "electron-settings";
import pasteImage from "./commands/paste-image";
import { closeMetadataTool } from "./utils/copy-metadata";
import { cleanupAllTempDirs, setTurnOffNotifications } from "./utils/config-variables";
import { stopAllJobs } from "./utils/job-context";
import path from "path";
import runAll from "../common/run-all";

// INITIALIZATION
log.initialize({ preload: true });

const cliFlagIndex = process.argv.indexOf("--cli");
const isHeadlessCliMode = cliFlagIndex !== -1;

// Files opened from Explorer go to the window that is already there.
if (!isHeadlessCliMode && !claimSingleInstance()) app.exit(0);

// Explorer starts the app inside the folder of the opened file, and Windows
// looks for programs and libraries there first. Leave it once the command line
// has been resolved. The command line mode keeps it for its relative paths.
if (!isHeadlessCliMode && app.isPackaged) useSafeWorkingDirectory();

app.on("ready", async () => {
  if (isHeadlessCliMode) {
    try {
      const exitCode = await runCli(process.argv.slice(cliFlagIndex + 1));
      app.exit(exitCode);
    } catch (err) {
      console.error(err);
      app.exit(1);
    }
    return;
  }

  await prepareNext("./renderer");

  app.whenReady().then(() => {
    protocol.registerFileProtocol("public", (request, callback) => {
      const filePath = decodeURI(request.url.replace("public:///", ""));
      const asarPath = path.join(
        app.getAppPath(),
        "renderer",
        process.env.NODE_ENV === "development" ? "public" : "out",
        filePath,
      );
      callback(asarPath);
    });
    logit("🚃 App Path: ", app.getAppPath());
  });

  createMainWindow();
  removeOrphanedVideoSessions();

  log.info(
    "🆙 Upscayl-Next version:",
    app.getVersion(),
    FEATURE_FLAGS.APP_STORE_BUILD ? "MAC-APP-STORE" : "FOSS",
  );
  log.info("🚀 UPSCAYL-NEXT EXEC PATH: ", execPath);
  log.info("🚀 MODELS PATH: ", modelsPath);

  let closeAccess;
  const folderBookmarks = await settings.get("folder-bookmarks");
  if (FEATURE_FLAGS.APP_STORE_BUILD && folderBookmarks) {
    logit("🚨 Folder Bookmarks: ", folderBookmarks);
    try {
      closeAccess = app.startAccessingSecurityScopedResource(
        folderBookmarks as string,
      );
    } catch (error) {
      logit("📁 Folder Bookmarks Error: ", error);
    }
  }
});

// Quit the app once all windows are closed
app.on("window-all-closed", () => {
  app.quit();
});

app.on("before-quit", () => {
  // Each step runs even if an earlier one fails.
  runAll(
    [stopAllJobs, cancelFfmpegInstall, closeMetadataTool, cleanupAllTempDirs],
    (error) => log.error("Clean up before quitting failed:", error),
  );
});

// ! ENABLE THIS FOR MACOS APP STORE BUILD
if (FEATURE_FLAGS.APP_STORE_BUILD) {
  logit("🚀 APP STORE BUILD ENABLED");
  app.commandLine.appendSwitch("in-process-gpu");
}

ipcMain.on(ELECTRON_COMMANDS.STOP, stop);

ipcMain.on(ELECTRON_COMMANDS.OPEN_FOLDER, openFolder);

ipcMain.on(ELECTRON_COMMANDS.OPEN_FILE_LOCATION, openFileLocation);

ipcMain.handle(ELECTRON_COMMANDS.SELECT_FOLDER, selectFolder);

ipcMain.handle(ELECTRON_COMMANDS.SELECT_FILE, selectFile);

ipcMain.handle(ELECTRON_COMMANDS.SELECT_COMIC, selectComic);

ipcMain.handle(ELECTRON_COMMANDS.GET_OPENED_PATHS, handleGetOpenedPaths);

ipcMain.handle(ELECTRON_COMMANDS.SYNC_EXPLORER_MENU, handleSyncExplorerMenu);

ipcMain.handle(ELECTRON_COMMANDS.SELECT_VIDEO, selectVideo);

ipcMain.handle(ELECTRON_COMMANDS.SELECT_VIDEOS, selectMultipleVideos);

ipcMain.handle(ELECTRON_COMMANDS.CHECK_FFMPEG, handleCheckFfmpeg);

ipcMain.handle(ELECTRON_COMMANDS.INSTALL_FFMPEG, handleInstallFfmpeg);

ipcMain.on(ELECTRON_COMMANDS.CANCEL_INSTALL_FFMPEG, cancelFfmpegInstall);

ipcMain.handle(ELECTRON_COMMANDS.GET_VIDEO_INFO, handleGetVideoInfo);

ipcMain.handle(ELECTRON_COMMANDS.LIST_VIDEO_SESSIONS, handleListVideoSessions);

ipcMain.handle(
  ELECTRON_COMMANDS.DISCARD_VIDEO_SESSION,
  handleDiscardVideoSession,
);

ipcMain.on(ELECTRON_COMMANDS.GET_MODELS_LIST, getModelsList);

ipcMain.handle(
  ELECTRON_COMMANDS.SELECT_CUSTOM_MODEL_FOLDER,
  customModelsSelect,
);

ipcMain.on(ELECTRON_COMMANDS.UPSCAYL, imageUpscayl);

ipcMain.on(ELECTRON_COMMANDS.FOLDER_UPSCAYL, batchUpscayl);

ipcMain.on(ELECTRON_COMMANDS.DOUBLE_UPSCAYL, doubleUpscayl);

ipcMain.on(ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL, multiModelUpscayl);

ipcMain.handle(
  ELECTRON_COMMANDS.MULTI_MODEL_TRASH_FILES,
  handleTrashMultiModelFiles,
);

ipcMain.on(ELECTRON_COMMANDS.ROI_UPSCAYL, roiUpscayl);

ipcMain.handle(ELECTRON_COMMANDS.BLEND_IMAGES, handleBlendImages);

ipcMain.handle(ELECTRON_COMMANDS.CHECK_FACE_RESTORE, handleCheckFaceRestore);

ipcMain.handle(
  ELECTRON_COMMANDS.MODEL_MANAGER_LIST,
  handleModelManagerList,
);

ipcMain.handle(
  ELECTRON_COMMANDS.MODEL_MANAGER_INSTALL,
  handleModelManagerInstall,
);

ipcMain.handle(
  ELECTRON_COMMANDS.MODEL_MANAGER_DELETE,
  handleModelManagerDelete,
);

ipcMain.handle(ELECTRON_COMMANDS.QUEUE_GET, handleQueueGet);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_ADD, handleQueueAdd);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_REMOVE, handleQueueRemove);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_REORDER, handleQueueReorder);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_CLEAR, handleQueueClear);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_START, handleQueueStart);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_PAUSE, handleQueuePause);
ipcMain.handle(ELECTRON_COMMANDS.QUEUE_CANCEL, handleQueueCancel);

ipcMain.on(ELECTRON_COMMANDS.UPSCAYL_VIDEO, videoUpscayl);

ipcMain.on(ELECTRON_COMMANDS.RESUME_VIDEO_SESSION, resumeVideoSession);

ipcMain.on(ELECTRON_COMMANDS.BATCH_VIDEO_UPSCAYL, batchVideoUpscayl);

ipcMain.on(ELECTRON_COMMANDS.PASTE_IMAGE, pasteImage);

ipcMain.handle("get-gpu-info", async () => {
  try {
    return await app.getGPUInfo("complete");
  } catch (error) {
    console.error("Failed to get GPU info:", error);
    return null;
  }
});

ipcMain.handle("get-app-version", () => {
  return `${app.getVersion()} (Sirius) ${
    FEATURE_FLAGS.APP_STORE_BUILD ? "MAC-APP-STORE" : "FOSS"
  }`;
});

ipcMain.on(ELECTRON_COMMANDS.SET_TURN_OFF_NOTIFICATIONS, (_event, value) => {
  setTurnOffNotifications(value === true);
});
