import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { getMainWindow } from "../main-window";
import { stopJobs } from "../utils/job-context";

const stop = async () => {
  const mainWindow = getMainWindow();
  stopJobs("interactive");
  mainWindow?.setProgressBar(-1);
  mainWindow?.webContents.send(ELECTRON_COMMANDS.STOPPED);
};

export default stop;
