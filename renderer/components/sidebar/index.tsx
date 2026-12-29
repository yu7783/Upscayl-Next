"use client";
import { useEffect, useState } from "react";
import { useAtom, useAtomValue, useSetAtom, useStore } from "jotai";
import {
  activeTabAtom,
  batchModeAtom,
  includeSubfoldersAtom,
  keepGifAtom,
  batchProgressAtom,
  compressionAtom,
  multiModelModeAtom,
  multiModelProgressAtom,
  noImageProcessingAtom,
  savedOutputPathAtom,
  overwriteAtom,
  progressAtom,
  isProcessingAtom,
  scaleAtom,
  customWidthAtom,
  useCustomWidthAtom,
  tileSizeAtom,
  showSidebarAtom,
  selectedCompareModelsAtom,
  selectedModelIdAtom,
  doubleUpscaylAtom,
  gpuIdAtom,
  saveImageAsAtom,
  upscaylPassAtom,
  userStatsAtom,
  ttaModeAtom,
  copyMetadataAtom,
  threadsAtom,
  videoCodecAtom,
  videoContainerAtom,
  videoDeduplicateFramesAtom,
  videoIntermediateFormatAtom,
  videoInterpolationAtom,
  videoKeepAudioAtom,
  videoProgressAtom,
  videoQualityAtom,
  videoResumableAtom,
  videoTrimEndAtom,
  videoTrimStartAtom,
  videoUseHwEncodeAtom,
  videoBatchPathsAtom,
  faceRestoreAtom,
  faceRestoreStrengthAtom,
  roiRectAtom,
  selectedVideoModelIdAtom,
  videoScaleAtom,
  videoDifferentialAtom,
  effortAtom,
  videoEffortAtom,
  autoPickAtom,
  videoSegmentsAtom,
  videoWatchSourceAtom,
} from "../../atoms/user-settings-atom";
import {
  effortMixes,
  fallbackModel,
  ORCA_AUTO_ID,
  runningModels,
  shownVideoModel,
} from "@common/orca";
import { effortFor } from "@common/gif-helpers";
import useOrcaFamily from "../hooks/use-orca-family";
import { analyze } from "../hooks/use-analysis";
import useModelName from "../hooks/use-model-name";
import useLogger from "../hooks/use-logger";
import {
  BatchUpscaylPayload,
  BatchVideoItemResult,
  BatchVideoUpscaylPayload,
  DoubleUpscaylPayload,
  FfmpegStatus,
  ImageUpscaylPayload,
  MultiModelResult,
  MultiModelUpscaylPayload,
  RoiUpscaylDonePayload,
  RoiUpscaylPayload,
  VideoDoneInfo,
  VideoMediaInfo,
  VideoSessionManifest,
  VideoUpscaylPayload,
} from "@common/types/types";
import getFilenameFromPath from "@common/get-file-name";
import { QueueSnapshot, summarizeQueue } from "@common/job-queue-helpers";
import { parseTimeInput } from "@common/video-upscayl-helpers";
import { useToast } from "@/components/ui/use-toast";
import UpscaylSteps from "./upscayl-tab/upscayl-steps";
import VideoTab from "./video-tab";
import SettingsTab from "./settings-tab";
import ModelManagerDialog from "./model-manager-dialog";
import JobQueueDrawer from "../main-content/job-queue-drawer";
import Footer from "../footer";
import { NewsModal } from "../news-modal";
import Tabs from "../tabs";
import Header from "../header";
import { ChevronLeftIcon } from "../icons/original-icons";
import { logAtom } from "@/atoms/log-atom";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import {
  getQueueJobType,
  resolveUpscaylMode,
} from "@common/resolve-upscayl-mode";
import useUpscaylVersion from "../hooks/use-upscayl-version";
import useTranslation from "../hooks/use-translation";
import useProcessingGuard from "../hooks/use-processing-guard";
import UpscaylLogo from "./upscayl-logo";
import SidebarToggleButton from "./sidebar-button";

const Sidebar = ({
  setUpscaledImagePath,
  setMultiModelResults,
  setMultiModelStopped,
  setRoiPreview,
  batchFolderPath,
  batchFiles,
  selectComicHandler,
  setUpscaledBatchFolderPath,
  dimensions,
  imagePath,
  selectImageHandler,
  selectFolderHandler,
  videoPath,
  videoInfo,
  ffmpegStatus,
  setFfmpegStatus,
  videoSessions,
  setVideoDoneInfo,
  setBatchVideoResults,
  selectVideoHandler,
  selectMultipleVideosHandler,
  resumeVideoSessionHandler,
  discardVideoSessionHandler,
  registerImageActions,
}: {
  setUpscaledImagePath: React.Dispatch<React.SetStateAction<string>>;
  setMultiModelResults: React.Dispatch<
    React.SetStateAction<MultiModelResult[]>
  >;
  setMultiModelStopped: React.Dispatch<React.SetStateAction<boolean>>;
  setRoiPreview: React.Dispatch<
    React.SetStateAction<RoiUpscaylDonePayload | null>
  >;
  batchFolderPath: string;
  batchFiles: string[];
  selectComicHandler: () => Promise<void>;
  setUpscaledBatchFolderPath: React.Dispatch<React.SetStateAction<string>>;
  dimensions: {
    width: number | null;
    height: number | null;
  };
  imagePath: string;
  selectImageHandler: () => Promise<void>;
  selectFolderHandler: () => Promise<void>;
  videoPath: string;
  videoInfo: VideoMediaInfo | null;
  ffmpegStatus: FfmpegStatus | null;
  setFfmpegStatus: (status: FfmpegStatus) => void;
  videoSessions: VideoSessionManifest[];
  setVideoDoneInfo: React.Dispatch<React.SetStateAction<VideoDoneInfo | null>>;
  setBatchVideoResults: React.Dispatch<
    React.SetStateAction<BatchVideoItemResult[]>
  >;
  selectVideoHandler: () => Promise<void>;
  selectMultipleVideosHandler: () => Promise<void>;
  resumeVideoSessionHandler: (sessionId: string) => void;
  discardVideoSessionHandler: (sessionId: string) => Promise<void>;
  registerImageActions?: (actions: {
    runFullUpscale: () => Promise<void>;
    runRoiUpscale: () => Promise<void>;
  }) => void;
}) => {
  const t = useTranslation();
  const logit = useLogger();
  const { toast } = useToast();
  const version = useUpscaylVersion();

  // LOCAL STATES
  const [selectedModelId] = useAtom(selectedModelIdAtom);
  const [doubleUpscayl, setDoubleUpscayl] = useAtom(doubleUpscaylAtom);
  const [gpuId, setGpuId] = useAtom(gpuIdAtom);
  const [saveImageAs, setSaveImageAs] = useAtom(saveImageAsAtom);

  const [selectedTab, setSelectedTab] = useAtom(activeTabAtom);
  const [previousTab, setPreviousTab] = useState(0);

  // ATOMIC STATES
  const overwrite = useAtomValue(overwriteAtom);
  const outputPath = useAtomValue(savedOutputPathAtom);
  const [compression, setCompression] = useAtom(compressionAtom);
  const setProgress = useSetAtom(progressAtom);
  const [batchMode, setBatchMode] = useAtom(batchModeAtom);
  const includeSubfolders = useAtomValue(includeSubfoldersAtom);
  const keepGif = useAtomValue(keepGifAtom);
  const multiModelMode = useAtomValue(multiModelModeAtom);
  const selectedCompareModels = useAtomValue(selectedCompareModelsAtom);
  const setMultiModelProgress = useSetAtom(multiModelProgressAtom);
  const setVideoProgress = useSetAtom(videoProgressAtom);
  const videoCodec = useAtomValue(videoCodecAtom);
  const videoContainer = useAtomValue(videoContainerAtom);
  const videoQuality = useAtomValue(videoQualityAtom);
  const videoKeepAudio = useAtomValue(videoKeepAudioAtom);
  const videoIntermediateFormat = useAtomValue(videoIntermediateFormatAtom);
  const videoUseHwEncode = useAtomValue(videoUseHwEncodeAtom);
  const videoDeduplicateFrames = useAtomValue(videoDeduplicateFramesAtom);
  const videoInterpolation = useAtomValue(videoInterpolationAtom);
  const videoResumable = useAtomValue(videoResumableAtom);
  const videoTrimStart = useAtomValue(videoTrimStartAtom);
  const videoTrimEnd = useAtomValue(videoTrimEndAtom);
  const videoBatchPaths = useAtomValue(videoBatchPathsAtom);
  const faceRestore = useAtomValue(faceRestoreAtom);
  const faceRestoreStrength = useAtomValue(faceRestoreStrengthAtom);
  const roiRect = useAtomValue(roiRectAtom);
  const logData = useAtomValue(logAtom);
  const [scale] = useAtom(scaleAtom);
  const noImageProcessing = useAtomValue(noImageProcessingAtom);
  const customWidth = useAtomValue(customWidthAtom);
  const useCustomWidth = useAtomValue(useCustomWidthAtom) && customWidth > 0;
  const tileSize = useAtomValue(tileSizeAtom);
  const threads = useAtomValue(threadsAtom);
  const [showSidebar, setShowSidebar] = useAtom(showSidebarAtom);
  const setUserStats = useSetAtom(userStatsAtom);
  const ttaMode = useAtomValue(ttaModeAtom);
  const [copyMetadata] = useAtom(copyMetadataAtom);
  const setUpscaylPass = useSetAtom(upscaylPassAtom);
  const setBatchProgress = useSetAtom(batchProgressAtom);

  // Never a second GPU job next to the running one.
  const blockWhileProcessing = useProcessingGuard();
  const isProcessing = useAtomValue(isProcessingAtom);

  const videoModelId = useAtomValue(selectedVideoModelIdAtom);
  const videoScale = useAtomValue(videoScaleAtom);
  const differential = useAtomValue(videoDifferentialAtom);
  const setAutoPick = useSetAtom(autoPickAtom);
  const effort = useAtomValue(effortAtom);
  const videoEffort = useAtomValue(videoEffortAtom);
  const setVideoSegments = useSetAtom(videoSegmentsAtom);
  const setWatchSource = useSetAtom(videoWatchSourceAtom);
  const modelName = useModelName();
  const family = useOrcaFamily();
  const store = useStore();

  /**
   * "Automatic" looks at the file and takes a model; a model chosen by name is
   * returned as it is.
   */
  const pictureModel = async (path: string): Promise<string> => {
    if (selectedModelId !== ORCA_AUTO_ID) return String(selectedModelId);
    const analysis = await analyze(path, effort);
    const model = analysis?.suggestedModel ?? fallbackModel(effort);
    const models = analysis ? runningModels(analysis) : [model];
    // When it mixes, the app looks at each picture itself: a failed look here
    // names no model.
    const known = Boolean(analysis) || !effortMixes(effort);
    setAutoPick(known ? { path, models, effort } : null);
    if (known) {
      toast({
        description: t(analysis ? "ORCA.TOOK" : "ORCA.ANALYZE_FAILED", {
          model: models.map((id) => modelName(id)).join(" + "),
        }),
      });
    }
    logit("🧭 Automatic model: ", models.join(", "));
    return model;
  };

  const upscaylHandler = async () => {
    if (blockWhileProcessing()) return;
    logit("🔄 Resetting Upscaled Image Path");
    setUpscaledImagePath("");
    setUpscaledBatchFolderPath("");
    setMultiModelResults([]);
    setMultiModelStopped(false);
    setRoiPreview(null);
    setMultiModelProgress(null);
    setVideoProgress(null);
    setUpscaylPass({ pass: 0, totalPasses: 0 });
    setBatchProgress({ pass: 0, totalPasses: 0, completed: 0, total: 0 });

    const mode = resolveUpscaylMode({
      batchMode,
      doubleUpscayl,
      imagePath,
      batchFolderPath,
      multiModelMode,
      multiModelCount: selectedCompareModels.length,
    });

    if (mode === "invalid") {
      if (
        !batchMode &&
        multiModelMode &&
        imagePath.length > 0 &&
        selectedCompareModels.length < 2
      ) {
        toast({
          description: t("MULTI_MODEL.NEED_TWO_MODELS"),
        });
        logit("🚫 Multi-model compare requires at least 2 models");
        return;
      }
      toast({
        title: t("ERRORS.NO_IMAGE_ERROR.TITLE"),
        description: t("ERRORS.NO_IMAGE_ERROR.DESCRIPTION"),
      });
      logit("🚫 No valid image or folder selected");
      return;
    }

    setProgress(t("APP.PROGRESS.WAIT_TITLE"));

    let model = String(selectedModelId);
    if (mode !== "multi-model") {
      model = await pictureModel(
        mode === "batch" ? batchFolderPath : imagePath,
      );
      // Stopped while the file was looked at.
      if (!store.get(progressAtom)) return;
    }

    if (mode === "batch") {
      window.electron.send<BatchUpscaylPayload>(
        ELECTRON_COMMANDS.FOLDER_UPSCAYL,
        {
          batchFolderPath,
          files: batchFiles.length > 0 ? batchFiles : undefined,
          includeSubfolders,
          outputPath,
          model,
          gpuId: gpuId.length === 0 ? null : gpuId,
          saveImageAs,
          scale,
          noImageProcessing,
          compression: compression.toString(),
          customWidth: customWidth > 0 ? customWidth.toString() : null,
          useCustomWidth,
          tileSize,
          ttaMode,
          copyMetadata,
          doubleUpscale: doubleUpscayl,
          threads: threads ?? undefined,
          faceRestore,
          faceRestoreStrength,
          effort,
        },
      );
      setUserStats((prev) => ({
        ...prev,
        totalUpscayls: prev.totalUpscayls + 1,
        lastUsedAt: new Date().getTime(),
        batchUpscayls: prev.batchUpscayls + 1,
      }));
      logit("🏁 FOLDER_UPSCAYL", doubleUpscayl ? "(DOUBLE)" : "");
      return;
    }

    if (mode === "multi-model") {
      window.electron.send<MultiModelUpscaylPayload>(
        ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL,
        {
          imagePath,
          outputPath,
          models: selectedCompareModels,
          gpuId: gpuId.length === 0 ? null : gpuId,
          saveImageAs,
          scale,
          overwrite,
          noImageProcessing,
          compression: compression.toString(),
          customWidth: customWidth > 0 ? customWidth.toString() : null,
          useCustomWidth,
          tileSize,
          ttaMode,
          copyMetadata,
          doubleUpscale: doubleUpscayl,
          threads: threads ?? undefined,
          faceRestore,
          faceRestoreStrength,
        },
      );
      setUserStats((prev) => ({
        ...prev,
        totalUpscayls: prev.totalUpscayls + 1,
        lastUsedAt: new Date().getTime(),
        imageUpscayls: prev.imageUpscayls + 1,
      }));
      logit("🏁 MULTI_MODEL_UPSCAYL", selectedCompareModels.join(", "));
      return;
    }

    if (mode === "double") {
      // Double Upscayl (single image, two passes)
      window.electron.send<DoubleUpscaylPayload>(
        ELECTRON_COMMANDS.DOUBLE_UPSCAYL,
        {
          imagePath,
          outputPath,
          model,
          gpuId: gpuId.length === 0 ? null : gpuId,
          saveImageAs,
          scale,
          noImageProcessing,
          compression: compression.toString(),
          customWidth: customWidth > 0 ? customWidth.toString() : null,
          useCustomWidth,
          tileSize,
          ttaMode,
          copyMetadata,
          threads: threads ?? undefined,
          faceRestore,
          faceRestoreStrength,
          effort,
        },
      );
      setUserStats((prev) => ({
        ...prev,
        totalUpscayls: prev.totalUpscayls + 1,
        lastUsedAt: new Date().getTime(),
        doubleUpscayls: prev.doubleUpscayls + 1,
        imageUpscayls: prev.imageUpscayls + 1,
      }));
      logit("🏁 DOUBLE_UPSCAYL");
      return;
    }

    // Single Image Upscayl
    window.electron.send<ImageUpscaylPayload>(ELECTRON_COMMANDS.UPSCAYL, {
      imagePath,
      outputPath,
      model,
      gpuId: gpuId.length === 0 ? null : gpuId,
      saveImageAs,
      scale,
      overwrite,
      noImageProcessing,
      compression: compression.toString(),
      customWidth: customWidth > 0 ? customWidth.toString() : null,
      useCustomWidth,
      tileSize,
      ttaMode,
      copyMetadata,
      threads: threads ?? undefined,
      faceRestore,
      faceRestoreStrength,
      effort,
    });
    setUserStats((prev) => ({
      ...prev,
      totalUpscayls: prev.totalUpscayls + 1,
      lastUsedAt: new Date().getTime(),
      imageUpscayls: prev.imageUpscayls + 1,
    }));
    logit("🏁 UPSCAYL");
  };

  const roiUpscaleHandler = async () => {
    if (blockWhileProcessing()) return;
    if (!imagePath) {
      toast({
        title: t("ERRORS.NO_IMAGE_ERROR.TITLE"),
        description: t("ERRORS.NO_IMAGE_ERROR.DESCRIPTION"),
      });
      return;
    }
    if (!roiRect) {
      toast({ description: t("ROI.NO_REGION_ERROR") });
      return;
    }
    setUpscaledImagePath("");
    setMultiModelResults([]);
    setRoiPreview(null);
    setProgress(t("APP.PROGRESS.WAIT_TITLE"));

    const targetModels =
      multiModelMode && selectedCompareModels.length > 0
        ? selectedCompareModels
        : [await pictureModel(imagePath)];
    if (!store.get(progressAtom)) return;

    window.electron.send<RoiUpscaylPayload>(ELECTRON_COMMANDS.ROI_UPSCAYL, {
      imagePath,
      outputPath: outputPath || "",
      roi: roiRect,
      models: targetModels,
      scale,
      gpuId: gpuId.length === 0 ? null : gpuId,
      saveImageAs,
      compression: compression.toString(),
      customWidth: customWidth > 0 ? customWidth.toString() : null,
      useCustomWidth,
      tileSize,
      ttaMode,
      doubleUpscale: doubleUpscayl,
      threads: threads ?? undefined,
      faceRestore,
      faceRestoreStrength,
      // Compared models run without it; no selector is shown for them.
      effort: multiModelMode ? undefined : effort,
    });
    logit("✂️ ROI_UPSCAYL", JSON.stringify({ roiRect, targetModels }));
  };

  useEffect(() => {
    if (registerImageActions) {
      registerImageActions({
        runFullUpscale: upscaylHandler,
        runRoiUpscale: roiUpscaleHandler,
      });
    }
  });

  /** Text that is no time must not silently process the whole video. */
  const hasInvalidTrim = (): boolean => {
    const invalid = [videoTrimStart, videoTrimEnd].some(
      (text) => text.trim() !== "" && parseTimeInput(text) === null,
    );
    if (invalid) toast({ description: t("VIDEO_UPSCAYL.TRIM_INVALID") });
    return invalid;
  };

  const upscaylVideoHandler = async (overrides?: {
    trimStartSeconds?: number | null;
    trimEndSeconds?: number | null;
    resumable?: boolean;
  }) => {
    if (blockWhileProcessing()) return;
    if (!videoPath) {
      toast({
        title: t("ERRORS.NO_IMAGE_ERROR.TITLE"),
        description: t("VIDEO_UPSCAYL.NO_VIDEO_SELECTED"),
      });
      return;
    }

    if (!outputPath) {
      toast({
        title: t("ERRORS.NO_OUTPUT_FOLDER_ERROR.TITLE"),
        description: t("VIDEO_UPSCAYL.NO_OUTPUT_FOLDER"),
      });
      return;
    }

    if (!overrides && hasInvalidTrim()) return;

    const parsedTrimStart =
      overrides?.trimStartSeconds !== undefined
        ? overrides.trimStartSeconds
        : parseTimeInput(videoTrimStart);
    const parsedTrimEnd =
      overrides?.trimEndSeconds !== undefined
        ? overrides.trimEndSeconds
        : parseTimeInput(videoTrimEnd);
    const useResumable =
      overrides?.resumable !== undefined ? overrides.resumable : videoResumable;

    setUpscaledImagePath("");
    setUpscaledBatchFolderPath("");
    setMultiModelResults([]);
    setMultiModelProgress(null);
    setVideoDoneInfo(null);
    setBatchVideoResults([]);
    setVideoProgress({
      stage: "preparing",
      stageIndex: 1,
      totalStages: videoInterpolation > 1 ? 4 : 3,
      percent: 0,
      completedFrames: 0,
      totalFrames: videoInfo?.estimatedFrames ?? 0,
      chunk: 0,
      totalChunks: 0,
      message: t("APP.PROGRESS.WAIT_TITLE"),
    });
    setProgress(t("APP.PROGRESS.WAIT_TITLE"));
    setVideoSegments([]);
    setWatchSource({ path: videoPath, offset: parsedTrimStart ?? 0 });

    window.electron.send<VideoUpscaylPayload>(ELECTRON_COMMANDS.UPSCAYL_VIDEO, {
      videoPath,
      outputPath,
      model: videoModelId,
      gpuId: gpuId.length === 0 ? null : gpuId,
      saveImageAs,
      scale: videoScale,
      compression: compression.toString(),
      customWidth: customWidth > 0 ? customWidth.toString() : null,
      useCustomWidth,
      tileSize,
      ttaMode,
      threads: threads ?? undefined,
      videoCodec,
      videoContainer,
      videoQuality,
      keepAudio: videoKeepAudio,
      keepGif,
      intermediateFormat: videoIntermediateFormat,
      useHardwareEncoding: videoUseHwEncode,
      deduplicateFrames: videoDeduplicateFrames,
      frameInterpolation: videoInterpolation,
      interpolationEngine: "auto",
      differential,
      effort: videoEffort,
      trimStartSeconds: parsedTrimStart,
      trimEndSeconds: parsedTrimEnd,
      resumable: useResumable,
    });

    setUserStats((prev) => ({
      ...prev,
      totalUpscayls: prev.totalUpscayls + 1,
      lastUsedAt: new Date().getTime(),
    }));
    logit("🏁 UPSCAYL_VIDEO");
  };

  const batchVideoHandler = async () => {
    if (blockWhileProcessing()) return;
    if (videoBatchPaths.length === 0) {
      toast({
        title: t("ERRORS.NO_IMAGE_ERROR.TITLE"),
        description: t("VIDEO_UPSCAYL.NO_VIDEO_SELECTED"),
      });
      return;
    }

    if (!outputPath) {
      toast({
        title: t("ERRORS.NO_OUTPUT_FOLDER_ERROR.TITLE"),
        description: t("VIDEO_UPSCAYL.NO_OUTPUT_FOLDER"),
      });
      return;
    }

    setUpscaledImagePath("");
    setUpscaledBatchFolderPath("");
    setMultiModelResults([]);
    setMultiModelProgress(null);
    setVideoDoneInfo(null);
    setBatchVideoResults([]);
    setVideoProgress({
      stage: "preparing",
      stageIndex: 1,
      totalStages: videoInterpolation > 1 ? 4 : 3,
      percent: 0,
      completedFrames: 0,
      totalFrames: 0,
      chunk: 0,
      totalChunks: 0,
      message: t("APP.PROGRESS.WAIT_TITLE"),
    });
    setProgress(t("APP.PROGRESS.WAIT_TITLE"));
    // Each video of the batch names itself while it runs.
    setVideoSegments([]);
    setWatchSource({ path: "", offset: 0 });

    window.electron.send<BatchVideoUpscaylPayload>(
      ELECTRON_COMMANDS.BATCH_VIDEO_UPSCAYL,
      {
        videoPaths: videoBatchPaths,
        outputPath,
        model: videoModelId,
        gpuId: gpuId.length === 0 ? null : gpuId,
        saveImageAs,
        scale: videoScale,
        compression: compression.toString(),
        customWidth: customWidth > 0 ? customWidth.toString() : null,
        useCustomWidth,
        tileSize,
        ttaMode,
        threads: threads ?? undefined,
        videoCodec,
        videoContainer,
        videoQuality,
        keepAudio: videoKeepAudio,
        keepGif,
        intermediateFormat: videoIntermediateFormat,
        useHardwareEncoding: videoUseHwEncode,
        deduplicateFrames: videoDeduplicateFrames,
        frameInterpolation: videoInterpolation,
        interpolationEngine: "auto",
        differential,
        effort: videoEffort,
        resumable: videoResumable,
      },
    );

    setUserStats((prev) => ({
      ...prev,
      totalUpscayls: prev.totalUpscayls + 1,
      lastUsedAt: new Date().getTime(),
    }));
    logit("🏁 BATCH_VIDEO_UPSCAYL", String(videoBatchPaths.length));
  };

  const [modelManagerOpen, setModelManagerOpen] = useState(false);
  const [queueDrawerOpen, setQueueDrawerOpen] = useState(false);
  const [queueSnapshot, setQueueSnapshot] = useState<QueueSnapshot>({
    jobs: [],
    isRunning: false,
    isPaused: false,
  });

  useEffect(() => {
    window.electron
      .invoke(ELECTRON_COMMANDS.QUEUE_GET)
      .then((snap: QueueSnapshot) => {
        if (snap) setQueueSnapshot(snap);
      })
      .catch(() => {});
    const unsub = window.electron.on(
      ELECTRON_COMMANDS.QUEUE_UPDATE,
      (_, snap: QueueSnapshot) => {
        if (snap) setQueueSnapshot(snap);
      },
    );
    return () => {
      if (typeof unsub === "function") unsub();
    };
  }, []);

  const queueSummary = summarizeQueue(queueSnapshot.jobs);

  const enqueueImageJobHandler = async () => {
    const mode = resolveUpscaylMode({
      batchMode,
      doubleUpscayl,
      imagePath,
      batchFolderPath,
      multiModelMode,
      multiModelCount: selectedCompareModels.length,
    });
    if (mode === "invalid" || !outputPath) {
      toast({
        title: t("ERRORS.NO_IMAGE_ERROR.TITLE"),
        description: !outputPath
          ? t("APP.SCALE_SELECTION.NO_OUTPUT_FOLDER_ALERT")
          : t("ERRORS.NO_IMAGE_ERROR.DESCRIPTION"),
      });
      return;
    }

    const jobModel = (id: string) => modelName(id, true, effort);
    const model =
      mode === "multi-model"
        ? String(selectedModelId)
        : await pictureModel(mode === "batch" ? batchFolderPath : imagePath);

    let label = "";
    let detail = "";
    let payload: any;

    if (mode === "batch") {
      label = getFilenameFromPath(batchFolderPath) || batchFolderPath;
      detail = `${jobModel(model)} · ${scale}x · ${saveImageAs.toUpperCase()}`;
      payload = {
        batchFolderPath,
        files: batchFiles.length > 0 ? batchFiles : undefined,
        includeSubfolders,
        outputPath,
        model,
        gpuId: gpuId.length === 0 ? null : gpuId,
        saveImageAs,
        scale,
        noImageProcessing,
        compression: compression.toString(),
        customWidth: customWidth > 0 ? customWidth.toString() : null,
        useCustomWidth,
        tileSize,
        ttaMode,
        copyMetadata,
        doubleUpscale: doubleUpscayl,
        threads: threads ?? undefined,
        faceRestore,
        faceRestoreStrength,
        effort,
      } as BatchUpscaylPayload;
    } else if (mode === "multi-model") {
      label = getFilenameFromPath(imagePath);
      detail = `${selectedCompareModels.length} models · ${scale}x`;
      payload = {
        imagePath,
        outputPath,
        models: selectedCompareModels,
        gpuId: gpuId.length === 0 ? null : gpuId,
        saveImageAs,
        scale,
        overwrite,
        noImageProcessing,
        compression: compression.toString(),
        customWidth: customWidth > 0 ? customWidth.toString() : null,
        useCustomWidth,
        tileSize,
        ttaMode,
        copyMetadata,
        doubleUpscale: doubleUpscayl,
        threads: threads ?? undefined,
        faceRestore,
        faceRestoreStrength,
      } as MultiModelUpscaylPayload;
    } else {
      label = getFilenameFromPath(imagePath);
      detail = `${jobModel(model)} · ${scale}x${mode === "double" ? " (×2)" : ""}`;
      payload = {
        imagePath,
        outputPath,
        model,
        gpuId: gpuId.length === 0 ? null : gpuId,
        saveImageAs,
        scale,
        overwrite,
        noImageProcessing,
        compression: compression.toString(),
        customWidth: customWidth > 0 ? customWidth.toString() : null,
        useCustomWidth,
        tileSize,
        ttaMode,
        copyMetadata,
        threads: threads ?? undefined,
        faceRestore,
        faceRestoreStrength,
        effort,
      };
    }

    const snap: QueueSnapshot = await window.electron.invoke(
      ELECTRON_COMMANDS.QUEUE_ADD,
      {
        type: getQueueJobType(mode),
        label,
        detail,
        payload,
      },
    );
    if (snap) setQueueSnapshot(snap);
    toast({
      description: t("JOB_QUEUE.ADDED_TOAST", { label }),
    });
  };

  const enqueueVideoJobHandler = async () => {
    if (!videoPath || !outputPath) {
      toast({
        description: !videoPath
          ? t("VIDEO_UPSCAYL.NO_VIDEO_SELECTED")
          : t("VIDEO_UPSCAYL.NO_OUTPUT_FOLDER"),
      });
      return;
    }
    if (hasInvalidTrim()) return;
    const label = getFilenameFromPath(videoPath);
    const detail = `${modelName(shownVideoModel(videoModelId, family), false, effortFor(videoPath, keepGif, videoEffort))} · ${videoScale}x · ${videoContainer.toUpperCase()}${
      videoInterpolation > 1 ? ` · ${videoInterpolation}x FPS` : ""
    }`;
    const payload: VideoUpscaylPayload = {
      videoPath,
      outputPath,
      model: videoModelId,
      gpuId: gpuId.length === 0 ? null : gpuId,
      saveImageAs,
      scale: videoScale,
      compression: compression.toString(),
      customWidth: customWidth > 0 ? customWidth.toString() : null,
      useCustomWidth,
      tileSize,
      ttaMode,
      threads: threads ?? undefined,
      videoCodec,
      videoContainer,
      videoQuality,
      keepAudio: videoKeepAudio,
      keepGif,
      intermediateFormat: videoIntermediateFormat,
      useHardwareEncoding: videoUseHwEncode,
      deduplicateFrames: videoDeduplicateFrames,
      frameInterpolation: videoInterpolation,
      interpolationEngine: "auto",
      differential,
      effort: videoEffort,
      trimStartSeconds: parseTimeInput(videoTrimStart),
      trimEndSeconds: parseTimeInput(videoTrimEnd),
      resumable: videoResumable,
    };
    const snap: QueueSnapshot = await window.electron.invoke(
      ELECTRON_COMMANDS.QUEUE_ADD,
      {
        type: "video",
        label,
        detail,
        payload,
      },
    );
    if (snap) setQueueSnapshot(snap);
    toast({
      description: t("JOB_QUEUE.ADDED_TOAST", { label }),
    });
  };

  return (
    <>
      {/* TOP LOGO WHEN SIDEBAR IS HIDDEN */}
      {!showSidebar && <UpscaylLogo />}

      <SidebarToggleButton
        showSidebar={showSidebar}
        setShowSidebar={setShowSidebar}
      />

      <div
        className={`relative flex h-screen min-w-[350px] max-w-[350px] flex-col bg-base-100 ${showSidebar ? "" : "hidden"}`}
      >
        <button
          className="absolute -right-0 top-1/2 z-50 -translate-y-1/2 translate-x-1/2 rounded-full bg-base-100 p-4"
          onClick={() => setShowSidebar((prev) => !prev)}
        >
          <ChevronLeftIcon />
        </button>

        {window.electron.platform === "mac" && (
          <div className="mac-titlebar pt-8"></div>
        )}

        <Header version={version} />

        <NewsModal />

        <Tabs
          selectedTab={selectedTab}
          setSelectedTab={(tab) => {
            // Settings goes back to the tab it was opened from.
            if (selectedTab !== 2) setPreviousTab(selectedTab);
            setSelectedTab(tab);
          }}
          locked={isProcessing}
          onOpenModelManager={() => setModelManagerOpen(true)}
          onOpenQueue={() => setQueueDrawerOpen(true)}
          queueActiveCount={queueSummary.pending + queueSummary.running}
        />

        {selectedTab === 0 && (
          <UpscaylSteps
            selectImageHandler={selectImageHandler}
            selectFolderHandler={selectFolderHandler}
            selectComicHandler={selectComicHandler}
            upscaylHandler={upscaylHandler}
            roiUpscaleHandler={roiUpscaleHandler}
            enqueueImageJobHandler={enqueueImageJobHandler}
            batchMode={batchMode}
            setBatchMode={setBatchMode}
            imagePath={imagePath}
            doubleUpscayl={doubleUpscayl}
            setDoubleUpscayl={setDoubleUpscayl}
            dimensions={dimensions}
            batchFolderPath={batchFolderPath}
            batchFiles={batchFiles}
            setGpuId={setGpuId}
            setSaveImageAs={setSaveImageAs}
          />
        )}

        {selectedTab === 1 && (
          <VideoTab
            videoPath={videoPath}
            videoInfo={videoInfo}
            ffmpegStatus={ffmpegStatus}
            setFfmpegStatus={setFfmpegStatus}
            videoSessions={videoSessions}
            selectVideoHandler={selectVideoHandler}
            selectMultipleVideosHandler={selectMultipleVideosHandler}
            upscaylVideoHandler={upscaylVideoHandler}
            batchVideoHandler={batchVideoHandler}
            enqueueVideoJobHandler={enqueueVideoJobHandler}
            resumeVideoSessionHandler={resumeVideoSessionHandler}
            discardVideoSessionHandler={discardVideoSessionHandler}
          />
        )}

        {selectedTab === 2 && (
          <div className="fixed inset-0 z-[100] h-screen w-screen overflow-hidden bg-base-300">
            <SettingsTab
              batchMode={batchMode}
              compression={compression}
              setCompression={setCompression}
              gpuId={gpuId}
              setGpuId={setGpuId}
              saveImageAs={saveImageAs}
              setSaveImageAs={setSaveImageAs}
              logData={logData}
              onClose={() => setSelectedTab(previousTab)}
            />
          </div>
        )}
        <Footer />
      </div>

      <ModelManagerDialog
        open={modelManagerOpen}
        onClose={() => setModelManagerOpen(false)}
      />

      <JobQueueDrawer
        open={queueDrawerOpen}
        onClose={() => setQueueDrawerOpen(false)}
        snapshot={queueSnapshot}
        onRefresh={setQueueSnapshot}
      />
    </>
  );
};

export default Sidebar;
