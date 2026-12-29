import { imageFormats } from "../image-formats";
import { SourceStreams } from "../media-streams";

/** "jfif": the page keeps the format of the source in the same type. */
export type ImageFormat = (typeof imageFormats)[number] | "jfif";

export type ImageUpscaylPayload = {
  imagePath: string;
  outputPath: string;
  scale: string;
  model: string;
  gpuId: string;
  saveImageAs: ImageFormat;
  overwrite: boolean;
  compression: string;
  noImageProcessing: boolean;
  customWidth: string;
  useCustomWidth: boolean;
  tileSize: number;
  ttaMode: boolean;
  copyMetadata: boolean;
  /**
   * Optional "load:proc:save" thread split. Empty/undefined keeps the default.
   */
  threads?: string;
  faceRestore?: boolean;
  faceRestoreStrength?: number;
  /** How much work "Auto" may do. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type DoubleUpscaylPayload = {
  model: string;
  /**
   * The path to the image to upscale.
   */
  imagePath: string;
  outputPath: string;
  scale: string;
  gpuId: string;
  saveImageAs: ImageFormat;
  compression: string;
  noImageProcessing: boolean;
  customWidth: string;
  useCustomWidth: boolean;
  tileSize: number;
  ttaMode: boolean;
  copyMetadata: boolean;
  /**
   * Optional "load:proc:save" thread split. Empty/undefined keeps the default.
   */
  threads?: string;
  faceRestore?: boolean;
  faceRestoreStrength?: number;
  /** How much work "Auto" may do. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type VideoCodec = "h264" | "h265" | "vp9";
export type VideoContainerFormat = "mp4" | "mkv" | "webm";
export type VideoQualityPreset = "high" | "balanced" | "compact";
export type VideoIntermediateFormat = "jpg" | "png";
export type VideoInterpolationFactor = 1 | 2 | 4;
export type VideoInterpolationEngine = "auto" | "rife" | "ffmpeg";
export type HardwareVideoEncoder =
  | "h264_nvenc"
  | "hevc_nvenc"
  | "h264_amf"
  | "hevc_amf"
  | "h264_qsv"
  | "hevc_qsv"
  | "h264_videotoolbox"
  | "hevc_videotoolbox";

export type VideoUpscaylPayload = {
  videoPath: string;
  outputPath: string;
  scale: string;
  model: string;
  gpuId: string;
  saveImageAs: ImageFormat;
  compression: string;
  customWidth: string;
  useCustomWidth: boolean;
  tileSize: number;
  ttaMode: boolean;
  /**
   * Optional "load:proc:save" thread split. Empty/undefined keeps the default.
   */
  threads?: string;
  videoCodec?: VideoCodec;
  videoContainer?: VideoContainerFormat;
  videoQuality?: VideoQualityPreset;
  keepAudio?: boolean;
  /** Write animated GIFs as GIF again instead of as a video. */
  keepGif?: boolean;
  intermediateFormat?: VideoIntermediateFormat;
  useHardwareEncoding?: boolean;
  deduplicateFrames?: boolean;
  trimStartSeconds?: number | null;
  trimEndSeconds?: number | null;
  resumable?: boolean;
  resumeSessionId?: string;
  frameInterpolation?: VideoInterpolationFactor;
  interpolationEngine?: VideoInterpolationEngine;
  /** Compute only what changed since the frame before. Default "exact". */
  differential?: VideoDifferential;
  /** How much work "Auto" may do. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type VideoDifferential = "off" | "exact" | "noise";

/** A finished part of a running video job. */
export type VideoSegment = {
  sessionId: string;
  index: number;
  path: string;
  /** In the result, which starts where the trimmed range starts. */
  startSeconds: number;
  durationSeconds: number;
  playable: boolean;
};

export type MediaAnalysis = {
  kind: "photo" | "anime" | "text";
  confidence: number;
  suggestedModel: string;
  reason: "clear" | "mixed";
  shares: [number, number, number];
  /** The models that will run. */
  models?: string[];
};

export type OrcaFamily = {
  auto: string | null;
  core: string | null;
  real: string | null;
  anime: string | null;
};

export type EstimateRequest = {
  kind: "image" | "video";
  width: number;
  height: number;
  count: number;
  model: string;
  scale: string;
  double: boolean;
  tta: boolean;
  gpuId: string | null;
  /** A folder, whose pictures are counted instead. */
  path?: string;
  files?: string[];
  includeSubfolders?: boolean;
  /** For an "Auto" that mixes, with what the analysis found. */
  effort?: import("../orca").Effort;
  shares?: [number, number, number];
};

export type TimeEstimate = { seconds: number; measured: boolean };

export type PreviewRect = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type PreviewRequest = {
  token: number;
  imagePath: string;
  rect: PreviewRect;
  model: string;
  scale: string;
  tileSize: number | null;
  ttaMode: boolean;
  gpuId: string | null;
  saveImageAs: ImageFormat;
  double: boolean;
  /** For the "Automatic" that is resolved here. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type PreviewResult = {
  token: number;
  path: string;
  rect: PreviewRect;
  model: string;
};

export type ExplorerMenuStatus = {
  /** False outside of Windows and in development. */
  supported: boolean;
  enabled: boolean;
};

export type FfmpegInstallProgress = {
  stage: "downloading" | "installing";
  percent: number;
};

export type FfmpegStatus = {
  available: boolean;
  /** The app can download FFmpeg itself (64-bit Windows). */
  canInstall: boolean;
  hasFfmpeg: boolean;
  hasFfprobe: boolean;
  ffmpegPath: string | null;
  ffprobePath: string | null;
  version: string | null;
  hwEncoders: HardwareVideoEncoder[];
  hasRife: boolean;
  rifePath: string | null;
};

export type VideoMediaInfo = {
  path: string;
  width: number;
  height: number;
  fps: number;
  fpsRational: string;
  duration: number;
  estimatedFrames: number;
  hasAudio: boolean;
  videoCodec: string | null;
  audioCodec: string | null;
  /** Null only for sessions saved by older versions. */
  sourceStreams: SourceStreams | null;
  fileSize: number;
  /** Missing where only session data is available. */
  color?: VideoSourceColor;
};

export type VideoSourceColor = {
  matrix: "bt709" | "bt601" | "bt2020" | "fcc" | "smpte240m" | "rgb";
  range: "tv" | "pc";
  transfer: string | null;
  primaries: string | null;
  chroma: "420" | "422" | "444";
};

export type VideoProgressStage =
  | "preparing"
  | "extracting"
  | "upscaling"
  | "interpolating"
  | "encoding";

export type VideoProgressInfo = {
  stage: VideoProgressStage;
  stageIndex: number;
  totalStages: number;
  percent: number;
  completedFrames: number;
  totalFrames: number;
  chunk: number;
  totalChunks: number;
  message: string;
  sessionId?: string;
};

export type VideoDoneInfo = {
  outputPath: string;
  inputPath: string;
  fileSize: number;
  durationMs: number;
  totalFrames: number;
  model: string;
  scaleLabel: string;
  codec: VideoCodec | "gif";
  container: VideoContainerFormat | "gif";
  usedEncoder: string;
  skippedDuplicateFrames: number;
  interpolationFactor?: VideoInterpolationFactor;
  interpolationEngineUsed?: string | null;
  trimmedRange?: { start: number; end: number } | null;
  /** Share of the frames made by each model of the family, 0 to 1. */
  modelsUsed?: { real: number; anime: number; core: number };
  /** Share of the picture taken over from the frame before, 0 to 1. */
  reusedShare?: number;
};

export type VideoSessionManifest = {
  sessionId: string;
  inputVideo: string;
  outputBasePath: string;
  outputFile: string;
  model: string;
  scale: string;
  useCustomWidth: boolean;
  customWidth: string;
  gpuId: string;
  tileSize: number;
  ttaMode: boolean;
  threads?: string;
  videoCodec: VideoCodec;
  videoContainer: VideoContainerFormat;
  videoQuality: VideoQualityPreset;
  keepAudio: boolean;
  hasAudio: boolean;
  intermediateFormat: VideoIntermediateFormat;
  useHardwareEncoding: boolean;
  deduplicateFrames: boolean;
  frameInterpolation: VideoInterpolationFactor;
  interpolationEngine: VideoInterpolationEngine;
  trimStartSeconds: number | null;
  trimEndSeconds: number | null;
  fps: number;
  fpsRational: string;
  duration: number;
  totalFrames: number;
  chunkSize: number;
  totalChunks: number;
  completedChunks: number[];
  skippedDuplicateFrames: number;
  createdAt: number;
  updatedAt: number;
  /** Size and time of the source, to notice that it was replaced. Missing in older sessions. */
  sourceSize?: number;
  sourceMtimeMs?: number;
  /** Encoder of the finished segments. All segments must use the same one. */
  usedEncoder?: string;
  /** Missing is medium. A resumed job keeps it. */
  effort?: string;
  /** 1 = explicit BT.709 conversion. Missing in sessions of older versions. */
  colorPipeline?: number;
  /** Made by version 2: it can only be started again from the beginning. */
  legacy?: boolean;
};

export type BatchVideoUpscaylPayload = Omit<
  VideoUpscaylPayload,
  "videoPath" | "trimStartSeconds" | "trimEndSeconds" | "resumeSessionId"
> & {
  videoPaths: string[];
};

export type BatchVideoItemResult = {
  videoPath: string;
  status: "done" | "error";
  doneInfo?: VideoDoneInfo;
  error?: string;
};

export type BatchVideoProgressInfo = {
  videoIndex: number;
  totalVideos: number;
  currentVideoPath: string;
  completedVideos: number;
  videoProgress: VideoProgressInfo | null;
};

export type BatchVideoDonePayload = {
  results: BatchVideoItemResult[];
  stopped: boolean;
};

export type MultiModelUpscaylPayload = {
  imagePath: string;
  outputPath: string;
  models: string[];
  scale: string;
  gpuId: string;
  saveImageAs: ImageFormat;
  overwrite: boolean;
  compression: string;
  noImageProcessing: boolean;
  customWidth: string;
  useCustomWidth: boolean;
  tileSize: number;
  ttaMode: boolean;
  copyMetadata: boolean;
  doubleUpscale?: boolean;
  threads?: string;
  faceRestore?: boolean;
  faceRestoreStrength?: number;
  /** How much work "Auto" may do. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type MultiModelResult = {
  modelId: string;
  outputPath: string;
  durationMs: number;
  status: "done" | "error";
  error?: string;
  cached?: boolean;
};

export type MultiModelProgressInfo = {
  modelIndex: number;
  totalModels: number;
  modelId: string;
  pass: number;
  totalPasses: number;
  modelPercent: number;
  overallPercent: number;
  completedModels: number;
};

export type MultiModelDonePayload = {
  results: MultiModelResult[];
  stopped: boolean;
};

export type MultiModelTrashPayload = {
  filePaths: string[];
  protectedPaths?: string[];
};

export type MultiModelTrashResult = {
  trashed: string[];
  failed: Array<{ path: string; error: string }>;
};

export type RoiRectPayload = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type RoiUpscaylPayload = {
  imagePath: string;
  outputPath: string;
  roi: RoiRectPayload;
  models: string[];
  scale: string;
  gpuId: string;
  saveImageAs: ImageFormat;
  compression: string;
  customWidth: string;
  useCustomWidth: boolean;
  tileSize: number;
  ttaMode: boolean;
  doubleUpscale?: boolean;
  threads?: string;
  faceRestore?: boolean;
  faceRestoreStrength?: number;
  /** How much work "Auto" may do. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type RoiUpscaylDonePayload = {
  cropInputPath: string;
  roi: RoiRectPayload;
  results: MultiModelResult[];
  stopped: boolean;
};

export type BlendImagesPayload = {
  imageAPath: string;
  imageBPath: string;
  outputDir: string;
  baseName: string;
  labelA: string;
  labelB: string;
  alphaPercent: number;
  saveImageAs: ImageFormat;
  compression: number;
  copyMetadata?: boolean;
  sourceMetadataPath?: string;
};

export type BlendImagesResult = {
  outputPath: string;
  width: number;
  height: number;
  alphaPercent: number;
};

export type FaceRestoreStatus = {
  available: boolean;
  engines: string[];
  pythonPath: string | null;
  message?: string;
};

export type BatchUpscaylPayload = {
  /** A folder, or a single .cbz comic archive. */
  batchFolderPath: string;
  /** Also upscale the images in subfolders and keep the folder structure. */
  includeSubfolders?: boolean;
  /** Only these images directly inside the folder. Everything if missing. */
  files?: string[];
  outputPath: string;
  model: string;
  gpuId: string;
  saveImageAs: ImageFormat;
  scale: string;
  compression: string;
  noImageProcessing: boolean;
  customWidth: string;
  useCustomWidth: boolean;
  tileSize: number;
  ttaMode: boolean;
  copyMetadata: boolean;
  /**
   * Run the whole folder twice (the second pass reads the first pass output).
   * Enables Batch + Double Upscayl together and fixes issue #1405.
   */
  doubleUpscale?: boolean;
  /**
   * Optional "load:proc:save" thread split. Empty/undefined lets the app
   * calculate a split from the CPU core count.
   */
  threads?: string;
  faceRestore?: boolean;
  faceRestoreStrength?: number;
  /** How much work "Auto" may do. Missing is medium. */
  effort?: import("../orca").Effort;
};

export type ModelManagerProgressInfo = {
  modelId: string;
  fileIndex: number;
  totalFiles: number;
  currentFile: string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
};

export type ModelManagerListResponse = {
  modelsDir: string;
  entries: import("../model-catalog").CatalogModelStatus[];
};
