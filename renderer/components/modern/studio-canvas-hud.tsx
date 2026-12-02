"use client";

import React, { useEffect, useState } from "react";
import { useAtom, useAtomValue } from "jotai";
import { translationAtom } from "@/atoms/translations-atom";
import {
  roiModeAtom,
  userStatsAtom,
  viewTypeAtom,
} from "@/atoms/user-settings-atom";
import { stepStudioZoom } from "@common/modern-gui-helpers";
import {
  BarChartIcon,
  BlendIcon,
  ColumnsIcon,
  CropIcon,
  EyeIcon,
  RefreshIcon,
  ZoomInIcon,
  ZoomOutIcon,
} from "../icons/original-icons";

const formatDuration = (seconds: number): string => {
  if (!Number.isFinite(seconds) || seconds <= 0) return "0.0s";
  if (seconds < 60) return `${seconds.toFixed(1)}s`;
  if (seconds < 3600) {
    const minutes = Math.floor(seconds / 60);
    const remainingSeconds = seconds % 60;
    return `${minutes}m ${remainingSeconds.toFixed(0)}s`;
  }
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return `${hours}h ${minutes}m`;
};

type StudioCanvasHudProps = {
  zoomAmount: string;
  setZoomAmount: (val: string) => void;
  resetImagePaths: () => void;
  hasImage: boolean;
  hasUpscaledImage: boolean;
  batchMode: boolean;
  hasMultiModelResults: boolean;
  singleBlendOpen: boolean;
  onToggleBlend: () => void;
};

const StudioCanvasHud = ({
  zoomAmount,
  setZoomAmount,
  resetImagePaths,
  hasImage,
  hasUpscaledImage,
  batchMode,
  hasMultiModelResults,
  singleBlendOpen,
  onToggleBlend,
}: StudioCanvasHudProps) => {
  const t = useAtomValue(translationAtom);
  const [viewType, setViewType] = useAtom(viewTypeAtom);
  const [roiMode, setRoiMode] = useAtom(roiModeAtom);
  const userStats = useAtomValue(userStatsAtom);
  const [statsOpen, setStatsOpen] = useState(false);

  useEffect(() => {
    const saved = localStorage.getItem("zoomAmount");
    if (saved) {
      setZoomAmount(saved);
    } else {
      localStorage.setItem("zoomAmount", zoomAmount);
    }
  }, []);

  const applyZoom = (nextZoom: number) => {
    const val = String(nextZoom);
    setZoomAmount(val);
    localStorage.setItem("zoomAmount", val);
  };

  const numericZoom = Number(zoomAmount) || 100;
  const showCompareControls =
    !batchMode && !hasMultiModelResults && hasImage && hasUpscaledImage;

  return (
    <div
      className="pointer-events-none absolute inset-x-0 bottom-4 z-40 flex flex-col items-center gap-2 px-4"
      onDoubleClick={(e) => e.stopPropagation()}
    >
      {/* Compact Stats Popover */}
      {statsOpen && (
        <div className="studio-hud animate-studio-in pointer-events-auto w-72 rounded-2xl p-3.5 text-xs">
          <div className="mb-2.5 flex items-center justify-between">
            <span className="studio-label">{t("MODERN_GUI.STATS_TITLE")}</span>
            <button
              type="button"
              onClick={() => setStatsOpen(false)}
              className="text-[11px] text-base-content/50 hover:text-base-content"
            >
              ✕
            </button>
          </div>
          <div className="grid grid-cols-2 gap-2 tabular-nums">
            <div className="rounded-lg bg-base-300/60 p-2">
              <p className="text-[10px] text-base-content/55">
                {t("APP.MORE_OPTIONS_DRAWER.TOTAL_UPSCAYLS")}
              </p>
              <p className="mt-0.5 text-sm font-semibold text-base-content">
                {userStats.totalUpscayls}
              </p>
            </div>
            <div className="rounded-lg bg-base-300/60 p-2">
              <p className="text-[10px] text-base-content/55">
                {t("APP.MORE_OPTIONS_DRAWER.TOTAL_IMAGE_UPSCAYLS")}
              </p>
              <p className="mt-0.5 text-sm font-semibold text-base-content">
                {userStats.imageUpscayls}
              </p>
            </div>
            <div className="rounded-lg bg-base-300/60 p-2">
              <p className="text-[10px] text-base-content/55">
                {t("APP.MORE_OPTIONS_DRAWER.AVERAGE_UPSCAYL_TIME")}
              </p>
              <p className="mt-0.5 text-sm font-semibold text-base-content">
                {formatDuration(userStats.averageUpscaylTime / 1000)}
              </p>
            </div>
            <div className="rounded-lg bg-base-300/60 p-2">
              <p className="text-[10px] text-base-content/55">
                {t("APP.MORE_OPTIONS_DRAWER.LAST_UPSCAYL_DURATION")}
              </p>
              <p className="mt-0.5 text-sm font-semibold text-base-content">
                {formatDuration(userStats.lastUpscaylDuration / 1000)}
              </p>
            </div>
          </div>
        </div>
      )}

      {/* Floating Viewport Control Pill */}
      <div className="studio-hud pointer-events-auto flex flex-wrap items-center gap-1.5 rounded-2xl px-2 py-1.5 text-xs">
        {/* Slider / Lens segmented switcher */}
        {showCompareControls && (
          <>
            <div className="flex items-center gap-0.5 rounded-xl bg-base-300/70 p-0.5">
              <button
                type="button"
                onClick={() => setViewType("slider")}
                className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors ${
                  viewType === "slider"
                    ? "bg-primary text-primary-content"
                    : "text-base-content/70 hover:text-base-content"
                }`}
              >
                <ColumnsIcon className="h-3.5 w-3.5" />
                <span>{t("APP.MORE_OPTIONS_DRAWER.SLIDER_VIEW_TITLE")}</span>
              </button>
              <button
                type="button"
                onClick={() => setViewType("lens")}
                className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors ${
                  viewType === "lens"
                    ? "bg-primary text-primary-content"
                    : "text-base-content/70 hover:text-base-content"
                }`}
              >
                <EyeIcon className="h-3.5 w-3.5" />
                <span>{t("APP.MORE_OPTIONS_DRAWER.LENS_VIEW_TITLE")}</span>
              </button>
            </div>

            <div className="h-4 w-px bg-base-content/15" />
          </>
        )}

        {/* Zoom Controls (when slider view is active) */}
        {showCompareControls && viewType === "slider" && !singleBlendOpen && (
          <>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => applyZoom(stepStudioZoom(numericZoom, "out"))}
                className="flex h-7 w-7 items-center justify-center rounded-lg text-base-content/75 transition-colors hover:bg-base-content/10 hover:text-base-content"
                title={t("MODERN_GUI.ZOOM_OUT")}
              >
                <ZoomOutIcon className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => applyZoom(100)}
                className="min-w-[3.2rem] rounded-lg px-1.5 py-1 text-center text-xs font-semibold tabular-nums text-base-content/85 transition-colors hover:bg-base-content/10"
                title={t("MODERN_GUI.ZOOM_RESET")}
              >
                {numericZoom}%
              </button>
              <button
                type="button"
                onClick={() => applyZoom(stepStudioZoom(numericZoom, "in"))}
                className="flex h-7 w-7 items-center justify-center rounded-lg text-base-content/75 transition-colors hover:bg-base-content/10 hover:text-base-content"
                title={t("MODERN_GUI.ZOOM_IN")}
              >
                <ZoomInIcon className="h-3.5 w-3.5" />
              </button>
            </div>

            <div className="h-4 w-px bg-base-content/15" />
          </>
        )}

        {/* Blend Mode Toggle */}
        {showCompareControls && (
          <button
            type="button"
            onClick={onToggleBlend}
            className={`inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-xs font-medium transition-colors ${
              singleBlendOpen
                ? "bg-primary text-primary-content"
                : "text-base-content/75 hover:bg-base-content/10 hover:text-base-content"
            }`}
          >
            <BlendIcon className="h-3.5 w-3.5" />
            <span>{t("BLEND.BUTTON_OPEN")}</span>
          </button>
        )}

        {/* Quick ROI Toggle when previewing input image */}
        {!batchMode && hasImage && !hasUpscaledImage && !hasMultiModelResults && (
          <button
            type="button"
            onClick={() => setRoiMode((v) => !v)}
            className={`inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-xs font-medium transition-colors ${
              roiMode
                ? "bg-primary text-primary-content"
                : "text-base-content/75 hover:bg-base-content/10 hover:text-base-content"
            }`}
          >
            <CropIcon className="h-3.5 w-3.5" />
            <span>{t("ROI.TOGGLE_TITLE")}</span>
          </button>
        )}

        {/* Reset Image */}
        {hasImage && (
          <button
            type="button"
            onClick={resetImagePaths}
            className="inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-xs font-medium text-base-content/75 transition-colors hover:bg-error/15 hover:text-error"
            title={t("APP.MORE_OPTIONS_DRAWER.RESET_BUTTON_TITLE")}
          >
            <RefreshIcon className="h-3.5 w-3.5" />
            <span>{t("APP.RESET_BUTTON_TITLE")}</span>
          </button>
        )}

        {/* Stats Popover Trigger */}
        <button
          type="button"
          onClick={() => setStatsOpen((v) => !v)}
          className={`flex h-7 w-7 items-center justify-center rounded-lg transition-colors ${
            statsOpen
              ? "bg-primary/20 text-primary"
              : "text-base-content/65 hover:bg-base-content/10 hover:text-base-content"
          }`}
          title={t("MODERN_GUI.STATS_TITLE")}
          aria-label={t("MODERN_GUI.STATS_TITLE")}
        >
          <BarChartIcon className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
};

export default StudioCanvasHud;
