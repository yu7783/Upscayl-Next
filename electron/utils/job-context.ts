import { ChildProcess } from "child_process";
import logit from "./logit";

export type TrackedChildProcess = {
  process: ChildProcess;
  kill: () => boolean;
};

/**
 * "interactive" jobs are started from the main Upscayl button and controlled by
 * the Stop button. "queue" jobs belong to the job queue. Each kind is stopped
 * independently so they never cancel each other.
 */
export type JobKind = "interactive" | "queue";

export const STOPPED_ERROR = "__STOPPED__";

/**
 * Cancellation state of ONE job.
 *
 * `stopped` used to be a single module-level flag which every new job reset to
 * false. A job that was still winding down then believed it was never stopped
 * and carried on next to the new one. A context is created per job and can
 * only go from running to stopped, never back.
 */
export class JobContext {
  private isStopped = false;
  private children = new Set<TrackedChildProcess>();
  private finishCallbacks: Array<() => void> = [];

  constructor(readonly kind: JobKind) {}

  get stopped(): boolean {
    return this.isStopped;
  }

  /** True when a newer job of the same kind took over the UI. */
  get superseded(): boolean {
    return latestJobs[this.kind] !== this;
  }

  track(child: TrackedChildProcess): void {
    if (this.isStopped) {
      child.kill();
      return;
    }
    this.children.add(child);
    child.process.once("close", () => this.children.delete(child));
  }

  /** Run `callback` once the job is done, failed or was stopped. */
  onFinish(callback: () => void): void {
    this.finishCallbacks.push(callback);
  }

  finish(): void {
    for (const callback of this.finishCallbacks.splice(0)) {
      try {
        callback();
      } catch (error) {
        logit("⚠️ Clean up after a job failed: ", error);
      }
    }
  }

  untrack(child: TrackedChildProcess): void {
    this.children.delete(child);
  }

  killChildren(): void {
    const running = Array.from(this.children);
    this.children.clear();
    for (const child of running) {
      try {
        // Kill first: logging must not decide whether a process keeps running.
        child.kill();
        logit("🛑 Stopping process", child.process.pid);
      } catch (error) {
        logit("⚠️ Failed to stop process: ", error);
      }
    }
  }

  stop(): void {
    this.isStopped = true;
    this.killChildren();
  }

  throwIfStopped(): void {
    if (this.isStopped) throw new Error(STOPPED_ERROR);
  }
}

const latestJobs: Partial<Record<JobKind, JobContext>> = {};
const activeJobs = new Set<JobContext>();

export function startJob(kind: JobKind): JobContext {
  const job = new JobContext(kind);
  latestJobs[kind] = job;
  activeJobs.add(job);
  return job;
}

export function finishJob(job: JobContext): void {
  activeJobs.delete(job);
  job.finish();
}

export function stopJobs(kind: JobKind): void {
  for (const job of Array.from(activeJobs)) {
    if (job.kind !== kind) continue;
    activeJobs.delete(job);
    job.stop();
    job.finish();
  }
}

export function hasActiveJobs(): boolean {
  return activeJobs.size > 0;
}

/** Used when the app quits, so no GPU or FFmpeg process is left behind. */
export function stopAllJobs(): void {
  stopJobs("interactive");
  stopJobs("queue");
}
