import { ImageFormat } from "@/lib/valid-formats";
import { ModelId } from "@common/models-list";
import {
  DEFAULT_EFFORT,
  Effort,
  toEffort,
  toVideoEffort,
} from "@common/orca";
import { EMPTY_STATS, fillStats, UserStats } from "@common/user-stats";
import {
  MultiModelProgressInfo,
  VideoCodec,
  FfmpegInstallProgress,
  VideoContainerFormat,
  VideoDifferential,
  VideoSegment,
  VideoIntermediateFormat,
  VideoInterpolationFactor,
  VideoProgressInfo,
  VideoQualityPreset,
} from "@common/types/types";
import { PrimitiveAtom, atom } from "jotai";
import { atomWithStorage } from "jotai/utils";

export const customModelsPathAtom = atomWithStorage<string | null>(
  "customModelsPath",
  null,
);

export const selectedModelIdAtom = atomWithStorage<ModelId | string>(
  "selectedModelId",
  "upscayl-standard-4x",
);
export const doubleUpscaylAtom = atomWithStorage("doubleUpscayl", false);
// Earlier versions stored the GPU ID without quotes. It was then read back as a
// number ("0") or not at all ("0,1"), so the setting was lost after a restart.
if (typeof window !== "undefined") {
  const storedGpuId = window.localStorage.getItem("gpuId");
  if (storedGpuId && /^[\d,\s-]+$/.test(storedGpuId)) {
    window.localStorage.setItem("gpuId", JSON.stringify(storedGpuId));
  }
}
export const gpuIdAtom = atomWithStorage("gpuId", "");
export const saveImageAsAtom = atomWithStorage<ImageFormat>(
  "saveImageAs",
  "png",
);

export const scaleAtom = atomWithStorage<string>("scale", "4");

export const batchModeAtom = atom<boolean>(false);

/** Also upscale images in subfolders of the selected folder. */
export const includeSubfoldersAtom = atomWithStorage<boolean>(
  "includeSubfolders",
  false,
);

/** Write animated GIFs as GIF again instead of as a video. */
export const keepGifAtom = atomWithStorage<boolean>("keepGif", true);

export type FfmpegInstallState = FfmpegInstallProgress | null;
export const ffmpegInstallAtom = atom<FfmpegInstallState>(null as FfmpegInstallState);

/**
 * Multi-Model Compare mode: run an image through multiple models in succession
 * and inspect the results side-by-side / via slider / via lens.
 */
export const multiModelModeAtom = atom<boolean>(false);

export const selectedCompareModelsAtom = atomWithStorage<string[]>(
  "selectedCompareModels",
  ["upscayl-standard-4x", "high-fidelity-4x"],
);

/**
 * Active sidebar tab: 0 = Image, 1 = Video, 2 = Settings.
 */
export const activeTabAtom = atom<number>(0);

/**
 * The path to the last folder the user saved an image to.
 * Reset to "" if rememberOutputFolder is false.
 */
export const savedOutputPathAtom = atomWithStorage<string | null>(
  "savedOutputPath",
  null,
);

export const progressAtom = atom<string>("");

/**
 * A job was started and has neither finished, failed nor been stopped. Input
 * must not change meanwhile.
 */
export const isProcessingAtom = atom((get) => get(progressAtom).length > 0);

/**
 * Which pass of a multi-pass upscale is currently running.
 * e.g. { pass: 1, totalPasses: 2 } for the first of two double-upscale passes.
 */
export const upscaylPassAtom = atom<{ pass: number; totalPasses: number }>({
  pass: 0,
  totalPasses: 0,
});

/**
 * Structured progress for folder (batch) upscaling. The main process reports
 * how many images have been completed and how many exist in total, so the UI
 * can render a real progress bar instead of a bare counter.
 */
export const batchProgressAtom = atom<{
  pass: number;
  totalPasses: number;
  completed: number;
  total: number;
}>({
  pass: 0,
  totalPasses: 0,
  completed: 0,
  total: 0,
});

export const multiModelProgressAtom = atom(
  null as MultiModelProgressInfo | null,
) as PrimitiveAtom<MultiModelProgressInfo | null>;

export const videoProgressAtom = atom(
  null as VideoProgressInfo | null,
) as PrimitiveAtom<VideoProgressInfo | null>;

export const videoCodecAtom = atomWithStorage<VideoCodec>("videoCodec", "h264");

export const videoContainerAtom = atomWithStorage<VideoContainerFormat>(
  "videoContainer",
  "mp4",
);

export const videoQualityAtom = atomWithStorage<VideoQualityPreset>(
  "videoQuality",
  "balanced",
);

export const videoKeepAudioAtom = atomWithStorage<boolean>(
  "videoKeepAudio",
  true,
);

export const videoIntermediateFormatAtom =
  atomWithStorage<VideoIntermediateFormat>("videoIntermediateFormat", "jpg");

export const videoUseHwEncodeAtom = atomWithStorage<boolean>(
  "videoUseHwEncode",
  true,
);

export const videoDeduplicateFramesAtom = atomWithStorage<boolean>(
  "videoDeduplicateFrames",
  true,
);

export const videoInterpolationAtom =
  atomWithStorage<VideoInterpolationFactor>("videoInterpolation", 1);

export const videoResumableAtom = atomWithStorage<boolean>(
  "videoResumable",
  true,
);

/** The video tab has its own model and scale, apart from the pictures. */
export const selectedVideoModelIdAtom = atomWithStorage<string>(
  "selectedVideoModelId",
  "orca-sr-auto-x2",
);
export const videoScaleAtom = atomWithStorage<string>("videoScale", "2");
export const videoDifferentialAtom = atomWithStorage<VideoDifferential>(
  "videoDifferential",
  "exact",
);

/** The models "Automatic" took for the last picture job, and for what. */
export const autoPickAtom = atom(
  null as { path: string; models: string[]; effort: Effort } | null,
);

const storedEffortAtom = atomWithStorage<unknown>("effort", DEFAULT_EFFORT);

/** How much work "Automatic" may do for a picture. */
export const effortAtom = atom(
  (get) => toEffort(get(storedEffortAtom)),
  (_get, set, effort: Effort) => set(storedEffortAtom, toEffort(effort)),
);

const storedVideoEffortAtom = atomWithStorage<unknown>(
  "videoEffort",
  DEFAULT_EFFORT,
);

/** The same for videos, which the video tab keeps apart. */
export const videoEffortAtom = atom(
  (get) => toVideoEffort(get(storedVideoEffortAtom)),
  (_get, set, effort: Effort) =>
    set(storedVideoEffortAtom, toVideoEffort(effort)),
);

/** Show a preview of the visible part while settings are changed. */
export const livePreviewAtom = atom(false);

/** The finished parts of the running video job, and what they were made from. */
export const videoSegmentsAtom = atom<VideoSegment[]>([]);
export const videoWatchSourceAtom = atom({ path: "", offset: 0 });

export const videoBatchModeAtom = atom<boolean>(false);
export const videoBatchPathsAtom = atom<string[]>([]);
export const videoTrimStartAtom = atom<string>("");
export const videoTrimEndAtom = atom<string>("");

export const rememberOutputFolderAtom = atomWithStorage<boolean>(
  "rememberOutputFolder",
  false,
);

export const noImageProcessingAtom = atomWithStorage<boolean>(
  "noImageProcessing",
  false,
);

export const compressionAtom = atomWithStorage<number>("compression", 0);

export const overwriteAtom = atomWithStorage("overwrite", false);

export const turnOffNotificationsAtom = atomWithStorage(
  "turnOffNotifications",
  false,
);

export const ttaModeAtom = atomWithStorage("ttaMode", false);

export const viewTypeAtom = atomWithStorage<"slider" | "lens">(
  "viewType",
  "slider",
);

export const lensSizeAtom = atomWithStorage<number>("lensSize", 100);

export const customWidthAtom = atomWithStorage<number | null>("customWidth", 0);

export const useCustomWidthAtom = atomWithStorage<boolean>(
  "useCustomWidth",
  false,
);

export const tileSizeAtom = atomWithStorage<number | null>("tileSize", null);

/**
 * Optional "load:proc:save" thread split passed to upscayl-bin (-j).
 * When null the binary/default auto-calculation is used.
 */
export const threadsAtom = atomWithStorage<string | null>("threads", null);

/**
 * When enabled, selecting a built-in model applies that model's recommended
 * settings (scale, tile size, TTA, compression, threads) automatically.
 */
export const autoOptimizeAtom = atomWithStorage<boolean>("autoOptimize", true);

// CLIENT SIDE ONLY
export const showSidebarAtom = atomWithStorage("showSidebar", true);

export const autoUpdateAtom = atomWithStorage("autoUpdate", true);

const storedStatsAtom = atomWithStorage<unknown>("userStats", EMPTY_STATS);

export const userStatsAtom = atom(
  (get) => fillStats(get(storedStatsAtom)),
  (get, set, next: (previous: UserStats) => UserStats) =>
    set(storedStatsAtom, next(fillStats(get(storedStatsAtom)))),
);

export const copyMetadataAtom = atomWithStorage<boolean>(
  "copyMetadata",
  false,
);

// Phase 2: Face Restoration, Model Blending, ROI Crop, Recipes
export const faceRestoreAtom = atomWithStorage<boolean>("faceRestore", false);
export const faceRestoreStrengthAtom = atomWithStorage<number>(
  "faceRestoreStrength",
  70,
);
export const blendAlphaAtom = atomWithStorage<number>("blendAlpha", 50);
export const blendSecondModelAtom = atomWithStorage<string | null>(
  "blendSecondModel",
  null,
);
export const roiModeAtom = atom<boolean>(false);
export const roiRectAtom = atom(
  null as { x: number; y: number; width: number; height: number } | null,
) as PrimitiveAtom<{
  x: number;
  y: number;
  width: number;
  height: number;
} | null>;
export const customRecipesAtom = atomWithStorage<
  import("@common/recipe-helpers").UpscaylRecipe[]
>("customRecipes", []);
