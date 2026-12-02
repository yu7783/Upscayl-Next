"use client";

import React from "react";
import { useAtom, useAtomValue } from "jotai";
import { translationAtom } from "@/atoms/translations-atom";
import {
  activeTabAtom,
  modernGuiAtom,
  showSidebarAtom,
} from "@/atoms/user-settings-atom";
import { FEATURE_FLAGS } from "@common/feature-flags";
import UpscaylSVGLogo from "@/components/icons/upscayl-logo-svg";
import {
  FlaskIcon,
  ImageIcon,
  PackageIcon,
  PanelLeftIcon,
  QueueListIcon,
  Search,
  Settings,
  VideoIcon,
} from "@/components/icons/original-icons";

type StudioTopbarProps = {
  version: string;
  onOpenModelManager: () => void;
  onOpenQueue: () => void;
  onOpenCommandPalette: () => void;
  queueActiveCount: number;
};

const StudioTopbar = ({
  version,
  onOpenModelManager,
  onOpenQueue,
  onOpenCommandPalette,
  queueActiveCount,
}: StudioTopbarProps) => {
  const t = useAtomValue(translationAtom);
  const [activeTab, setActiveTab] = useAtom(activeTabAtom);
  const [showSidebar, setShowSidebar] = useAtom(showSidebarAtom);
  const [, setModernGui] = useAtom(modernGuiAtom);

  const isMac =
    typeof window !== "undefined" && window.electron?.platform === "mac";

  const workspaceBtnClass = (tab: number) =>
    `inline-flex items-center gap-1.5 rounded-lg px-3 py-1 text-xs font-medium transition-all duration-150 ${
      activeTab === tab
        ? "bg-primary text-primary-content shadow-sm"
        : "text-base-content/70 hover:bg-base-content/5 hover:text-base-content"
    }`;

  return (
    <header
      className={`studio-surface mac-titlebar relative z-40 flex h-12 w-full shrink-0 items-center justify-between border-x-0 border-t-0 px-3 ${
        isMac ? "pl-20" : ""
      }`}
    >
      {/* Left: Sidebar Toggle + Brand */}
      <div
        className="flex items-center gap-2.5"
        style={{ WebkitAppRegion: "no-drag" } as React.CSSProperties}
      >
        <button
          type="button"
          onClick={() => setShowSidebar((prev) => !prev)}
          className={`flex h-8 w-8 items-center justify-center rounded-lg border border-transparent text-base-content/70 transition-colors hover:bg-base-content/10 hover:text-base-content ${
            showSidebar ? "bg-base-content/5 text-base-content" : ""
          }`}
          title={t("MODERN_GUI.TOGGLE_INSPECTOR")}
          aria-label={t("MODERN_GUI.TOGGLE_INSPECTOR")}
          data-tooltip-id="tooltip"
          data-tooltip-content={t("MODERN_GUI.TOGGLE_INSPECTOR")}
        >
          <PanelLeftIcon className="h-4 w-4" />
        </button>

        <a
          href="https://github.com/yu7783/Upscayl-Next"
          target="_blank"
          rel="noreferrer"
          className="flex items-center gap-2 rounded-lg px-1.5 py-1 transition-colors hover:bg-base-content/5"
          data-tooltip-id="tooltip"
          data-tooltip-content={t("HEADER.GITHUB_BUTTON_TITLE")}
        >
          <UpscaylSVGLogo className="h-6 w-6 shrink-0" />
          <div className="flex items-baseline gap-1.5">
            <span className="text-sm font-semibold tracking-tight text-base-content">
              {t("TITLE")}
            </span>
            {version && (
              <span className="text-[11px] font-medium tabular-nums text-base-content/45">
                {version.startsWith("v") ? version : `v${version}`}
                {FEATURE_FLAGS.APP_STORE_BUILD ? " Mac" : ""}
              </span>
            )}
          </div>
        </a>

        <span
          className="hidden items-center gap-1 rounded-md border border-base-content/10 bg-base-200/80 px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wider text-base-content/65 sm:inline-flex"
          title={t("SETTINGS.EXPERIMENTAL_MODERN_GUI.DESCRIPTION")}
        >
          <FlaskIcon className="h-3 w-3 text-primary" />
          {t("MODERN_GUI.EXPERIMENTAL_BADGE")}
        </span>
      </div>

      {/* Center: Workspace Segmented Switcher */}
      <nav
        className="flex items-center gap-0.5 rounded-xl border border-base-content/10 bg-base-300/70 p-0.5"
        aria-label="Workspace"
        style={{ WebkitAppRegion: "no-drag" } as React.CSSProperties}
      >
        <button
          type="button"
          className={workspaceBtnClass(0)}
          onClick={() => setActiveTab(0)}
          aria-pressed={activeTab === 0}
        >
          <ImageIcon className="h-3.5 w-3.5" />
          <span>{t("VIDEO_UPSCAYL.TAB_IMAGE")}</span>
        </button>
        <button
          type="button"
          className={workspaceBtnClass(1)}
          onClick={() => setActiveTab(1)}
          aria-pressed={activeTab === 1}
        >
          <VideoIcon className="h-3.5 w-3.5" />
          <span>{t("VIDEO_UPSCAYL.TAB_VIDEO")}</span>
        </button>
      </nav>

      {/* Right: Command Palette, Tools, Settings, Classic Switch */}
      <div
        className="flex items-center gap-1.5"
        style={{ WebkitAppRegion: "no-drag" } as React.CSSProperties}
      >
        <button
          type="button"
          onClick={onOpenCommandPalette}
          className="hidden h-8 items-center gap-2 rounded-lg border border-base-content/10 bg-base-200/75 px-2.5 text-xs text-base-content/65 transition-colors hover:border-base-content/20 hover:bg-base-200 hover:text-base-content md:inline-flex"
          title={t("MODERN_GUI.COMMAND_PALETTE_TITLE")}
        >
          <Search className="h-3.5 w-3.5" />
          <span>{t("MODERN_GUI.QUICK_ACTIONS")}</span>
          <span className="studio-kbd">{isMac ? "⌘K" : "Ctrl K"}</span>
        </button>

        <button
          type="button"
          onClick={onOpenModelManager}
          className="flex h-8 w-8 items-center justify-center rounded-lg text-base-content/70 transition-colors hover:bg-base-content/10 hover:text-base-content"
          title={t("MODEL_MANAGER.BUTTON_LABEL")}
          aria-label={t("MODEL_MANAGER.BUTTON_LABEL")}
          data-tooltip-id="tooltip"
          data-tooltip-content={t("MODEL_MANAGER.BUTTON_LABEL")}
        >
          <PackageIcon className="h-4 w-4" />
        </button>

        <button
          type="button"
          onClick={onOpenQueue}
          className="relative flex h-8 w-8 items-center justify-center rounded-lg text-base-content/70 transition-colors hover:bg-base-content/10 hover:text-base-content"
          title={t("JOB_QUEUE.BUTTON_LABEL")}
          aria-label={t("JOB_QUEUE.BUTTON_LABEL")}
          data-tooltip-id="tooltip"
          data-tooltip-content={t("JOB_QUEUE.BUTTON_LABEL")}
        >
          <QueueListIcon className="h-4 w-4" />
          {queueActiveCount > 0 && (
            <span className="absolute -right-0.5 -top-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[10px] font-bold tabular-nums text-primary-content">
              {queueActiveCount}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => setActiveTab(activeTab === 2 ? 0 : 2)}
          className={`flex h-8 w-8 items-center justify-center rounded-lg transition-colors ${
            activeTab === 2
              ? "bg-primary/15 text-primary"
              : "text-base-content/70 hover:bg-base-content/10 hover:text-base-content"
          }`}
          title={t("SETTINGS.TITLE")}
          aria-label={t("SETTINGS.TITLE")}
          data-tooltip-id="tooltip"
          data-tooltip-content={t("SETTINGS.TITLE")}
        >
          <Settings className="h-4 w-4" />
        </button>

        <div className="mx-0.5 h-4 w-px bg-base-content/10" />

        <button
          type="button"
          onClick={() => setModernGui(false)}
          className="h-8 rounded-lg px-2 text-[11px] font-medium text-base-content/55 transition-colors hover:bg-base-content/10 hover:text-base-content"
          title={t("MODERN_GUI.SWITCH_TO_CLASSIC")}
          data-tooltip-id="tooltip"
          data-tooltip-content={t("MODERN_GUI.SWITCH_TO_CLASSIC")}
        >
          {t("MODERN_GUI.CLASSIC_LABEL")}
        </button>
      </div>
    </header>
  );
};

export default StudioTopbar;
