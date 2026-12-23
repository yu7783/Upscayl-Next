import { MessageBoxOptions, app, dialog } from "electron";
import { getMainWindow } from "../main-window";
import { savedImagePath, setSavedImagePath } from "../utils/config-variables";
import logit from "../utils/logit";
import { extname } from "path";
import { imageFormats } from "../../common/image-formats";
import settings from "electron-settings";
import { FEATURE_FLAGS } from "../../common/feature-flags";

const VALID_EXTENSIONS = [...imageFormats, "jfif"] as const;

const selectFile = async () => {
  const mainWindow = getMainWindow();

  const { canceled, filePaths, bookmarks } = await dialog.showOpenDialog({
    properties: ["openFile"],
    title: "Select Image",
    defaultPath: savedImagePath,
    securityScopedBookmarks: true,
    message: "Select Image to Upscale",
    filters: [
      {
        name: "Images",
        extensions: [...VALID_EXTENSIONS],
      },
    ],
  });

  if (FEATURE_FLAGS.APP_STORE_BUILD && bookmarks && bookmarks.length > 0) {
    console.log("🚨 Setting Bookmark: ", bookmarks);
    settings.set("file-bookmarks", bookmarks[0]);
  }

  if (canceled) {
    logit("🚫 File Operation Cancelled");
    return null;
  } else {
    const isValid = (VALID_EXTENSIONS as readonly string[]).includes(
      extname(filePaths[0]).slice(1).toLowerCase(),
    );

    if (!isValid) {
      logit("❌ Invalid File Detected");
      const options: MessageBoxOptions = {
        type: "error",
        title: "Invalid File",
        message:
          "The selected file is not a valid image. Make sure you select a PNG, JPG, JFIF or WebP file.",
      };
      if (!mainWindow || mainWindow.isDestroyed()) return null;
      dialog.showMessageBoxSync(mainWindow, options);
      return null;
    }

    setSavedImagePath(filePaths[0]);
    logit("📄 Selected File Path: ", filePaths[0]);
    return filePaths[0];
  }
};

export default selectFile;
