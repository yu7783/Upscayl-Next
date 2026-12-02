import { translationAtom } from "@/atoms/translations-atom";
import { useAtomValue } from "jotai";
import React from "react";
import {
  FolderIcon,
  ImageIcon,
  UploadCloudIcon,
} from "../icons/original-icons";

type InstructionsCardProps = {
  version: string;
  batchMode: boolean;
  modernGui?: boolean;
  isDragging?: boolean;
  onBrowse?: () => void;
};

function InstructionsCard({
  version,
  batchMode,
  modernGui = false,
  isDragging = false,
  onBrowse,
}: InstructionsCardProps) {
  const t = useAtomValue(translationAtom);

  if (modernGui) {
    return (
      <div
        className={`animate-studio-in mx-6 flex w-full max-w-lg flex-col items-center gap-5 rounded-2xl border-2 border-dashed p-10 text-center transition-all duration-200 ${
          isDragging
            ? "scale-[1.01] border-primary bg-primary/10"
            : "border-base-content/15 bg-base-100/55 hover:border-base-content/25 hover:bg-base-100/75"
        }`}
        onDoubleClick={(e) => {
          e.stopPropagation();
          onBrowse?.();
        }}
      >
        <div
          className={`flex h-14 w-14 items-center justify-center rounded-2xl border transition-colors ${
            isDragging
              ? "border-primary/40 bg-primary/20 text-primary"
              : "border-base-content/10 bg-base-200 text-primary"
          }`}
        >
          {isDragging ? (
            <UploadCloudIcon className="h-7 w-7" />
          ) : batchMode ? (
            <FolderIcon className="h-7 w-7" />
          ) : (
            <ImageIcon className="h-7 w-7" />
          )}
        </div>

        <div className="flex flex-col gap-1.5">
          <h2 className="text-lg font-semibold tracking-tight text-base-content">
            {isDragging
              ? t("MODERN_GUI.DROP_ACTIVE_TITLE")
              : batchMode
                ? t("APP.RIGHT_PANE_INFO.SELECT_FOLDER")
                : t("APP.RIGHT_PANE_INFO.SELECT_IMAGE")}
          </h2>
          {batchMode ? (
            <p className="max-w-sm text-xs leading-relaxed text-base-content/65">
              {t("APP.RIGHT_PANE_INFO.SELECT_FOLDER_DESCRIPTION")}
            </p>
          ) : (
            <p className="max-w-sm text-xs leading-relaxed text-base-content/65">
              {t("APP.RIGHT_PANE_INFO.SELECT_IMAGES_DESCRIPTION")}
            </p>
          )}
        </div>

        {onBrowse && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onBrowse();
            }}
            className="btn btn-primary btn-sm h-9 gap-2 px-5 text-xs font-semibold shadow-sm"
          >
            {batchMode ? (
              <FolderIcon className="h-4 w-4" />
            ) : (
              <UploadCloudIcon className="h-4 w-4" />
            )}
            <span>
              {batchMode
                ? t("APP.FILE_SELECTION.BATCH_MODE_TYPE")
                : t("APP.FILE_SELECTION.SINGLE_MODE_TYPE")}
            </span>
          </button>
        )}

        <div className="flex flex-wrap items-center justify-center gap-2 pt-1 text-[11px] text-base-content/50">
          {["PNG", "JPG", "WEBP"].map((fmt) => (
            <span
              key={fmt}
              className="rounded-md border border-base-content/10 bg-base-200/70 px-2 py-0.5 font-medium tracking-wider"
            >
              {fmt}
            </span>
          ))}
          {!batchMode && (
            <span className="ml-1 inline-flex items-center gap-1">
              <span className="studio-kbd">Ctrl V</span>
              <span>{t("MODERN_GUI.PASTE_HINT")}</span>
            </span>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col items-center gap-4 rounded-btn bg-base-200 p-4">
      <p className="text-lg font-semibold">
        {batchMode
          ? t("APP.RIGHT_PANE_INFO.SELECT_FOLDER")
          : t("APP.RIGHT_PANE_INFO.SELECT_IMAGE")}
      </p>
      {batchMode ? (
        <p className="w-full text-center text-base-content/80 md:w-96">
          {t("APP.RIGHT_PANE_INFO.SELECT_FOLDER_DESCRIPTION")}
        </p>
      ) : (
        <div className="flex flex-col gap-1 text-center text-sm text-base-content/70">
          <p>{t("APP.RIGHT_PANE_INFO.SELECT_IMAGES_DESCRIPTION")}</p>
          <p>{t("APP.RIGHT_PANE_INFO.PASTE_IMAGE_DESCRIPTION")}</p>
        </div>
      )}
      <p className="badge badge-primary text-sm">Upscayl-Next v{version}</p>
    </div>
  );
}

export default InstructionsCard;
