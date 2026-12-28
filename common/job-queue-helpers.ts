import {
  BatchUpscaylPayload,
  DoubleUpscaylPayload,
  ImageUpscaylPayload,
  MultiModelUpscaylPayload,
  VideoUpscaylPayload,
} from "./types/types";

export type QueueJobType = "image" | "double" | "batch" | "multi-model" | "video";

export type QueueJobStatus =
  | "pending"
  | "running"
  | "done"
  | "error"
  | "cancelled";

export type QueueJobPayload =
  | ImageUpscaylPayload
  | DoubleUpscaylPayload
  | BatchUpscaylPayload
  | MultiModelUpscaylPayload
  | VideoUpscaylPayload;

export type QueueJob = {
  id: string;
  type: QueueJobType;
  label: string;
  detail: string;
  status: QueueJobStatus;
  progress: number;
  createdAt: number;
  startedAt?: number;
  finishedAt?: number;
  outputPath?: string;
  error?: string;
  /** Problems that did not stop the job, for example one unreadable comic. */
  warnings?: string[];
  payload: QueueJobPayload;
};

export type QueueSnapshot = {
  jobs: QueueJob[];
  isRunning: boolean;
  isPaused: boolean;
};

export function summarizeQueue(jobs: QueueJob[]): {
  total: number;
  pending: number;
  running: number;
  done: number;
  error: number;
} {
  let pending = 0;
  let running = 0;
  let done = 0;
  let error = 0;
  for (const job of jobs) {
    if (job.status === "pending") pending += 1;
    else if (job.status === "running") running += 1;
    else if (job.status === "done") done += 1;
    else if (job.status === "error" || job.status === "cancelled") error += 1;
  }
  return { total: jobs.length, pending, running, done, error };
}
