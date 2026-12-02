"use client";

import React, { useEffect, useMemo, useState } from "react";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import { themeChange } from "theme-change";
import {
  activeTabAtom,
  compressionAtom,
  customWidthAtom,
  faceRestoreAtom,
  faceRestoreStrengthAtom,
  multiModelModeAtom,
  progressAtom,
  rememberOutputFolderAtom,
  roiModeAtom,
  roiRectAtom,
  saveImageAsAtom,
  savedOutputPathAtom,
  scaleAtom,
  selectedCompareModelsAtom,
  useCustomWidthAtom,
} from "@/atoms/user-settings-atom";
import { translationAtom } from "@/atoms/translations-atom";
import { FEATURE_FLAGS } from "@common/feature-flags";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { FaceRestoreStatus } from "@common/types/types";
import getFilenameFromPath from "@common/get-file-name";
import {
  STUDIO_SCALE_PRESETS,
  computeStudioOutputDimensions,
  formatCompactPath,
} from "@common/modern-gui-helpers";
import { useToast } from "@/components/ui/use-toast";
import useLogger from "../hooks/use-logger";
import SelectModelDialog from "../sidebar/upscayl-tab/select-model-dialog";
import RecipeBar from "../sidebar/recipe-bar";
import {
  ArrowRightIcon,
  ColumnsIcon,
  CropIcon,
  FolderIcon,
  ImageIcon,
  LayersIcon,
  QueueListIcon,
  SparklesIcon,
} from "../icons/original-icons";

type StudioImagePanelProps = {
  selectImageHandler: () => Promise<void>;
  selectFolderHandler: () => Promise<void>;
  upscaylHandler: () => Promise<void>;
  roiUpscaleHandler?: () => Promise<void>;
  enqueueImageJobHandler?: () => Promise<void>;
  batchMode: boolean;
  setBatchMode: React.Dispatch<React.SetStateAction<boolean>>;
  imagePath: string;
  batchFolderPath: string;
  doubleUpscayl: boolean;
  setDoubleUpscayl: React.Dispatch<React.SetStateAction<boolean>>;
  dimensions: {
    width: number | null;
    height: number | null;
  };
};

const StudioImagePanel = ({
  selectImageHandler,
  selectFolderHandler,
  upscaylHandler,
  roiUpscaleHandler,
  enqueueImageJobHandler,
  batchMode,
  setBatchMode,
  imagePath,
  batchFolderPath,
  doubleUpscayl,
  setDoubleUpscayl,
  dimensions,
}: StudioImagePanelProps) => {
  const t = useAtomValue(translationAtom);
  const logit = useLogger();
  const { toast } = useToast();

  const [scale, setScale] = useAtom(scaleAtom);
  const [outputPath, setOutputPath] = useAtom(savedOutputPathAtom);
  const [progress, setProgress] = useAtom(progressAtom);
  const [multiModelMode, setMultiModelMode] = useAtom(multiModelModeAtom);
  const selectedCompareModels = useAtomValue(selectedCompareModelsAtom);
  const rememberOutputFolder = useAtomValue(rememberOutputFolderAtom);
  const customWidth = useAtomValue(customWidthAtom);
  const useCustomWidth = useAtomValue(useCustomWidthAtom);
  const saveImageAs = useAtomValue(saveImageAsAtom);
  const compression = useAtomValue(compressionAtom);
  const [faceRestore, setFaceRestore] = useAtom(faceRestoreAtom);
  const [faceRestoreStrength, setFaceRestoreStrength] = useAtom(
    faceRestoreStrengthAtom,
  );
  const [roiMode, setRoiMode] = useAtom(roiModeAtom);
  const roiRect = useAtomValue(roiRectAtom);
  const setActiveTab = useSetAtom(activeTabAtom);

  const [showCustomScale, setShowCustomScale] = useState(false);
  const [faceRestoreStatus, setFaceRestoreStatus] =
    useState<FaceRestoreStatus | null>(null);

  useEffect(() => {
    themeChange(false);
  }, []);

  useEffect(() => {
    if (!faceRestore) return;
    let cancelled = false;
    window.electron
      .invoke(ELECTRON_COMMANDS.CHECK_FACE_RESTORE)
      .then((status: FaceRestoreStatus) => {
        if (!cancelled) setFaceRestoreStatus(status);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [faceRestore]);

  const outputHandler = async () => {
    const path = await window.electron.invoke(ELECTRON_COMMANDS.SELECT_FOLDER);
    if (path !== null) {
      logit("🗂 Setting Output Path: ", path);
      setOutputPath(path);
    } else {
      setOutputPath(null);
    }
  };

  const outputDimensions = useMemo(
    () =>
      computeStudioOutputDimensions({
        width: dimensions.width,
        height: dimensions.height,
        scale,
        doubleUpscayl,
        useCustomWidth,
        customWidth,
      }),
    [
      dimensions.width,
      dimensions.height,
      scale,
      doubleUpscayl,
      useCustomWidth,
      customWidth,
    ],
  );

  const activeMode: "single" | "batch" | "compare" = batchMode
    ? "batch"
    : multiModelMode
      ? "compare"
      : "single";

  const selectMode = (mode: "single" | "batch" | "compare") => {
    setProgress("");
    if (mode === "batch") {
      if (!rememberOutputFolder) setOutputPath("");
      setBatchMode(true);
      setMultiModelMode(false);
      setRoiMode(false);
    } else if (mode === "compare") {
      setBatchMode(false);
      setMultiModelMode(true);
    } else {
      setBatchMode(false);
      setMultiModelMode(false);
    }
  };

  const handleStartClick = () => {
    if (progress.length > 0) {
      toast({
        description: t("APP.SCALE_SELECTION.IN_PROGRESS_BUTTON_TITLE"),
      });
      return;
    }
    if (!outputPath) {
      toast({
        description: t("APP.SCALE_SELECTION.NO_OUTPUT_FOLDER_ALERT"),
      });
      return;
    }
    if (!batchMode && multiModelMode && selectedCompareModels.length < 2) {
      toast({
        description: t("MULTI_MODEL.NEED_TWO_MODELS"),
      });
      return;
    }
    upscaylHandler();
  };

  const isRunning = progress.length > 0;
  const isPresetScale = (STUDIO_SCALE_PRESETS as readonly string[]).includes(
    scale,
  );
  const selectedSourceLabel = batchMode
    ? formatCompactPath(batchFolderPath)
    : imagePath
      ? getFilenameFromPath(imagePath)
      : "";

  const modeTabClass = (mode: "single" | "batch" | "compare") =>
    `flex flex-1 items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs font-medium transition-all duration-150 ${
      activeMode === mode
        ? "bg-base-100 text-base-content shadow-sm"
        : "text-base-content/60 hover:text-base-content"
    }`;

  return (
    <div className="animate-studio-in flex min-h-0 flex-1 flex-col">
      {/* Scrollable Inspector Body */}
      <div className="flex flex-1 flex-col gap-3.5 overflow-y-auto overflow-x-hidden px-3.5 py-3">
        {/* Mode Segmented Switcher */}
        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between">
            <span className="studio-label">{t("MODERN_GUI.MODE_LABEL")}</span>
            {!batchMode && (
              <button
                type="button"
                onClick={() => setRoiMode((v) => !v)}
                className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                  roiMode
                    ? "border-primary/40 bg-primary/15 text-primary"
                    : "border-base-content/10 bg-base-200/70 text-base-content/65 hover:text-base-content"
                }`}
                data-tooltip-id="tooltip"
                data-tooltip-content={t("ROI.TOGGLE_DESCRIPTION")}
              >
                <CropIcon className="h-3 w-3" />
                <span>{t("MODERN_GUI.ROI_SHORT")}</span>
              </button>
            )}
          </div>

          <div className="flex items-center gap-1 rounded-xl border border-base-content/10 bg-base-300/65 p-1">
            <button
              type="button"
              className={modeTabClass("single")}
              onClick={() => selectMode("single")}
              aria-pressed={activeMode === "single"}
            >
              <ImageIcon className="h-3.5 w-3.5" />
              <span>{t("MODERN_GUI.MODE_SINGLE")}</span>
            </button>
            <button
              type="button"
              className={modeTabClass("batch")}
              onClick={() => selectMode("batch")}
              aria-pressed={activeMode === "batch"}
              data-tooltip-id="tooltip"
              data-tooltip-content={t("APP.BATCH_MODE.DESCRIPTION")}
            >
              <LayersIcon className="h-3.5 w-3.5" />
              <span>{t("MODERN_GUI.MODE_BATCH")}</span>
            </button>
            <button
              type="button"
              className={modeTabClass("compare")}
              onClick={() => selectMode("compare")}
              aria-pressed={activeMode === "compare"}
              data-tooltip-id="tooltip"
              data-tooltip-content={t("MULTI_MODEL.TOGGLE_DESCRIPTION")}
            >
              <ColumnsIcon className="h-3.5 w-3.5" />
              <span>{t("MODERN_GUI.MODE_COMPARE")}</span>
            </button>
          </div>
        </div>

        {/* Recipes Strip */}
        <RecipeBar modernGui />

        {/* Section 1: Input Source */}
        <div className="studio-card flex flex-col gap-2.5 p-3">
          <div className="flex items-center justify-between">
            <span className="studio-label">{t("MODERN_GUI.INPUT_LABEL")}</span>
            {dimensions.width && dimensions.height && !batchMode && (
              <span className="rounded-md bg-base-300/80 px-1.5 py-0.5 text-[11px] font-medium tabular-nums text-base-content/70">
                {dimensions.width} × {dimensions.height}
              </span>
            )}
          </div>

          <button
            type="button"
            onClick={!batchMode ? selectImageHandler : selectFolderHandler}
            className="group flex w-full items-center gap-2.5 rounded-lg border border-dashed border-base-content/15 bg-base-300/45 px-3 py-2.5 text-left transition-all hover:border-primary/50 hover:bg-base-300/80"
            data-tooltip-id="tooltip"
            data-tooltip-content={batchMode ? batchFolderPath : imagePath}
          >
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary transition-colors group-hover:bg-primary/20">
              {batchMode ? (
                <FolderIcon className="h-4 w-4" />
              ) : (
                <ImageIcon className="h-4 w-4" />
              )}
            </div>
            <div className="min-w-0 flex-1">
              <p className="truncate text-xs font-semibold text-base-content">
                {selectedSourceLabel ||
                  (batchMode
                    ? t("APP.FILE_SELECTION.BATCH_MODE_TYPE")
                    : t("APP.FILE_SELECTION.SINGLE_MODE_TYPE"))}
              </p>
              <p className="truncate text-[11px] text-base-content/55">
                {selectedSourceLabel
                  ? t("MODERN_GUI.CLICK_TO_CHANGE")
                  : t("MODERN_GUI.DROP_OR_BROWSE_HINT")}
              </p>
            </div>
          </button>
        </div>

        {/* Section 2: AI Model & Scale */}
        <div className="studio-card flex flex-col gap-3 p-3">
          <div className="flex items-center justify-between">
            <span className="studio-label">
              {multiModelMode && !batchMode
                ? t("MULTI_MODEL.DIALOG_TITLE")
                : t("APP.MODEL_SELECTION.DESCRIPTION")}
            </span>
          </div>

          <SelectModelDialog
            multiSelect={multiModelMode && !batchMode}
            studioTrigger
          />

          {/* Quick Scale Pills */}
          <div
            className={`flex flex-col gap-2 ${useCustomWidth ? "opacity-50" : ""}`}
          >
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-base-content/80">
                {t("SETTINGS.IMAGE_SCALE.TITLE")}
              </span>
              <div className="flex items-center gap-1.5">
                {parseInt(scale, 10) >= 6 && (
                  <span
                    className="rounded bg-warning/15 px-1.5 py-0.5 text-[10px] font-semibold text-warning"
                    data-tooltip-id="tooltip"
                    data-tooltip-content={t("SETTINGS.IMAGE_SCALE.WARNING")}
                  >
                    {scale}×
                  </span>
                )}
                <button
                  type="button"
                  disabled={useCustomWidth}
                  onClick={() => setShowCustomScale((v) => !v)}
                  className="text-[11px] font-medium text-primary hover:underline disabled:no-underline"
                >
                  {showCustomScale || !isPresetScale
                    ? `${scale}×`
                    : t("MODERN_GUI.CUSTOM_SCALE")}
                </button>
              </div>
            </div>

            <div className="grid grid-cols-4 gap-1.5">
              {STUDIO_SCALE_PRESETS.map((preset) => {
                const active = scale === preset;
                return (
                  <button
                    key={preset}
                    type="button"
                    disabled={useCustomWidth}
                    onClick={() => setScale(preset)}
                    className={`rounded-lg border py-1.5 text-xs font-semibold tabular-nums transition-all ${
                      active
                        ? "border-primary bg-primary text-primary-content shadow-sm"
                        : "border-base-content/10 bg-base-300/50 text-base-content/75 hover:border-base-content/20 hover:text-base-content"
                    }`}
                  >
                    {preset}×
                  </button>
                );
              })}
            </div>

            {(showCustomScale || !isPresetScale) && (
              <div className="flex items-center gap-2 pt-0.5">
                <input
                  type="range"
                  min="1"
                  max="16"
                  step="1"
                  value={scale}
                  disabled={useCustomWidth}
                  onChange={(e) => setScale(e.target.value)}
                  className="range range-primary range-xs flex-1"
                />
                <span className="w-9 text-right text-xs font-semibold tabular-nums text-base-content/80">
                  {scale}×
                </span>
              </div>
            )}
          </div>

          <div className="h-px w-full bg-base-content/10" />

          {/* Double Upscale */}
          <label className="flex cursor-pointer items-center justify-between gap-2">
            <span
              className="text-xs font-medium text-base-content/85"
              data-tooltip-id="tooltip"
              data-tooltip-content={
                batchMode
                  ? t("APP.DOUBLE_UPSCAYL-NEXT.BATCH_DESCRIPTION")
                  : t("APP.DOUBLE_UPSCAYL-NEXT.DESCRIPTION")
              }
            >
              {batchMode
                ? t("APP.DOUBLE_UPSCAYL-NEXT.BATCH_TITLE")
                : t("APP.DOUBLE_UPSCAYL-NEXT.TITLE")}
            </span>
            <input
              type="checkbox"
              className="toggle toggle-primary toggle-xs"
              checked={doubleUpscayl}
              onChange={(e) => setDoubleUpscayl(e.target.checked)}
            />
          </label>

          {/* Face Restoration (GFPGAN) */}
          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <span
                  className="cursor-help text-xs font-medium text-base-content/85"
                  data-tooltip-id="tooltip"
                  data-tooltip-content={t("FACE_RESTORE.TOGGLE_DESCRIPTION")}
                >
                  {t("FACE_RESTORE.TOGGLE_TITLE")}
                </span>
                {faceRestore && faceRestoreStatus && (
                  <span
                    className={`rounded px-1.5 py-0.5 text-[10px] font-semibold ${
                      faceRestoreStatus.available
                        ? "bg-success/15 text-success"
                        : "bg-warning/15 text-warning"
                    }`}
                  >
                    {faceRestoreStatus.available
                      ? t("FACE_RESTORE.STATUS_READY")
                      : t("FACE_RESTORE.STATUS_MISSING")}
                  </span>
                )}
              </div>
              <input
                type="checkbox"
                className="toggle toggle-primary toggle-xs"
                checked={faceRestore}
                onChange={(e) => setFaceRestore(e.target.checked)}
              />
            </div>

            {faceRestore && (
              <div className="flex items-center gap-2 rounded-lg bg-base-300/50 px-2.5 py-1.5 text-[11px]">
                <span className="shrink-0 tabular-nums text-base-content/70">
                  {t("FACE_RESTORE.STRENGTH_LABEL", {
                    value: String(faceRestoreStrength),
                  })}
                </span>
                <input
                  type="range"
                  min={10}
                  max={100}
                  step={5}
                  value={faceRestoreStrength}
                  onChange={(e) =>
                    setFaceRestoreStrength(Number(e.target.value))
                  }
                  className="range range-primary range-xs flex-1"
                />
              </div>
            )}
          </div>
        </div>

        {/* Section 3: Output Destination */}
        <div className="studio-card flex flex-col gap-2 p-3">
          <div className="flex items-center justify-between">
            <span className="studio-label">{t("MODERN_GUI.OUTPUT_LABEL")}</span>
            <button
              type="button"
              onClick={() => setActiveTab(2)}
              className="rounded-md bg-base-300/80 px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wider text-base-content/70 transition-colors hover:bg-base-content/15 hover:text-base-content"
              title={t("SETTINGS.TITLE")}
            >
              {saveImageAs.toUpperCase()} · {compression}%
            </button>
          </div>

          <button
            type="button"
            onClick={outputHandler}
            data-tooltip-id="tooltip"
            data-tooltip-content={
              outputPath || t("APP.OUTPUT_PATH_SELECTION.DEFAULT_IMG_PATH")
            }
            className="flex w-full items-center gap-2 rounded-lg border border-base-content/10 bg-base-300/45 px-2.5 py-2 text-left transition-colors hover:border-base-content/25 hover:bg-base-300/80"
          >
            <FolderIcon className="h-4 w-4 shrink-0 text-base-content/60" />
            <span className="min-w-0 flex-1 truncate text-xs text-base-content/85">
              {outputPath
                ? formatCompactPath(outputPath)
                : FEATURE_FLAGS.APP_STORE_BUILD
                  ? t("APP.OUTPUT_PATH_SELECTION.NOT_SELECTED")
                  : batchMode
                    ? t("APP.OUTPUT_PATH_SELECTION.DEFAULT_FOLDER_PATH")
                    : t("APP.OUTPUT_PATH_SELECTION.DEFAULT_IMG_PATH")}
            </span>
            <span className="shrink-0 text-[11px] font-medium text-primary">
              {t("MODERN_GUI.CHANGE_BUTTON")}
            </span>
          </button>
        </div>
      </div>

      {/* Sticky Bottom Action Dock */}
      <div className="studio-surface flex shrink-0 flex-col gap-2.5 border-x-0 border-b-0 px-3.5 py-3">
        {dimensions.width && dimensions.height && outputDimensions && (
          <div className="flex items-center justify-between rounded-lg bg-base-300/60 px-2.5 py-1.5 text-[11px] tabular-nums">
            <span className="text-base-content/65">
              {dimensions.width} × {dimensions.height}
            </span>
            <ArrowRightIcon className="h-3.5 w-3.5 text-primary" />
            <span className="font-semibold text-base-content">
              {outputDimensions.width} × {outputDimensions.height}
            </span>
          </div>
        )}

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={handleStartClick}
            className="btn btn-primary h-10 flex-1 gap-2 border-0 text-sm font-semibold shadow-sm"
          >
            <SparklesIcon className="h-4 w-4 shrink-0" />
            <span className="truncate">
              {isRunning
                ? t("APP.SCALE_SELECTION.IN_PROGRESS_BUTTON_TITLE")
                : multiModelMode && !batchMode
                  ? t("MULTI_MODEL.START_BUTTON", {
                      count: String(selectedCompareModels.length),
                    })
                  : t("APP.SCALE_SELECTION.START_BUTTON_TITLE")}
            </span>
          </button>

          {enqueueImageJobHandler && (
            <button
              type="button"
              onClick={enqueueImageJobHandler}
              className="btn btn-ghost h-10 w-10 shrink-0 border border-base-content/15 px-0 text-base-content/80 hover:border-base-content/30 hover:bg-base-content/10"
              title={t("JOB_QUEUE.ADD_BUTTON")}
              aria-label={t("JOB_QUEUE.ADD_BUTTON")}
              data-tooltip-id="tooltip"
              data-tooltip-content={t("JOB_QUEUE.ADD_BUTTON")}
            >
              <QueueListIcon className="h-4 w-4" />
            </button>
          )}
        </div>

        {roiMode && !batchMode && roiUpscaleHandler && (
          <button
            type="button"
            className="btn btn-outline btn-primary btn-sm w-full gap-1.5"
            disabled={isRunning}
            onClick={roiUpscaleHandler}
          >
            <CropIcon className="h-3.5 w-3.5" />
            <span>
              {roiRect
                ? t("ROI.RUN_BUTTON", {
                    width: String(roiRect.width),
                    height: String(roiRect.height),
                  })
                : t("ROI.TOGGLE_TITLE")}
            </span>
          </button>
        )}
      </div>
    </div>
  );
};

export default StudioImagePanel;
