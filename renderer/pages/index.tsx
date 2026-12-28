"use client";
import { useState, useEffect, useCallback, useRef } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import { customModelIdsAtom } from "../atoms/models-list-atom";
import {
  activeTabAtom,
  batchModeAtom,
  savedOutputPathAtom,
  progressAtom,
  rememberOutputFolderAtom,
  userStatsAtom,
  upscaylPassAtom,
  batchProgressAtom,
  multiModelProgressAtom,
  videoProgressAtom,
  videoBatchModeAtom,
  videoBatchPathsAtom,
  roiRectAtom,
  roiModeAtom,
  multiModelModeAtom,
  videoSegmentsAtom,
  videoWatchSourceAtom,
} from "../atoms/user-settings-atom";
import useLogger from "../components/hooks/use-logger";
import { useToast } from "@/components/ui/use-toast";
import { ToastAction } from "@/components/ui/toast";
import UpscaylSVGLogo from "@/components/icons/upscayl-logo-svg";
import { translationAtom } from "@/atoms/translations-atom";
import Sidebar from "@/components/sidebar";
import MainContent from "@/components/main-content";
import { isComicArchive } from "@common/batch-folder-helpers";
import getDirectoryFromPath from "@common/get-directory-from-path";
import { FEATURE_FLAGS } from "@common/feature-flags";
import {
  BatchVideoDonePayload,
  BatchVideoItemResult,
  BatchVideoProgressInfo,
  FfmpegStatus,
  MultiModelDonePayload,
  MultiModelProgressInfo,
  MultiModelResult,
  RoiUpscaylDonePayload,
  VideoDoneInfo,
  VideoMediaInfo,
  VideoProgressInfo,
  VideoSegment,
  VideoSessionManifest,
} from "@common/types/types";
import { ImageFormat, VALID_IMAGE_FORMATS } from "@/lib/valid-formats";
import { OpenedPath, resolveOpenedPaths } from "@common/open-paths";
import { initCustomModels } from "@/components/hooks/use-custom-models";
import { OnboardingDialog } from "@/components/main-content/onboarding-dialog";
import useSystemInfo from "@/components/hooks/use-system-info";
import useProcessingGuard from "@/components/hooks/use-processing-guard";
import addToAverage from "@common/average-duration";

const Home = () => {
  const t = useAtomValue(translationAtom);
  const logit = useLogger();
  const { toast } = useToast();
  const { systemInfo } = useSystemInfo();

  initCustomModels();

  const [isLoading, setIsLoading] = useState(true);
  const [imagePath, setImagePath] = useState("");
  const [videoPath, setVideoPath] = useState("");
  const [videoInfo, setVideoInfo] = useState<VideoMediaInfo | null>(null);
  const [videoDoneInfo, setVideoDoneInfo] = useState<VideoDoneInfo | null>(
    null,
  );
  const [batchVideoResults, setBatchVideoResults] = useState<
    BatchVideoItemResult[]
  >([]);
  const [videoSessions, setVideoSessions] = useState<VideoSessionManifest[]>(
    [],
  );
  const [ffmpegStatus, setFfmpegStatus] = useState<FfmpegStatus | null>(null);
  const [upscaledImagePath, setUpscaledImagePath] = useState("");
  const [multiModelResults, setMultiModelResults] = useState<
    MultiModelResult[]
  >([]);
  const [multiModelStopped, setMultiModelStopped] = useState(false);
  const [roiPreview, setRoiPreview] = useState<RoiUpscaylDonePayload | null>(
    null,
  );
  const imageActionsRef = useRef<{
    runFullUpscale: () => Promise<void>;
    runRoiUpscale: () => Promise<void>;
  }>({
    runFullUpscale: async () => {},
    runRoiUpscale: async () => {},
  });
  const setRoiRect = useSetAtom(roiRectAtom);
  const [dimensions, setDimensions] = useState({
    width: null,
    height: null,
  });
  const [activeTab, setActiveTab] = useAtom(activeTabAtom);
  const setOutputPath = useSetAtom(savedOutputPathAtom);
  const rememberOutputFolder = useAtomValue(rememberOutputFolderAtom);
  const [batchMode, setBatchMode] = useAtom(batchModeAtom);
  const setMultiModelMode = useSetAtom(multiModelModeAtom);
  const setRoiMode = useSetAtom(roiModeAtom);
  const blockWhileProcessing = useProcessingGuard();
  const [batchFolderPath, setBatchFolderPath] = useState("");
  const [batchFiles, setBatchFiles] = useState<string[]>([]);
  const [upscaledBatchFolderPath, setUpscaledBatchFolderPath] = useState("");
  const setProgress = useSetAtom(progressAtom);
  const setUpscaylPass = useSetAtom(upscaylPassAtom);
  const setBatchProgress = useSetAtom(batchProgressAtom);
  const setMultiModelProgress = useSetAtom(multiModelProgressAtom);
  const setVideoProgress = useSetAtom(videoProgressAtom);
  const setVideoBatchMode = useSetAtom(videoBatchModeAtom);
  const setVideoBatchPaths = useSetAtom(videoBatchPathsAtom);
  const setModelIds = useSetAtom(customModelIdsAtom);
  const setUserStats = useSetAtom(userStatsAtom);
  const setVideoSegments = useSetAtom(videoSegmentsAtom);
  const setWatchSource = useSetAtom(videoWatchSourceAtom);

  const refreshVideoSessions = useCallback(async () => {
    try {
      const sessions: VideoSessionManifest[] = await window.electron.invoke(
        ELECTRON_COMMANDS.LIST_VIDEO_SESSIONS,
      );
      setVideoSessions(Array.isArray(sessions) ? sessions : []);
    } catch {
      setVideoSessions([]);
    }
  }, []);

  // Check FFmpeg / FFprobe readiness and resumable sessions when opening the Video tab
  useEffect(() => {
    if (activeTab !== 1) return;
    let cancelled = false;
    window.electron
      .invoke(ELECTRON_COMMANDS.CHECK_FFMPEG)
      .then((status: FfmpegStatus) => {
        if (!cancelled) setFfmpegStatus(status);
      })
      .catch(() => {});
    refreshVideoSessions();
    return () => {
      cancelled = true;
    };
  }, [activeTab, refreshVideoSessions]);

  const loadVideoPath = useCallback(
    async (path: string) => {
      if (!path || blockWhileProcessing()) return;
      logit("🎬 Selected Video Path: ", path);
      setVideoPath(path);
      setVideoDoneInfo(null);
      setBatchVideoResults([]);
      setVideoInfo(null);
      const dirname = getDirectoryFromPath(path);
      logit("📁 Selected Video Directory: ", dirname);
      if (!FEATURE_FLAGS.APP_STORE_BUILD) {
        if (!rememberOutputFolder) {
          setOutputPath(dirname);
        }
      }
      try {
        const info: VideoMediaInfo | null = await window.electron.invoke(
          ELECTRON_COMMANDS.GET_VIDEO_INFO,
          path,
        );
        setVideoInfo(info);
        if (info) {
          logit("🎞 Video Metadata: ", JSON.stringify(info));
        }
      } catch (err) {
        logit("⚠️ Could not probe video metadata: ", err);
      }
    },
    [logit, rememberOutputFolder, setOutputPath, blockWhileProcessing],
  );

  const selectImageHandler = async () => {
    if (blockWhileProcessing()) return;
    const path = await window.electron.invoke(ELECTRON_COMMANDS.SELECT_FILE);
    if (path !== null) loadImagePath(path);
  };

  const selectVideoHandler = async () => {
    if (blockWhileProcessing()) return;
    const path = await window.electron.invoke(ELECTRON_COMMANDS.SELECT_VIDEO);
    if (path === null) return;
    await loadVideoPath(path);
  };

  const selectMultipleVideosHandler = async () => {
    if (blockWhileProcessing()) return;
    const paths: string[] | null = await window.electron.invoke(
      ELECTRON_COMMANDS.SELECT_VIDEOS,
    );
    if (!paths || paths.length === 0) return;
    addBatchVideos(paths);
  };

  const addBatchVideos = (paths: string[]) => {
    if (blockWhileProcessing()) return;
    setVideoBatchMode(true);
    setBatchVideoResults([]);
    setVideoDoneInfo(null);
    setVideoBatchPaths((prev) => {
      const merged = [...prev];
      for (const p of paths) {
        if (!merged.includes(p)) merged.push(p);
      }
      return merged;
    });
    if (!FEATURE_FLAGS.APP_STORE_BUILD && !rememberOutputFolder) {
      setOutputPath(getDirectoryFromPath(paths[0]));
    }
  };

  const resumeVideoSessionHandler = (sessionId: string) => {
    if (blockWhileProcessing()) return;
    setVideoDoneInfo(null);
    setBatchVideoResults([]);
    setVideoProgress({
      stage: "preparing",
      stageIndex: 1,
      totalStages: 3,
      percent: 0,
      completedFrames: 0,
      totalFrames: 0,
      chunk: 0,
      totalChunks: 0,
      message: t("APP.PROGRESS.WAIT_TITLE"),
      sessionId,
    });
    setProgress(t("APP.PROGRESS.WAIT_TITLE"));
    const session = videoSessions.find((s) => s.sessionId === sessionId);
    setVideoSegments([]);
    setWatchSource({
      path: session?.inputVideo ?? "",
      offset: session?.trimStartSeconds ?? 0,
    });
    window.electron.send(ELECTRON_COMMANDS.RESUME_VIDEO_SESSION, sessionId);
    logit("▶️ RESUME_VIDEO_SESSION: ", sessionId);
  };

  const discardVideoSessionHandler = async (sessionId: string) => {
    await window.electron.invoke(
      ELECTRON_COMMANDS.DISCARD_VIDEO_SESSION,
      sessionId,
    );
    await refreshVideoSessions();
  };

  const resetVideoHandler = () => {
    if (blockWhileProcessing()) return;
    setVideoPath("");
    setVideoInfo(null);
    setVideoDoneInfo(null);
    setBatchVideoResults([]);
    setVideoProgress(null);
  };

  const loadBatch = (path: string, files: string[] = []) => {
    if (blockWhileProcessing()) return;
    resetImagePaths();
    logit("🖼 Selected Batch Path: ", path);
    setBatchFolderPath(path);
    setBatchFiles(files);
    if (!rememberOutputFolder) {
      setOutputPath(isComicArchive(path) ? getDirectoryFromPath(path) : path);
    }
  };

  const selectFolderHandler = async () => {
    if (blockWhileProcessing()) return;
    const path = await window.electron.invoke(ELECTRON_COMMANDS.SELECT_FOLDER);
    if (path !== null) loadBatch(path);
    else logit("🚫 Folder selection cancelled");
  };

  const selectComicHandler = async () => {
    if (blockWhileProcessing()) return;
    const path = await window.electron.invoke(ELECTRON_COMMANDS.SELECT_COMIC);
    if (path) loadBatch(path);
  };

  const loadImagePath = (path: string) => {
    if (blockWhileProcessing()) return;
    resetImagePaths();
    logit("🖼 Selected Image Path: ", path);
    setImagePath(path);
    if (!FEATURE_FLAGS.APP_STORE_BUILD && !rememberOutputFolder) {
      setOutputPath(getDirectoryFromPath(path));
    }
    validateImagePath(path);
  };

  /** Show files that were dropped or opened from Explorer. */
  const openPaths = (items: OpenedPath[], keepVideoTab = false) => {
    if (items.length === 0 || blockWhileProcessing()) return;
    const selection = resolveOpenedPaths(items);
    if (selection.kind === "videos") {
      setActiveTab(1);
      setVideoBatchMode(selection.paths.length > 1);
      if (selection.paths.length === 1) loadVideoPath(selection.paths[0]);
      else addBatchVideos(selection.paths);
      return;
    }
    if (keepVideoTab && activeTab === 1) {
      toast({
        title: t("VIDEO_UPSCAYL.DROP_TITLE"),
        description: t("VIDEO_UPSCAYL.DROP_DESCRIPTION"),
      });
      return;
    }
    if (selection.kind === "invalid") {
      resetImagePaths();
      toast({
        title: t("ERRORS.INVALID_IMAGE_ERROR.TITLE"),
        description: t("ERRORS.INVALID_IMAGE_ERROR.ADDITIONAL_DESCRIPTION"),
      });
      return;
    }
    setActiveTab(0);
    if (selection.kind === "image") {
      setBatchMode(false);
      loadImagePath(selection.path);
      return;
    }
    setBatchMode(true);
    setMultiModelMode(false);
    setRoiMode(false);
    loadBatch(selection.folder, selection.files);
  };

  const validateImagePath = (path: string) => {
    if (path.length > 0) {
      logit("🖼 imagePath: ", path);
      const extension = path.split(".").pop().toLowerCase() as ImageFormat;
      logit("🔤 Extension: ", extension);
      if (!VALID_IMAGE_FORMATS.includes(extension)) {
        toast({
          title: t("ERRORS.INVALID_IMAGE_ERROR.TITLE"),
          description: t("ERRORS.INVALID_IMAGE_ERROR.DESCRIPTION"),
        });
        resetImagePaths();
      }
    } else {
      resetImagePaths();
    }
  };

  const tRef = useRef(t);
  tRef.current = t;
  const openPathsRef = useRef(openPaths);
  openPathsRef.current = openPaths;
  const batchModeRef = useRef(batchMode);
  batchModeRef.current = batchMode;

  /** Show progress of the running job. Ignored when no job is running. */
  const updateProgress = (text: string) => {
    setProgress((current) => (current && text) || current);
  };

  const recordDuration = () => {
    setUserStats((prev) => {
      const duration = new Date().getTime() - prev.lastUsedAt;
      return {
        ...prev,
        lastUpscaylDuration: duration,
        averageUpscaylTime: addToAverage(
          prev.averageUpscaylTime,
          prev.totalUpscayls,
          duration,
        ),
      };
    });
  };

  // ELECTRON EVENT LISTENERS
  // Registered once, so changing values are read through refs.
  useEffect(() => {
    const t: typeof tRef.current = (...args) => tRef.current(...args);
    const unsubscribers: Array<() => void> = [];
    const listen = (command: string, handler: (...args: any[]) => void) => {
      const unsubscribe = window.electron.on(command, handler);
      if (typeof unsubscribe === "function") unsubscribers.push(unsubscribe);
    };
    const handleErrors = (data: string) => {
      if (data.includes("Invalid GPU")) {
        toast({
          title: t("ERRORS.GPU_ERROR.TITLE"),
          description: t("ERRORS.GPU_ERROR.DESCRIPTION", { data }),
          action: (
            <div className="flex flex-col gap-2">
              <ToastAction
                altText={t("ERRORS.COPY_ERROR.TITLE")}
                onClick={() => {
                  navigator.clipboard.writeText(data);
                }}
              >
                {t("ERRORS.COPY_ERROR.TITLE")}
              </ToastAction>
              <a href="https://github.com/yu7783/Upscayl-Next#readme" target="_blank">
                <ToastAction altText={t("ERRORS.OPEN_DOCS_TITLE")}>
                  {t("ERRORS.OPEN_DOCS_BUTTON_TITLE")}
                </ToastAction>
              </a>
            </div>
          ),
        });
        resetImagePaths();
      } else if (
        /\b(read|write)\b/i.test(data) &&
        (data.toLowerCase().includes("error") ||
          data.toLowerCase().includes("failed") ||
          data.toLowerCase().includes("cannot"))
      ) {
        if (batchModeRef.current) return;
        toast({
          title: t("ERRORS.READ_WRITE_ERROR.TITLE"),
          description: t("ERRORS.READ_WRITE_ERROR.DESCRIPTION", { data }),
          action: (
            <div className="flex flex-col gap-2">
              <ToastAction
                altText="Copy Error"
                onClick={() => {
                  navigator.clipboard.writeText(data);
                }}
              >
                {t("ERRORS.COPY_ERROR.TITLE")}
              </ToastAction>
              <a href="https://github.com/yu7783/Upscayl-Next#readme" target="_blank">
                <ToastAction altText={t("ERRORS.OPEN_DOCS_TITLE")}>
                  {t("ERRORS.OPEN_DOCS_BUTTON_TITLE")}
                </ToastAction>
              </a>
            </div>
          ),
        });
        resetImagePaths();
      } else if (data.includes("tile size")) {
        toast({
          title: t("ERRORS.TILE_SIZE_ERROR.TITLE"),
          description: t("ERRORS.TILE_SIZE_ERROR.DESCRIPTION", { data }),
        });
        resetImagePaths();
      } else if (data.includes("uncaughtException")) {
        toast({
          title: t("ERRORS.EXCEPTION_ERROR.TITLE"),
          description: t("ERRORS.EXCEPTION_ERROR.DESCRIPTION"),
        });
        resetImagePaths();
      }
    };
    // LOG
    listen(ELECTRON_COMMANDS.LOG, (_, data: string) => {
      logit(`🎒 BACKEND REPORTED: `, data);
    });
    // SCALING AND CONVERTING
    listen(
      ELECTRON_COMMANDS.SCALING_AND_CONVERTING,
      (_, data: string) => {
        updateProgress(t("APP.PROGRESS.PROCESSING_TITLE"));
      },
    );
    // UPSCAYL WARNING
    listen(ELECTRON_COMMANDS.UPSCAYL_WARNING, (_, data: string) => {
      toast({
        title: t("WARNING.GENERIC_WARNING.TITLE"),
        description: data,
      });
    });
    // METADATA ERROR
    listen(ELECTRON_COMMANDS.METADATA_ERROR, (_, data: string) => {
      toast({
        title: t("ERRORS.METADATA_ERROR.TITLE"),
        description: data,
      });
    });
    // UPSCAYL ERROR
    listen(ELECTRON_COMMANDS.UPSCAYL_ERROR, (_, data: string) => {
      toast({
        title: t("ERRORS.GENERIC_ERROR.TITLE"),
        description: data,
      });
      setProgress("");
      setVideoProgress(null);
      setMultiModelProgress(null);
      setUpscaylPass({ pass: 0, totalPasses: 0 });
      setBatchProgress({ pass: 0, totalPasses: 0, completed: 0, total: 0 });
    });
    // STOPPED
    listen(ELECTRON_COMMANDS.STOPPED, () => {
      setProgress("");
      setVideoProgress(null);
      setMultiModelProgress(null);
      setUpscaylPass({ pass: 0, totalPasses: 0 });
      setBatchProgress({ pass: 0, totalPasses: 0, completed: 0, total: 0 });
      refreshVideoSessions();
      logit("🛑 Operation stopped");
    });
    // UPSCAYL PROGRESS
    listen(
      ELECTRON_COMMANDS.UPSCAYL_PROGRESS,
      (_, data: string) => {
        if (data.length > 0 && data.length < 10) {
          updateProgress(data);
        } else if (data.includes("converting")) {
          updateProgress(t("APP.PROGRESS.SCALING_CONVERTING_TITLE"));
        } else if (data.includes("Successful")) {
          updateProgress(t("APP.PROGRESS.SUCCESS_TITLE"));
        }
        handleErrors(data);
        logit(`🚧 UPSCAYL_PROGRESS: `, data);
      },
    );
    // MULTI-MODEL PROGRESS
    listen(
      ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_PROGRESS,
      (_, data: MultiModelProgressInfo) => {
        setMultiModelProgress(data);
        updateProgress(`${data.overallPercent}%`);
        logit(`🔀 MULTI_MODEL_PROGRESS: `, JSON.stringify(data));
      },
    );
    // MULTI-MODEL SINGLE RESULT (incremental)
    listen(
      ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_RESULT,
      (_, result: MultiModelResult) => {
        setMultiModelResults((prev) => {
          const exists = prev.some((r) => r.modelId === result.modelId);
          return exists
            ? prev.map((r) => (r.modelId === result.modelId ? result : r))
            : [...prev, result];
        });
        logit(`🧩 MULTI_MODEL_RESULT: `, JSON.stringify(result));
      },
    );
    // MULTI-MODEL DONE
    listen(
      ELECTRON_COMMANDS.MULTI_MODEL_UPSCAYL_DONE,
      (_, payload: MultiModelDonePayload) => {
        setProgress("");
        setMultiModelProgress(null);
        setUpscaylPass({ pass: 0, totalPasses: 0 });
        setRoiPreview(null);
        setMultiModelResults(payload.results ?? []);
        setMultiModelStopped(Boolean(payload.stopped));
        const succeeded = (payload.results ?? []).filter(
          (r) => r.status === "done",
        ).length;
        if (succeeded > 0) {
          toast({
            title: t("MULTI_MODEL.COMPLETED_SUMMARY", {
              succeeded: String(succeeded),
              total: String(payload.results.length),
            }),
          });
        }
        recordDuration();
        logit(`💯 MULTI_MODEL_UPSCAYL_DONE: `, JSON.stringify(payload));
      },
    );
    // ROI PREVIEW DONE
    listen(
      ELECTRON_COMMANDS.ROI_UPSCAYL_DONE,
      (_, payload: RoiUpscaylDonePayload) => {
        setProgress("");
        setMultiModelProgress(null);
        setUpscaylPass({ pass: 0, totalPasses: 0 });
        setRoiPreview(payload);
        setMultiModelResults(payload.results ?? []);
        setMultiModelStopped(Boolean(payload.stopped));
        logit(`✂️ ROI_UPSCAYL_DONE: `, JSON.stringify(payload));
      },
    );
    // VIDEO UPSCAYL PROGRESS (legacy text + structured)
    listen(
      ELECTRON_COMMANDS.UPSCAYL_VIDEO_PROGRESS,
      (_, data: string) => {
        updateProgress(data);
        logit(`🎬 UPSCAYL_VIDEO_PROGRESS: `, data);
      },
    );
    listen(
      ELECTRON_COMMANDS.UPSCAYL_VIDEO_PROGRESS_INFO,
      (_, data: VideoProgressInfo) => {
        setVideoProgress((current) => current && data);
        updateProgress(data.message);
      },
    );
    // VIDEO UPSCAYL DONE
    listen(
      ELECTRON_COMMANDS.UPSCAYL_VIDEO_DONE,
      (_, data: VideoDoneInfo | string) => {
        setProgress("");
        setVideoProgress(null);
        refreshVideoSessions();
        if (typeof data === "string") {
          toast({
            title: t("VIDEO_UPSCAYL.SUCCESS_TITLE"),
            description: data,
          });
        } else {
          setVideoDoneInfo(data);
          toast({
            title: t("VIDEO_UPSCAYL.SUCCESS_TITLE"),
            description: data.outputPath,
          });
        }
        recordDuration();
        logit(`💯 UPSCAYL_VIDEO_DONE: `, JSON.stringify(data));
      },
    );
    // FINISHED PARTS OF A RUNNING VIDEO
    listen(ELECTRON_COMMANDS.VIDEO_SEGMENT, (_, segment: VideoSegment) => {
      setVideoSegments((parts) => [
        // The next video of a batch starts over.
        ...parts.filter(
          (p) =>
            p.sessionId === segment.sessionId && p.index !== segment.index,
        ),
        segment,
      ]);
    });
    // BATCH VIDEO PROGRESS
    listen(
      ELECTRON_COMMANDS.BATCH_VIDEO_PROGRESS,
      (_, data: BatchVideoProgressInfo) => {
        setWatchSource((source) =>
          source.path === data.currentVideoPath
            ? source
            : { path: data.currentVideoPath, offset: 0 },
        );
        const prefix = `[${data.videoIndex}/${data.totalVideos}] `;
        if (data.videoProgress) {
          setVideoProgress(
            (current) =>
              current && {
                ...data.videoProgress,
                message: `${prefix}${data.videoProgress.message}`,
              },
          );
          updateProgress(`${prefix}${data.videoProgress.message}`);
        } else {
          updateProgress(`${prefix}${data.currentVideoPath}`);
        }
      },
    );
    // BATCH VIDEO DONE
    listen(
      ELECTRON_COMMANDS.BATCH_VIDEO_DONE,
      (_, payload: BatchVideoDonePayload) => {
        setProgress("");
        setVideoProgress(null);
        refreshVideoSessions();
        setBatchVideoResults(payload.results ?? []);
        const succeeded = (payload.results ?? []).filter(
          (r) => r.status === "done",
        ).length;
        toast({
          title: t("VIDEO_UPSCAYL.BATCH_VIDEO_DONE_TITLE"),
          description: t("VIDEO_UPSCAYL.BATCH_VIDEO_SUMMARY", {
            succeeded: String(succeeded),
            total: String(payload.results.length),
          }),
        });
        logit(`💯 BATCH_VIDEO_DONE: `, JSON.stringify(payload));
      },
    );
    // FOLDER UPSCAYL PROGRESS
    listen(
      ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS,
      (_, data: string) => {
        if (data.includes("Successful")) {
          updateProgress(t("APP.PROGRESS.SUCCESS_TITLE"));
        }
        if (data.length > 0 && data.length < 10) {
          updateProgress(data);
        }
        handleErrors(data);
        logit(`🚧 FOLDER_UPSCAYL_PROGRESS: `, data);
      },
    );
    // DOUBLE UPSCAYL PROGRESS
    listen(
      ELECTRON_COMMANDS.DOUBLE_UPSCAYL_PROGRESS,
      (_, data: string) => {
        if (data.length > 0 && data.length < 10) {
          updateProgress(data);
        }
        handleErrors(data);
        logit(`🚧 DOUBLE_UPSCAYL_PROGRESS: `, data);
      },
    );
    // UPSCAYL PASS INFO (single image + double upscale)
    listen(
      ELECTRON_COMMANDS.UPSCAYL_PASS_INFO,
      (_, data: { pass: number; totalPasses: number }) => {
        setUpscaylPass(data);
        logit(`🔁 UPSCAYL_PASS_INFO: `, JSON.stringify(data));
      },
    );
    // FOLDER UPSCAYL PROGRESS INFO (batch + double upscale)
    listen(
      ELECTRON_COMMANDS.FOLDER_UPSCAYL_PROGRESS_INFO,
      (
        _,
        data: {
          pass: number;
          totalPasses: number;
          completed: number;
          total: number;
        },
      ) => {
        setBatchProgress(data);
        setUpscaylPass({ pass: data.pass, totalPasses: data.totalPasses });
        logit(
          `📊 FOLDER_UPSCAYL_PROGRESS_INFO: `,
          JSON.stringify(data),
        );
      },
    );
    // UPSCAYL DONE
    listen(ELECTRON_COMMANDS.UPSCAYL_DONE, (_, data: string) => {
      setProgress("");
      setUpscaylPass({ pass: 0, totalPasses: 0 });
      setBatchProgress({ pass: 0, totalPasses: 0, completed: 0, total: 0 });
      setUpscaledImagePath(data);
      recordDuration();
      logit("upscaledImagePath: ", data);
      logit(`💯 UPSCAYL_DONE: `, data);
    });
    // FOLDER UPSCAYL DONE
    listen(
      ELECTRON_COMMANDS.FOLDER_UPSCAYL_DONE,
      (_, data: string) => {
        setProgress("");
        setUpscaylPass({ pass: 0, totalPasses: 0 });
        setBatchProgress({ pass: 0, totalPasses: 0, completed: 0, total: 0 });
        setUpscaledBatchFolderPath(data);
        logit(`💯 FOLDER_UPSCAYL_DONE: `, data);
        recordDuration();
      },
    );
    // DOUBLE UPSCAYL DONE
    listen(
      ELECTRON_COMMANDS.DOUBLE_UPSCAYL_DONE,
      (_, data: string) => {
        setProgress("");
        // At once: a delayed result could land beside the next input.
        setUpscaledImagePath(data);
        setUpscaylPass({ pass: 0, totalPasses: 0 });
        setBatchProgress({ pass: 0, totalPasses: 0, completed: 0, total: 0 });
        logit(`💯 DOUBLE_UPSCAYL_DONE: `, data);
        recordDuration();
      },
    );
    // CUSTOM FOLDER LISTENER
    listen(
      ELECTRON_COMMANDS.CUSTOM_MODEL_FILES_LIST,
      (_, data: string[]) => {
        logit(`📜 CUSTOM_MODEL_FILES_LIST: `, data);
        setModelIds(data ?? []);
      },
    );
    return () => unsubscribers.forEach((unsubscribe) => unsubscribe());
  }, []);

  // FILES OPENED FROM EXPLORER
  useEffect(() => {
    window.electron
      .invoke(ELECTRON_COMMANDS.GET_OPENED_PATHS)
      .then((items: OpenedPath[]) => openPathsRef.current(items ?? []))
      .catch(() => {});
    const unsubscribe = window.electron.on(
      ELECTRON_COMMANDS.OPEN_PATHS,
      (_, items: OpenedPath[]) => openPathsRef.current(items),
    );
    return () => {
      if (typeof unsubscribe === "function") unsubscribe();
    };
  }, []);

  // The menu text in Explorer follows the language of the app.
  const explorerMenuLabel = t("SETTINGS.EXPLORER_MENU.MENU_LABEL");
  useEffect(() => {
    // The saved language is loaded after the first render: wait for the final one.
    const timer = setTimeout(() => {
      window.electron
        .invoke(ELECTRON_COMMANDS.SYNC_EXPLORER_MENU, {
          label: explorerMenuLabel,
        })
        .catch(() => {});
    }, 1000);
    return () => clearTimeout(timer);
  }, [explorerMenuLabel]);

  // LOADING STATE
  useEffect(() => {
    setIsLoading(false);
  }, []);

  // SYSTEM INFO
  useEffect(() => {
    if (systemInfo) logit("💻 System Info:", JSON.stringify(systemInfo));
  }, [systemInfo]);

  // HANDLERS
  const resetImagePaths = () => {
    logit("🔄 Resetting image paths");
    setDimensions({
      width: null,
      height: null,
    });
    setMultiModelProgress(null);
    setMultiModelResults([]);
    setMultiModelStopped(false);
    setRoiPreview(null);
    setRoiRect(null);
    setImagePath("");
    setUpscaledImagePath("");
    setBatchFolderPath("");
    setBatchFiles([]);
    setUpscaledBatchFolderPath("");
  };

  if (isLoading) {
    return (
      <UpscaylSVGLogo className="absolute left-1/2 top-1/2 w-36 -translate-x-1/2 -translate-y-1/2 animate-pulse" />
    );
  }

  return (
    <div
      className="flex h-screen w-screen flex-row overflow-hidden bg-base-300"
    >
      <Sidebar
        imagePath={imagePath}
        dimensions={dimensions}
        setUpscaledImagePath={setUpscaledImagePath}
        setMultiModelResults={setMultiModelResults}
        setMultiModelStopped={setMultiModelStopped}
        setRoiPreview={setRoiPreview}
        batchFolderPath={batchFolderPath}
        setUpscaledBatchFolderPath={setUpscaledBatchFolderPath}
        selectImageHandler={selectImageHandler}
        selectFolderHandler={selectFolderHandler}
        selectComicHandler={selectComicHandler}
        batchFiles={batchFiles}
        setFfmpegStatus={setFfmpegStatus}
        videoPath={videoPath}
        videoInfo={videoInfo}
        ffmpegStatus={ffmpegStatus}
        videoSessions={videoSessions}
        setVideoDoneInfo={setVideoDoneInfo}
        setBatchVideoResults={setBatchVideoResults}
        selectVideoHandler={selectVideoHandler}
        selectMultipleVideosHandler={selectMultipleVideosHandler}
        resumeVideoSessionHandler={resumeVideoSessionHandler}
        discardVideoSessionHandler={discardVideoSessionHandler}
        registerImageActions={(actions) => {
          imageActionsRef.current = actions;
        }}
      />
      <MainContent
        imagePath={imagePath}
        resetImagePaths={resetImagePaths}
        upscaledBatchFolderPath={upscaledBatchFolderPath}
        setImagePath={setImagePath}
        validateImagePath={validateImagePath}
        selectFolderHandler={selectFolderHandler}
        selectImageHandler={selectImageHandler}
        batchFolderPath={batchFolderPath}
        batchFileCount={batchFiles.length}
        openPaths={(items) => openPaths(items, true)}
        setFfmpegStatus={setFfmpegStatus}
        upscaledImagePath={upscaledImagePath}
        multiModelResults={multiModelResults}
        setMultiModelResults={setMultiModelResults}
        multiModelStopped={multiModelStopped}
        roiPreview={roiPreview}
        onExitRoiPreview={() => {
          setRoiPreview(null);
          setMultiModelResults([]);
        }}
        onRunRoiUpscale={() => {
          imageActionsRef.current.runRoiUpscale();
        }}
        onUpscaleFullFromRoi={() => {
          setRoiPreview(null);
          imageActionsRef.current.runFullUpscale();
        }}
        setDimensions={setDimensions}
        videoPath={videoPath}
        videoInfo={videoInfo}
        videoDoneInfo={videoDoneInfo}
        batchVideoResults={batchVideoResults}
        ffmpegStatus={ffmpegStatus}
        selectVideoHandler={selectVideoHandler}
        loadVideoPath={loadVideoPath}
        resetVideoHandler={resetVideoHandler}
      />
      <OnboardingDialog />
    </div>
  );
};

export default Home;
