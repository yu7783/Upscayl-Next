import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import {
  BatchVideoDonePayload,
  BatchVideoItemResult,
  BatchVideoProgressInfo,
  BatchVideoUpscaylPayload,
} from "../../common/types/types";
import { getMainWindow } from "../main-window";
import { finishJob, startJob } from "../utils/job-context";
import logit from "../utils/logit";
import showNotification from "../utils/show-notification";
import { windowUi } from "../utils/window-ui";
import { runVideoUpscaylJob } from "./video-upscayl";

const batchVideoUpscayl = async (_event, payload: BatchVideoUpscaylPayload) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  const ui = windowUi(mainWindow);

  const job = startJob("interactive");
  try {
    const videoPaths = Array.from(
      new Set(
        (payload.videoPaths ?? [])
          .map((p) => (typeof p === "string" ? p.trim() : ""))
          .filter(Boolean),
      ),
    );

    if (videoPaths.length === 0) {
      ui.send(
        ELECTRON_COMMANDS.UPSCAYL_ERROR,
        "Please add at least one video to the batch queue.",
      );
      return;
    }

    const results: BatchVideoItemResult[] = [];
    logit(`🎬 Starting Batch Video Upscale (${videoPaths.length} videos)`);

    for (let i = 0; i < videoPaths.length; i += 1) {
      if (job.stopped) break;
      const videoPath = videoPaths[i];

      const emitBatchProgress = (videoProgress: any, itemFraction: number) => {
        if (job.stopped) return;
        const overallFraction = (i + itemFraction) / videoPaths.length;
        const info: BatchVideoProgressInfo = {
          videoIndex: i + 1,
          totalVideos: videoPaths.length,
          currentVideoPath: videoPath,
          completedVideos: results.filter((r) => r.status === "done").length,
          videoProgress,
        };
        ui.send(ELECTRON_COMMANDS.BATCH_VIDEO_PROGRESS, info);
        if (videoProgress) {
          ui.send(ELECTRON_COMMANDS.UPSCAYL_VIDEO_PROGRESS_INFO, {
            ...videoProgress,
            percent: Math.round(overallFraction * 100),
            message: `[${i + 1}/${videoPaths.length}] ${videoProgress.message}`,
          });
        }
        ui.setProgressBar(Math.max(0, Math.min(1, overallFraction)));
      };

      try {
        const doneInfo = await runVideoUpscaylJob(
          job,
          {
            ...payload,
            videoPath,
            trimStartSeconds: null,
            trimEndSeconds: null,
          },
          {
            onProgress: (info, fraction) => emitBatchProgress(info, fraction),
            onWarning: (msg) =>
              ui.send(ELECTRON_COMMANDS.UPSCAYL_WARNING, msg),
          },
        );

        if (job.stopped || !doneInfo) {
          break;
        }

        results.push({
          videoPath,
          status: "done",
          doneInfo,
        });
      } catch (error: any) {
        if (job.stopped) break;
        const errMsg = error instanceof Error ? error.message : String(error);
        logit(`❌ Batch video failed (${videoPath}): `, errMsg);
        results.push({
          videoPath,
          status: "error",
          error: errMsg,
        });
      }
    }

    // A newer run already owns the progress bar and the result view.
    if (job.superseded) return;
    ui.setProgressBar(-1);

    const donePayload: BatchVideoDonePayload = {
      results,
      stopped: job.stopped,
    };
    ui.send(ELECTRON_COMMANDS.BATCH_VIDEO_DONE, donePayload);

    if (!job.stopped) {
      const succeeded = results.filter((r) => r.status === "done").length;
      showNotification(
        "Upscayl-Next",
        `Batch video upscaling finished (${succeeded}/${videoPaths.length} succeeded).`,
      );
    }
  } catch (error: any) {
    // The interface stays locked until it hears how the run ended.
    const message = error instanceof Error ? error.message : String(error);
    logit("❌ Batch video upscaling failed: ", message);
    ui.setProgressBar(-1);
    ui.send(ELECTRON_COMMANDS.UPSCAYL_ERROR, message);
  } finally {
    finishJob(job);
  }
};

export default batchVideoUpscayl;
