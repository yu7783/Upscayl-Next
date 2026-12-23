import { BrowserWindow } from "electron";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { finishJob, JobContext } from "./job-context";
import logit from "./logit";

/**
 * The window can be closed while a command still runs. Sending to a destroyed
 * window throws, so late results are dropped instead.
 */
export function windowUi(window: BrowserWindow) {
  return {
    send: (channel: string, data?: unknown) => {
      if (!window.isDestroyed()) window.webContents.send(channel, data);
    },
    setProgressBar: (fraction: number) => {
      if (!window.isDestroyed()) window.setProgressBar(fraction);
    },
  };
}

/**
 * The window stays locked until a command reports a result, an error or a stop.
 * This makes sure a failure is reported exactly once, whatever threw, and that
 * its job is finished. A stopped job is silent: stopping already unlocked.
 */
export function commandOutcome(ui: ReturnType<typeof windowUi>) {
  let job: JobContext | undefined;
  let settled = false;
  const fail = (message: string) => {
    if (settled) return;
    settled = true;
    if (job) {
      finishJob(job);
      if (job.stopped) return;
    }
    ui.setProgressBar(-1);
    ui.send(ELECTRON_COMMANDS.UPSCAYL_ERROR, message);
  };
  return {
    fail,
    start: (started: JobContext) => (job = started),
    done: (channel: string, data: unknown) => {
      if (settled) return;
      settled = true;
      ui.send(channel, data);
    },
    guard: async (run: () => unknown) => {
      try {
        await run();
      } catch (error: any) {
        logit("❌ Command failed: ", error?.message ?? error);
        fail(error?.message ?? String(error));
      }
    },
  };
}
