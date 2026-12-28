"use client";
import useLogger from "../hooks/use-logger";
import { useState, useMemo, useEffect, useRef } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import {
  activeTabAtom,
  batchModeAtom,
  savedOutputPathAtom,
  progressAtom,
  viewTypeAtom,
  upscaylPassAtom,
  batchProgressAtom,
  multiModelProgressAtom,
  videoProgressAtom,
  roiModeAtom,
  roiRectAtom,
  livePreviewAtom,
  videoSegmentsAtom,
} from "../../atoms/user-settings-atom";
import LivePreview from "@/components/orca/live-preview";
import LiveWatch from "@/components/orca/live-watch";
import { useToast } from "@/components/ui/use-toast";
import { localFileUrl } from "@/lib/local-file-url";
import getDirectoryFromPath from "@common/get-directory-from-path";
import getFilenameFromPath from "@common/get-file-name";
import { OpenedPath } from "@common/open-paths";
import {
  BatchVideoItemResult,
  FfmpegStatus,
  MultiModelResult,
  RoiUpscaylDonePayload,
  VideoDoneInfo,
  VideoMediaInfo,
} from "@common/types/types";
import { ImageFormat, VALID_IMAGE_FORMATS } from "@/lib/valid-formats";
import ProgressBar from "./progress-bar";
import InstructionsCard from "./instructions-card";
import MoreOptionsDrawer from "./more-options-drawer";
import useUpscaylVersion from "../hooks/use-upscayl-version";
import MacTitlebarDragRegion from "./mac-titlebar-drag-region";
import LensViewer from "./lens-view";
import ImageViewer from "./image-viewer";
import useTranslation from "../hooks/use-translation";
import SliderView from "./slider-view";
import MultiModelCompareView from "./multi-model-compare-view";
import BlendPanel from "./blend-panel";
import useProcessingGuard from "../hooks/use-processing-guard";
import VideoWorkspace from "./video-workspace";

type MainContentProps = {
  imagePath: string;
  resetImagePaths: () => void;
  upscaledBatchFolderPath: string;
  setImagePath: React.Dispatch<React.SetStateAction<string>>;
  validateImagePath: (path: string) => void;
  selectFolderHandler: () => void;
  selectImageHandler: () => void;
  upscaledImagePath: string;
  multiModelResults: MultiModelResult[];
  setMultiModelResults: React.Dispatch<
    React.SetStateAction<MultiModelResult[]>
  >;
  multiModelStopped: boolean;
  roiPreview: RoiUpscaylDonePayload | null;
  onExitRoiPreview: () => void;
  onRunRoiUpscale: () => void;
  onUpscaleFullFromRoi: () => void;
  batchFolderPath: string;
  batchFileCount: number;
  openPaths: (items: OpenedPath[]) => void;
  setFfmpegStatus: (status: FfmpegStatus) => void;
  setDimensions: React.Dispatch<
    React.SetStateAction<{
      width: number;
      height: number;
    }>
  >;
  videoPath: string;
  videoInfo: VideoMediaInfo | null;
  videoDoneInfo: VideoDoneInfo | null;
  batchVideoResults: BatchVideoItemResult[];
  ffmpegStatus: FfmpegStatus | null;
  selectVideoHandler: () => Promise<void>;
  loadVideoPath: (path: string) => Promise<void>;
  resetVideoHandler: () => void;
};

const MainContent = ({
  imagePath,
  resetImagePaths,
  upscaledBatchFolderPath,
  setImagePath,
  validateImagePath,
  selectFolderHandler,
  selectImageHandler,
  upscaledImagePath,
  multiModelResults,
  setMultiModelResults,
  multiModelStopped,
  roiPreview,
  onExitRoiPreview,
  onRunRoiUpscale,
  onUpscaleFullFromRoi,
  batchFolderPath,
  batchFileCount,
  openPaths,
  setFfmpegStatus,
  setDimensions,
  videoPath,
  videoInfo,
  videoDoneInfo,
  batchVideoResults,
  ffmpegStatus,
  selectVideoHandler,
  loadVideoPath,
  resetVideoHandler,
}: MainContentProps) => {
  const t = useTranslation();
  const logit = useLogger();
  const { toast } = useToast();
  const version = useUpscaylVersion();
  const blockWhileProcessing = useProcessingGuard();

  const activeTab = useAtomValue(activeTabAtom);
  const [outputPath, setOutputPath] = useAtom(savedOutputPathAtom);
  const progress = useAtomValue(progressAtom);
  const batchMode = useAtomValue(batchModeAtom);
  const upscaylPass = useAtomValue(upscaylPassAtom);
  const batchProgress = useAtomValue(batchProgressAtom);
  const multiModelProgress = useAtomValue(multiModelProgressAtom);
  const videoProgress = useAtomValue(videoProgressAtom);
  const roiMode = useAtomValue(roiModeAtom);
  const [roiRect, setRoiRect] = useAtom(roiRectAtom);
  const [singleBlendOpen, setSingleBlendOpen] = useState(false);
  const [livePreview, setLivePreview] = useAtom(livePreviewAtom);
  const videoSegments = useAtomValue(videoSegmentsAtom);

  useEffect(() => {
    setSingleBlendOpen(false);
  }, [imagePath, upscaledImagePath]);

  const viewType = useAtomValue(viewTypeAtom);
  const [zoomAmount, setZoomAmount] = useState("100");

  const isVideoTab = activeTab === 1;
  const hasMultiModelResults =
    !batchMode &&
    imagePath.length > 0 &&
    multiModelResults.some(
      (item) => item.status === "done" && item.outputPath.length > 0,
    );

  const upscaledImageUrl = useMemo(
    () => localFileUrl(upscaledImagePath),
    [upscaledImagePath],
  );

  const showInformationCard = useMemo(() => {
    if (isVideoTab) return false;
    if (!batchMode) {
      return (
        imagePath.length === 0 &&
        upscaledImagePath.length === 0 &&
        !hasMultiModelResults
      );
    } else {
      return (
        batchFolderPath.length === 0 && upscaledBatchFolderPath.length === 0
      );
    }
  }, [
    isVideoTab,
    batchMode,
    imagePath,
    upscaledImagePath,
    hasMultiModelResults,
    batchFolderPath,
    upscaledBatchFolderPath,
  ]);

  // DRAG AND DROP HANDLERS
  const handleDragEnter = (e) => {
    e.preventDefault();
  };
  const handleDragLeave = (e) => {
    e.preventDefault();
  };
  const handleDragOver = (e) => {
    e.preventDefault();
  };

  const openFolderHandler = () => {
    logit("📂 OPEN_FOLDER: ", upscaledBatchFolderPath);
    window.electron.send(
      ELECTRON_COMMANDS.OPEN_FOLDER,
      upscaledBatchFolderPath,
    );
  };

  const imageUrl = useMemo(() => localFileUrl(imagePath), [imagePath]);

  const openDropped = (dropped: OpenedPath[]) => {
    // Replacing the input would hide the job that is still running.
    if (blockWhileProcessing()) return;
    if (dropped.length === 0) {
      logit("👎 No valid files dropped");
      toast({
        title: t("ERRORS.INVALID_IMAGE_ERROR.TITLE"),
        description: t("ERRORS.INVALID_IMAGE_ERROR.ADDITIONAL_DESCRIPTION"),
      });
      return;
    }
    logit("⤵️ Dropped files: ", JSON.stringify(dropped));
    openPaths(dropped);
  };

  // Tauri reports drops with their paths; in Electron the page receives them.
  const openDroppedRef = useRef(openDropped);
  openDroppedRef.current = openDropped;
  useEffect(
    () =>
      window.electron.onFileDrop?.((items) => openDroppedRef.current(items)),
    [],
  );

  const handleDrop = (e) => {
    e.preventDefault();
    if (!window.electron.getPathForFile) return;

    // Read now: the browser empties the list once this handler returns.
    const entries = Array.from(e.dataTransfer.items as DataTransferItemList)
      .filter((item) => item.kind === "file")
      .map((item) => item.webkitGetAsEntry?.());
    const dropped: OpenedPath[] = Array.from(
      e.dataTransfer.files as FileList,
    ).map((file, index) => ({
      path: window.electron.getPathForFile(file),
      isFolder: entries[index]?.isDirectory ?? false,
    }));
    openDropped(dropped);
  };

  const handlePaste = (e: React.ClipboardEvent<HTMLDivElement>) => {
    if (isVideoTab) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest?.("input, textarea, [contenteditable]")) return;
    e.preventDefault();
    if (blockWhileProcessing()) return;
    if (outputPath) {
      if (e.clipboardData.files.length) {
        const fileObject = e.clipboardData.files[0];
        const currentDate = new Date(Date.now());
        const currentTime = `${currentDate.getHours()}-${currentDate.getMinutes()}-${currentDate.getSeconds()}`;
        const fileName = `.temp-${currentTime}-${fileObject.name || "image"}`;
        const file = {
          name: fileName,
          path: outputPath,
          extension: fileName.split(".").pop() as ImageFormat,
          size: fileObject.size,
          type: fileObject.type.split("/")[0],
          encodedBuffer: "",
        };

        logit(
          "📋 Pasted file: ",
          JSON.stringify({
            name: file.name,
            path: file.path,
            extension: file.extension,
          }),
        );

        if (
          file.type === "image" &&
          VALID_IMAGE_FORMATS.includes(file.extension)
        ) {
          const reader = new FileReader();
          reader.onload = async (event) => {
            const result = event.target?.result;
            if (typeof result === "string") {
              file.encodedBuffer = Buffer.from(result, "utf-8").toString(
                "base64",
              );
            } else if (result instanceof ArrayBuffer) {
              file.encodedBuffer = Buffer.from(new Uint8Array(result)).toString(
                "base64",
              );
            } else {
              logit("🚫 Invalid file pasted");
              toast({
                title: t("ERRORS.INVALID_IMAGE_ERROR.TITLE"),
                description: t(
                  "ERRORS.INVALID_IMAGE_ERROR.CLIPBOARD_DESCRIPTION",
                ),
              });
              return;
            }
            // A job may have been started while the file was read.
            if (blockWhileProcessing()) return;
            resetImagePaths();
            window.electron.send(ELECTRON_COMMANDS.PASTE_IMAGE, file);
          };
          reader.readAsArrayBuffer(fileObject);
        } else {
          logit("🚫 Invalid file pasted");
          toast({
            title: t("ERRORS.INVALID_IMAGE_ERROR.TITLE"),
            description: t("ERRORS.INVALID_IMAGE_ERROR.CLIPBOARD_DESCRIPTION"),
          });
        }
      } else {
        logit("🚫 Invalid file pasted");
        toast({
          title: t("ERRORS.INVALID_IMAGE_ERROR.TITLE"),
          description: t("ERRORS.INVALID_IMAGE_ERROR.CLIPBOARD_DESCRIPTION"),
        });
      }
    } else {
      toast({
        title: t("ERRORS.NO_OUTPUT_FOLDER_ERROR.TITLE"),
        description: t("ERRORS.NO_OUTPUT_FOLDER_ERROR.DESCRIPTION"),
      });
    }
  };

  useEffect(() => {
    const handlePasteEvent = (e) => handlePaste(e);
    const handlePasteImageSaveSuccess = (_: any, imageFilePath: string) => {
      if (blockWhileProcessing()) return;
      setImagePath(imageFilePath);
      validateImagePath(imageFilePath);
    };
    const handlePasteImageSaveError = (_: any, error: string) => {
      toast({
        title: t("ERRORS.NO_IMAGE_ERROR.TITLE"),
        description: error,
      });
    };
    window.addEventListener("paste", handlePasteEvent);
    const offSuccess = window.electron.on(
      ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_SUCCESS,
      handlePasteImageSaveSuccess,
    );
    const offError = window.electron.on(
      ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_ERROR,
      handlePasteImageSaveError,
    );
    return () => {
      window.removeEventListener("paste", handlePasteEvent);
      if (typeof offSuccess === "function") offSuccess();
      if (typeof offError === "function") offError();
    };
  }, [t, outputPath, isVideoTab, progress]);

  // Shown for the whole run: it holds the Stop button. Every start clears the
  // previous result, so nothing else has to be checked.
  const showProgressOverlay = progress.length > 0;

  // A running video can be watched as far as it is done.
  const watching =
    isVideoTab && progress.length > 0 && videoSegments.length > 0;

  // The preview waits while a job runs: the job has the GPU.
  const previewPossible =
    !isVideoTab &&
    !batchMode &&
    !hasMultiModelResults &&
    !roiMode &&
    imagePath.length > 0 &&
    progress.length === 0;
  const previewing = previewPossible && livePreview;

  return (
    <div
      className="relative flex h-screen w-full min-w-0 flex-col items-center justify-center"
      onDrop={handleDrop}
      onDragOver={handleDragOver}
      onDragEnter={handleDragEnter}
      onDragLeave={handleDragLeave}
      onDoubleClick={
        progress.length > 0
          ? undefined
          : isVideoTab
            ? selectVideoHandler
            : batchMode
              ? selectFolderHandler
              : selectImageHandler
      }
    >
      <MacTitlebarDragRegion />

      {showProgressOverlay && (
        <ProgressBar
          batchMode={batchMode}
          progress={progress}
          upscaylPass={upscaylPass}
          batchProgress={batchProgress}
          multiModelProgress={multiModelProgress}
          videoProgress={videoProgress}
          compact={(!isVideoTab && hasMultiModelResults) || watching}
        />
      )}

      {watching && (
        <div
          // Above the progress panel at the bottom.
          className="flex h-full w-full flex-col items-center justify-center p-4 pb-72"
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <LiveWatch key={videoSegments[0].sessionId} />
        </div>
      )}

      {/* VIDEO WORKSPACE */}
      {isVideoTab && !watching && (
        <VideoWorkspace
          version={version}
          videoPath={videoPath}
          videoInfo={videoInfo}
          videoDoneInfo={videoDoneInfo}
          batchVideoResults={batchVideoResults}
          ffmpegStatus={ffmpegStatus}
          setFfmpegStatus={setFfmpegStatus}
          selectVideoHandler={selectVideoHandler}
          resetVideoHandler={resetVideoHandler}
        />
      )}

      {/* DEFAULT PANE INFO */}
      {showInformationCard && (
        <InstructionsCard version={version} batchMode={batchMode} />
      )}

      {!isVideoTab && (
        <MoreOptionsDrawer
          zoomAmount={zoomAmount}
          setZoomAmount={setZoomAmount}
          resetImagePaths={resetImagePaths}
        />
      )}

      {/* LIVE PREVIEW */}
      {previewPossible && (
        <label
          className="absolute left-2 top-4 z-40 flex cursor-pointer md:left-1/2 md:-translate-x-1/2 items-center gap-2 whitespace-nowrap rounded-btn bg-base-100 px-3 py-1 text-xs font-medium shadow-md"
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <input
            type="checkbox"
            role="switch"
            className="toggle toggle-primary toggle-xs"
            checked={livePreview}
            onChange={(e) => setLivePreview(e.target.checked)}
          />
          {t("PREVIEW.SWITCH")}
        </label>
      )}
      {previewing && (
        <LivePreview imagePath={imagePath} setDimensions={setDimensions} />
      )}

      {/* SHOW SELECTED IMAGE */}
      {!previewing &&
        !isVideoTab &&
        !batchMode &&
        upscaledImagePath.length === 0 &&
        !hasMultiModelResults &&
        imagePath.length > 0 && (
          <ImageViewer
            imagePath={imagePath}
            setDimensions={setDimensions}
            roiMode={roiMode}
            roiRect={roiRect}
            setRoiRect={setRoiRect}
            onRunRoi={onRunRoiUpscale}
          />
        )}

      {/* MULTI-MODEL / ROI COMPARISON VIEW */}
      {!isVideoTab && hasMultiModelResults && (
        <MultiModelCompareView
          imagePath={imagePath}
          outputPath={outputPath}
          results={multiModelResults}
          wasStopped={multiModelStopped}
          isRunning={progress.length > 0}
          zoomAmount={zoomAmount}
          onUpdateResults={setMultiModelResults}
          roiPreview={roiPreview}
          onExitRoiPreview={onExitRoiPreview}
          onUpscaleFullFromRoi={onUpscaleFullFromRoi}
        />
      )}

      {/* BATCH UPSCALE SHOW SELECTED FOLDER */}
      {!isVideoTab &&
        batchMode &&
        upscaledBatchFolderPath.length === 0 &&
        batchFolderPath.length > 0 && (
          <p className="select-none text-base-content">
            <span className="font-bold">
              {t("APP.PROGRESS.BATCH.SELECTED_FOLDER_TITLE")}
            </span>{" "}
            {batchFolderPath}
            {batchFileCount > 0 && (
              <span className="ml-2 badge badge-primary">
                {t("APP.BATCH_MODE.SELECTED_IMAGES", {
                  count: String(batchFileCount),
                })}
              </span>
            )}
          </p>
        )}

      {/* BATCH UPSCALE DONE INFO */}
      {!isVideoTab && batchMode && upscaledBatchFolderPath.length > 0 && (
        <div className="z-50 flex flex-col items-center">
          <p className="select-none py-4 font-bold text-base-content">
            {t("APP.PROGRESS.BATCH.DONE_TITLE")}
          </p>
          <button
            className="bg-gradient-blue btn btn-primary rounded-btn p-3 font-medium text-white/90 transition-colors"
            onClick={openFolderHandler}
          >
            {t("APP.PROGRESS.BATCH.OPEN_UPSCAYLED_FOLDER_TITLE")}
          </button>
        </div>
      )}

      {/* SINGLE IMAGE BLEND FLOATING TOGGLE */}
      {!previewing &&
        !isVideoTab &&
        !batchMode &&
        !hasMultiModelResults &&
        upscaledImagePath.length > 0 &&
        imagePath.length > 0 && (
          <button
            type="button"
            className={`btn btn-xs absolute right-4 top-4 z-40 shadow-md ${
              singleBlendOpen ? "btn-primary" : "btn-neutral"
            }`}
            onClick={(e) => {
              e.stopPropagation();
              setSingleBlendOpen((v) => !v);
            }}
          >
            🎨 {t("BLEND.BUTTON_OPEN")}
          </button>
        )}

      {/* SINGLE IMAGE BLEND PANEL */}
      {!previewing &&
        !isVideoTab &&
        !batchMode &&
        !hasMultiModelResults &&
        singleBlendOpen &&
        upscaledImagePath.length > 0 &&
        imagePath.length > 0 && (
          <div
            className="h-screen w-full"
            onDoubleClick={(e) => e.stopPropagation()}
          >
            <BlendPanel
              imageAPath={imagePath}
              imageBPath={upscaledImagePath}
              labelA={t("MULTI_MODEL.ORIGINAL_OPTION")}
              labelB="Upscaled"
              outputDir={outputPath || getDirectoryFromPath(upscaledImagePath)}
              baseName={
                getFilenameFromPath(imagePath).replace(/\.[^/.]+$/, "") ||
                "upscayl"
              }
              sourceMetadataPath={imagePath}
            />
          </div>
        )}

      {!previewing &&
        !isVideoTab &&
        !batchMode &&
        !hasMultiModelResults &&
        !singleBlendOpen &&
        viewType === "lens" &&
        upscaledImagePath &&
        imagePath && (
          <LensViewer
            imageUrl={imageUrl}
            upscaledImageUrl={upscaledImageUrl}
          />
        )}

      {/* COMPARISON SLIDER */}
      {!previewing &&
        !isVideoTab &&
        !batchMode &&
        !hasMultiModelResults &&
        !singleBlendOpen &&
        viewType === "slider" &&
        imagePath.length > 0 &&
        upscaledImagePath.length > 0 && (
          <SliderView
            imageUrl={imageUrl}
            upscaledImageUrl={upscaledImageUrl}
            zoomAmount={zoomAmount}
          />
        )}
    </div>
  );
};

export default MainContent;
