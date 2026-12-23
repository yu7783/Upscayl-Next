import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { BatchUpscaylPayload } from "../../common/types/types";
import { getMainWindow } from "../main-window";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import { runBatchUpscale } from "../utils/run-batch";
import showNotification from "../utils/show-notification";

const batchUpscayl = async (_event, payload: BatchUpscaylPayload) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  const send = (command: string, data?: unknown) => {
    if (!mainWindow.isDestroyed()) mainWindow.webContents.send(command, data);
  };
  const setProgressBar = (fraction: number) => {
    if (!mainWindow.isDestroyed()) mainWindow.setProgressBar(fraction);
  };

  const job = startJob("interactive");
  let lastPass = 0;
  let reported = false;
  try {
    const outputFolder = await runBatchUpscale(job, payload, {
      onProgress: (progress) => {
        send(ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS_INFO, progress);
        setProgressBar(progress.fraction);
        // Clear the percentage of the previous pass, or the text under the bar
        // would keep showing "100.00%" while the next pass starts.
        if (progress.pass !== lastPass) {
          lastPass = progress.pass;
          send(ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS, "0.00%");
        }
      },
      onText: (text) => {
        send(ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS, text);
        if (text.includes("Resizing")) {
          send(ELECTRON_COMMANDS.SCALING_AND_CONVERTING);
        }
      },
      onWarning: (message) => send(ELECTRON_COMMANDS.UPSCAYL_WARNING, message),
      onMetadataError: (message) =>
        send(ELECTRON_COMMANDS.METADATA_ERROR, message),
    });
    logit("💯 Batch done: ", outputFolder);
    send(ELECTRON_COMMANDS.FOLDER_UPSCAYL_DONE, outputFolder);
    reported = true;
    showNotification("Upscayled", "Images upscayled successfully!");
  } catch (error: any) {
    // A failing notification must not turn a finished batch into an error.
    if (job.stopped || reported) return;
    logit("❌ Batch failed: ", error?.message ?? error);
    send(ELECTRON_COMMANDS.UPSCAYL_ERROR, error?.message ?? String(error));
  } finally {
    if (!job.superseded) setProgressBar(-1);
    finishJob(job);
  }
};

export default batchUpscayl;
