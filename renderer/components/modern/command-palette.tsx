"use client";

import React, { useEffect } from "react";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from "@/components/ui/command";
import { translationAtom } from "@/atoms/translations-atom";
import {
  activeTabAtom,
  batchModeAtom,
  doubleUpscaylAtom,
  modernGuiAtom,
  multiModelModeAtom,
  roiModeAtom,
  scaleAtom,
  showSidebarAtom,
  viewTypeAtom,
} from "@/atoms/user-settings-atom";
import {
  ColumnsIcon,
  CropIcon,
  EyeIcon,
  FlaskIcon,
  FolderIcon,
  ImageIcon,
  LayersIcon,
  PackageIcon,
  PanelLeftIcon,
  QueueListIcon,
  RefreshIcon,
  Settings,
  SparklesIcon,
  VideoIcon,
} from "../icons/original-icons";

type StudioCommandPaletteProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSelectImage: () => void;
  onSelectFolder: () => void;
  onSelectVideo: () => void;
  onRunUpscale: () => void;
  onResetWorkspace: () => void;
  onOpenModelManager: () => void;
  onOpenQueue: () => void;
};

const StudioCommandPalette = ({
  open,
  onOpenChange,
  onSelectImage,
  onSelectFolder,
  onSelectVideo,
  onRunUpscale,
  onResetWorkspace,
  onOpenModelManager,
  onOpenQueue,
}: StudioCommandPaletteProps) => {
  const t = useAtomValue(translationAtom);
  const setActiveTab = useSetAtom(activeTabAtom);
  const setBatchMode = useSetAtom(batchModeAtom);
  const setMultiModelMode = useSetAtom(multiModelModeAtom);
  const [roiMode, setRoiMode] = useAtom(roiModeAtom);
  const [doubleUpscayl, setDoubleUpscayl] = useAtom(doubleUpscaylAtom);
  const setShowSidebar = useSetAtom(showSidebarAtom);
  const setViewType = useSetAtom(viewTypeAtom);
  const setScale = useSetAtom(scaleAtom);
  const [modernGui, setModernGui] = useAtom(modernGuiAtom);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        onOpenChange(!open);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onOpenChange]);

  const runAndClose = (action: () => void) => {
    onOpenChange(false);
    action();
  };

  return (
    <CommandDialog open={open} onOpenChange={onOpenChange}>
      <CommandInput placeholder={t("MODERN_GUI.COMMAND_PALETTE_PLACEHOLDER")} />
      <CommandList className="max-h-[380px] p-1">
        <CommandEmpty>{t("MODERN_GUI.COMMAND_PALETTE_EMPTY")}</CommandEmpty>

        <CommandGroup heading={t("MODERN_GUI.CMD_GROUP_ACTIONS")}>
          <CommandItem onSelect={() => runAndClose(onSelectImage)}>
            <ImageIcon className="mr-2.5 h-4 w-4 text-primary" />
            <span>{t("APP.FILE_SELECTION.SINGLE_MODE_TYPE")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(onSelectFolder)}>
            <FolderIcon className="mr-2.5 h-4 w-4 text-primary" />
            <span>{t("APP.FILE_SELECTION.BATCH_MODE_TYPE")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(onSelectVideo)}>
            <VideoIcon className="mr-2.5 h-4 w-4 text-primary" />
            <span>{t("VIDEO_UPSCAYL.SELECT_VIDEO_BUTTON")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(onRunUpscale)}>
            <SparklesIcon className="mr-2.5 h-4 w-4 text-primary" />
            <span>{t("APP.SCALE_SELECTION.START_BUTTON_TITLE")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(onResetWorkspace)}>
            <RefreshIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("APP.MORE_OPTIONS_DRAWER.RESET_BUTTON_TITLE")}</span>
          </CommandItem>
        </CommandGroup>

        <CommandSeparator />

        <CommandGroup heading={t("MODERN_GUI.CMD_GROUP_NAVIGATION")}>
          <CommandItem onSelect={() => runAndClose(() => setActiveTab(0))}>
            <ImageIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("VIDEO_UPSCAYL.TAB_IMAGE")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(() => setActiveTab(1))}>
            <VideoIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("VIDEO_UPSCAYL.TAB_VIDEO")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(() => setActiveTab(2))}>
            <Settings className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("SETTINGS.TITLE")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(onOpenModelManager)}>
            <PackageIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("MODEL_MANAGER.BUTTON_LABEL")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(onOpenQueue)}>
            <QueueListIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("JOB_QUEUE.BUTTON_LABEL")}</span>
          </CommandItem>
          <CommandItem
            onSelect={() => runAndClose(() => setShowSidebar((v) => !v))}
          >
            <PanelLeftIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("MODERN_GUI.TOGGLE_INSPECTOR")}</span>
          </CommandItem>
        </CommandGroup>

        <CommandSeparator />

        <CommandGroup heading={t("MODERN_GUI.CMD_GROUP_MODES")}>
          <CommandItem
            onSelect={() =>
              runAndClose(() => {
                setActiveTab(0);
                setBatchMode(false);
                setMultiModelMode(false);
              })
            }
          >
            <ImageIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("MODERN_GUI.MODE_SINGLE")}</span>
          </CommandItem>
          <CommandItem
            onSelect={() =>
              runAndClose(() => {
                setActiveTab(0);
                setBatchMode(true);
                setMultiModelMode(false);
                setRoiMode(false);
              })
            }
          >
            <LayersIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("APP.BATCH_MODE.TITLE")}</span>
          </CommandItem>
          <CommandItem
            onSelect={() =>
              runAndClose(() => {
                setActiveTab(0);
                setBatchMode(false);
                setMultiModelMode(true);
              })
            }
          >
            <ColumnsIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("MULTI_MODEL.TOGGLE_TITLE")}</span>
          </CommandItem>
          <CommandItem
            onSelect={() => runAndClose(() => setRoiMode((v) => !v))}
          >
            <CropIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("ROI.TOGGLE_TITLE")}</span>
            <CommandShortcut>{roiMode ? "ON" : "OFF"}</CommandShortcut>
          </CommandItem>
          <CommandItem
            onSelect={() => runAndClose(() => setDoubleUpscayl((v) => !v))}
          >
            <SparklesIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("APP.DOUBLE_UPSCAYL-NEXT.TITLE")}</span>
            <CommandShortcut>{doubleUpscayl ? "ON" : "OFF"}</CommandShortcut>
          </CommandItem>
          <CommandItem
            onSelect={() => runAndClose(() => setViewType("slider"))}
          >
            <ColumnsIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("APP.MORE_OPTIONS_DRAWER.SLIDER_VIEW_TITLE")}</span>
          </CommandItem>
          <CommandItem onSelect={() => runAndClose(() => setViewType("lens"))}>
            <EyeIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
            <span>{t("APP.MORE_OPTIONS_DRAWER.LENS_VIEW_TITLE")}</span>
          </CommandItem>
          {(["2", "4", "8"] as const).map((preset) => (
            <CommandItem
              key={preset}
              onSelect={() => runAndClose(() => setScale(preset))}
            >
              <SparklesIcon className="mr-2.5 h-4 w-4 text-base-content/70" />
              <span>
                {t("SETTINGS.IMAGE_SCALE.TITLE")} ({preset}×)
              </span>
            </CommandItem>
          ))}
          <CommandItem
            onSelect={() => runAndClose(() => setModernGui((v) => !v))}
          >
            <FlaskIcon className="mr-2.5 h-4 w-4 text-primary" />
            <span>
              {modernGui
                ? t("MODERN_GUI.SWITCH_TO_CLASSIC")
                : t("MODERN_GUI.SWITCH_TO_MODERN")}
            </span>
          </CommandItem>
        </CommandGroup>
      </CommandList>
    </CommandDialog>
  );
};

export default StudioCommandPalette;
