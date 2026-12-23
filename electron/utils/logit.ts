import log from "electron-log";
import { getMainWindow } from "../main-window";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";

const logit = (...args: any) => {
  // Logging also happens while quitting, when the window is already gone. It
  // must never throw into the clean up that called it.
  try {
    log.log(...args);
    const mainWindow = getMainWindow();
    if (!mainWindow || mainWindow.isDestroyed()) return;
    mainWindow.webContents.send(ELECTRON_COMMANDS.LOG, args.join(" "));
  } catch (error) {
    log.warn("Could not send the log line to the window:", error);
  }
};

export default logit;
