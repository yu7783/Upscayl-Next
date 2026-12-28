"use client";

import React, { useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Maximize2, SwatchBookIcon, X } from "../../icons/original-icons";
import { ModelId, MODELS } from "@common/models-list";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import {
  autoOptimizeAtom,
  compressionAtom,
  doubleUpscaylAtom,
  scaleAtom,
  selectedCompareModelsAtom,
  selectedModelIdAtom,
  selectedVideoModelIdAtom,
  threadsAtom,
  tileSizeAtom,
  ttaModeAtom,
} from "@/atoms/user-settings-atom";
import { customModelIdsAtom } from "@/atoms/models-list-atom";
import useTranslation from "@/components/hooks/use-translation";
import { getModelCompatibility } from "@common/model-compatibility";
import { resolveModelSettings } from "@common/model-profiles";
import {
  isOrcaId,
  ORCA_KEYS,
  OrcaId,
  shownVideoModel,
  videoAutoOffered,
} from "@common/orca";
import useModelName from "@/components/hooks/use-model-name";
import useOrcaFamily from "@/components/hooks/use-orca-family";

const CUSTOM_MODELS_URL = "https://github.com/upscayl/custom-models";
const BACKEND_GUIDE_URL =
  "https://github.com/yu7783/Upscayl-Next/blob/main/native/README.md";

const engineBadgeClass = (engine: string) => {
  switch (engine) {
    case "ncnn":
      return "badge-success";
    case "onnx":
    case "pytorch":
      return "badge-info";
    case "diffusion":
    case "transformer":
      return "badge-warning";
    default:
      return "badge-error";
  }
};

type SelectModelDialogProps = {
  multiSelect?: boolean;
  /** Choose the model of the video tab, which is kept apart. */
  video?: boolean;
};

const SelectModelDialog = ({
  multiSelect = false,
  video = false,
}: SelectModelDialogProps) => {
  const t = useTranslation();
  const [storedModelId, setSelectedModelId] = useAtom(
    video ? selectedVideoModelIdAtom : selectedModelIdAtom,
  );
  const family = useOrcaFamily();
  const selectedModelId = video
    ? shownVideoModel(storedModelId, family)
    : storedModelId;
  const modelName = useModelName();
  // Only those whose files are there. "Auto" cannot be compared with others.
  const orcaIds = [
    multiSelect || (video && !videoAutoOffered(family)) ? null : family?.auto,
    family?.core,
    family?.real,
    family?.anime,
  ].filter((id): id is OrcaId => Boolean(id) && isOrcaId(id));
  const [selectedCompareModels, setSelectedCompareModels] = useAtom(
    selectedCompareModelsAtom,
  );
  const autoOptimize = useAtomValue(autoOptimizeAtom);

  // Profile settings are only written when auto-optimization is enabled. Custom
  // models have no profile, so the user's own values are kept for them.
  const setScale = useSetAtom(scaleAtom);
  const setTileSize = useSetAtom(tileSizeAtom);
  const setTTAMode = useSetAtom(ttaModeAtom);
  const setCompression = useSetAtom(compressionAtom);
  const setDoubleUpscayl = useSetAtom(doubleUpscaylAtom);
  const setThreads = useSetAtom(threadsAtom);

  // Current values are needed so profiles can be merged in a single place.
  const currentScale = useAtomValue(scaleAtom);
  const currentTileSize = useAtomValue(tileSizeAtom);
  const currentTTAMode = useAtomValue(ttaModeAtom);
  const currentCompression = useAtomValue(compressionAtom);
  const currentDoubleUpscayl = useAtomValue(doubleUpscaylAtom);
  const currentThreads = useAtomValue(threadsAtom);

  const customModelIds = useAtomValue(customModelIdsAtom);
  const [open, setOpen] = useState(false);
  const [zoomedModel, setZoomedModel] = useState<ModelId | null>(null);

  const getModelDisplayName = (modelId: string) => modelName(modelId, !video);

  const toggleCompareModel = (model: string) => {
    setSelectedCompareModels((prev) => {
      if (prev.includes(model)) {
        return prev.filter((item) => item !== model);
      }
      return [...prev, model];
    });
  };

  const handleModelSelect = (model: ModelId | string) => {
    if (multiSelect) {
      toggleCompareModel(model);
      return;
    }

    setSelectedModelId(model);
    // The settings of a profile are those of pictures.
    if (video) {
      setOpen(false);
      return;
    }

    const next = resolveModelSettings(model, autoOptimize, {
      scale: currentScale,
      tileSize: currentTileSize ?? 0,
      ttaMode: currentTTAMode,
      compression: currentCompression,
      doubleUpscayl: currentDoubleUpscayl,
      threads: currentThreads,
    });

    setScale(next.scale);
    setTileSize(next.tileSize);
    setTTAMode(next.ttaMode);
    setCompression(next.compression);
    setDoubleUpscayl(next.doubleUpscayl);
    setThreads(next.threads);

    setOpen(false);
  };

  const handleZoom = (event: React.MouseEvent, model: ModelId) => {
    event.stopPropagation();
    setZoomedModel(model);
  };

  return (
    <div className="flex flex-col gap-3">
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogTrigger asChild>
          <button className="btn btn-primary justify-start border-border">
            <SwatchBookIcon className="mr-2 h-5 w-5 shrink-0" />
            <span className="truncate">
              {multiSelect
                ? selectedCompareModels.length > 0
                  ? t("MULTI_MODEL.SELECT_MODELS_BUTTON", {
                      count: String(selectedCompareModels.length),
                    })
                  : t("MULTI_MODEL.SELECT_MODELS_EMPTY")
                : getModelDisplayName(selectedModelId)}
            </span>
          </button>
        </DialogTrigger>
        <DialogContent className="z-50 flex max-h-[calc(100vh-2rem)] flex-col sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>
              {multiSelect
                ? t("MULTI_MODEL.DIALOG_TITLE")
                : t("APP.MODEL_SELECTION.DESCRIPTION")}
            </DialogTitle>
          </DialogHeader>

          {multiSelect && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-box border border-primary/20 bg-primary/10 px-3 py-2 text-xs">
              <span className="font-semibold text-primary">
                {t("MULTI_MODEL.SELECTED_COUNT", {
                  count: String(selectedCompareModels.length),
                })}
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  onClick={() =>
                    setSelectedCompareModels(Object.keys(MODELS))
                  }
                >
                  {t("MULTI_MODEL.SELECT_ALL_BUNDLED")}
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  onClick={() => setSelectedCompareModels([])}
                >
                  {t("MULTI_MODEL.CLEAR_SELECTION")}
                </button>
                <button
                  type="button"
                  className="btn btn-primary btn-xs"
                  onClick={() => setOpen(false)}
                >
                  {t("MULTI_MODEL.DONE_BUTTON")}
                </button>
              </div>
            </div>
          )}

          {/* Takes what is left of the window and scrolls, so that the title
              and the close button stay in view in a small one. */}
          <div className="min-h-0 overflow-y-auto pr-4">
            <div className="flex flex-col gap-4">
              <div className="rounded-box border border-base-content/10 bg-base-200/70 p-3 text-xs leading-relaxed">
                <p className="mb-2 text-sm font-semibold">
                  {t("APP.MODEL_SELECTION.GUIDE_TITLE")}
                </p>
                <ul className="list-disc space-y-1 pl-4 text-base-content/80">
                  <li>{t("APP.MODEL_SELECTION.GUIDE_BUNDLED")}</li>
                  <li>{t("APP.MODEL_SELECTION.GUIDE_CUSTOM")}</li>
                  <li>{t("APP.MODEL_SELECTION.GUIDE_BACKEND")}</li>
                  <li>{t("APP.MODEL_SELECTION.GUIDE_LICENSE")}</li>
                </ul>
                <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1">
                  <a
                    href={CUSTOM_MODELS_URL}
                    target="_blank"
                    rel="noreferrer"
                    className="link link-primary"
                  >
                    {t("APP.MODEL_SELECTION.GUIDE_LINK_CUSTOM_MODELS")}
                  </a>
                  <a
                    href={BACKEND_GUIDE_URL}
                    target="_blank"
                    rel="noreferrer"
                    className="link link-primary"
                  >
                    {t("APP.MODEL_SELECTION.GUIDE_LINK_BACKEND")}
                  </a>
                </div>
              </div>
              {orcaIds.length > 0 && (
                <div
                  role="group"
                  aria-label={t("ORCA.GROUP_TITLE")}
                  className="flex flex-col gap-2 border-b border-base-content/10 pb-4"
                >
                  <p className="font-semibold">{t("ORCA.GROUP_TITLE")}</p>
                  {orcaIds.map((id) => {
                    const isSelected = multiSelect
                      ? selectedCompareModels.includes(id)
                      : selectedModelId === id;
                    const description =
                      id === family.auto && !video
                        ? "AUTO_PICTURE_DESCRIPTION"
                        : (`${ORCA_KEYS[id]}_DESCRIPTION` as const);
                    return (
                      <button
                        key={id}
                        type="button"
                        aria-pressed={isSelected}
                        className={`btn h-auto w-full flex-col items-start gap-1 p-4 ${
                          isSelected
                            ? "ring-2 ring-primary ring-offset-1 ring-offset-base-100"
                            : ""
                        }`}
                        onClick={() => handleModelSelect(id)}
                      >
                        <span className="flex items-center gap-2">
                          {multiSelect && (
                            <input
                              type="checkbox"
                              readOnly
                              checked={isSelected}
                              className="checkbox checkbox-primary checkbox-sm pointer-events-none"
                            />
                          )}
                          {modelName(id, !video)}
                        </span>
                        <span className="text-left text-xs font-normal leading-normal text-base-content/70">
                          {t(`ORCA.${description}`)}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
              {Object.entries(MODELS).map((modelData) => {
                const modelId = modelData[0] as ModelId;
                const compatibility = getModelCompatibility(modelId);
                const selectedIndex = multiSelect
                  ? selectedCompareModels.indexOf(modelId)
                  : -1;
                const isSelected = multiSelect
                  ? selectedIndex >= 0
                  : selectedModelId === modelId;

                return (
                  <button
                    key={modelId}
                    type="button"
                    className={`btn !h-auto !w-full !flex-col !items-start !rounded-sm !p-4 ${
                      isSelected ? "ring-2 ring-primary ring-offset-1 ring-offset-base-100" : ""
                    }`}
                    onClick={() => handleModelSelect(modelId)}
                  >
                    <div className="flex w-full flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        {multiSelect && (
                          <input
                            type="checkbox"
                            readOnly
                            checked={isSelected}
                            className="checkbox checkbox-primary checkbox-sm pointer-events-none"
                          />
                        )}
                        <p className="font-semibold">
                          {t(`APP.MODEL_SELECTION.MODELS.${modelId}.NAME`)}
                        </p>
                      </div>
                      <div className="flex flex-wrap items-center gap-1">
                        {multiSelect && selectedIndex >= 0 && (
                          <span className="badge badge-primary badge-sm font-bold">
                            #{selectedIndex + 1}
                          </span>
                        )}
                        {modelId === "upscayl-standard-4x" && (
                          <span className="badge badge-primary badge-sm">
                            {t("APP.MODEL_SELECTION.RECOMMENDED")}
                          </span>
                        )}
                        <span
                          className={`badge badge-sm ${engineBadgeClass(compatibility.engine)}`}
                        >
                          {compatibility.label}
                        </span>
                      </div>
                    </div>
                    <p className="mb-1 text-left font-normal leading-normal text-base-content/70">
                      {t(`APP.MODEL_SELECTION.MODELS.${modelId}.DESCRIPTION`)}
                    </p>
                    <p className="mb-2 text-xs text-base-content/60">
                      {t("APP.MODEL_SELECTION.BUNDLED")} ·{" "}
                      {t("APP.MODEL_SELECTION.BACKEND_NOT_REQUIRED")}
                    </p>
                    <div className="relative h-52 w-full overflow-hidden rounded-sm">
                      <div className="flex h-full w-full">
                        <img
                          src="original-placeholder.svg"
                          alt={`Model Before`}
                          className="h-full w-1/2 object-cover"
                        />
                        <img
                          src="original-placeholder.svg"
                          alt={`Model After`}
                          className="h-full w-1/2 object-cover"
                        />
                      </div>
                      <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
                        <div className="h-full w-px bg-white opacity-50"></div>
                      </div>
                      <div className="absolute bottom-2 left-2 rounded bg-black bg-opacity-50 px-1 text-xs text-white">
                        {t("APP.MODEL_SELECTION.BEFORE")}
                      </div>
                      <div className="absolute bottom-2 right-2 rounded bg-black bg-opacity-50 px-1 text-xs text-white">
                        {t("APP.MODEL_SELECTION.AFTER")}
                      </div>
                      <Button
                        variant="secondary"
                        size="icon"
                        className="absolute right-2 top-2"
                        onClick={(e) => handleZoom(e, modelId)}
                      >
                        <Maximize2 className="h-4 w-4" />
                        <span className="sr-only">
                          {t("APP.MODEL_SELECTION.ZOOM")}
                        </span>
                      </Button>
                    </div>
                  </button>
                );
              })}
              <div className="mt-2 flex flex-col gap-2 border-t border-base-content/10 pt-4">
                <p className="font-semibold text-base-content">
                  {t("APP.MODEL_SELECTION.IMPORTED_CUSTOM_MODELS")}
                </p>
                <p className="text-xs text-base-content/60">
                  {t("APP.MODEL_SELECTION.CUSTOM_MODELS_NOTE")}
                </p>

                {customModelIds.length === 0 && (
                  <div className="rounded-box border border-dashed border-base-content/20 bg-base-200/40 p-4 text-xs">
                    <p className="font-semibold">
                      {t("APP.MODEL_SELECTION.NO_CUSTOM_TITLE")}
                    </p>
                    <p className="mt-1 text-base-content/70">
                      {t("APP.MODEL_SELECTION.NO_CUSTOM_DESCRIPTION")}
                    </p>
                    <a
                      href={CUSTOM_MODELS_URL}
                      target="_blank"
                      rel="noreferrer"
                      className="link link-primary mt-2 inline-block"
                    >
                      {t("APP.MODEL_SELECTION.NO_CUSTOM_LINK")}
                    </a>
                  </div>
                )}

                {customModelIds.map((customModel) => {
                  const compatibility = getModelCompatibility(customModel);
                  const selectedIndex = multiSelect
                    ? selectedCompareModels.indexOf(customModel)
                    : -1;
                  const isSelected = multiSelect
                    ? selectedIndex >= 0
                    : selectedModelId === customModel;

                  return (
                    <button
                      key={customModel}
                      type="button"
                      className={`btn h-auto w-full flex-col items-start gap-1 p-4 ${
                        isSelected ? "ring-2 ring-primary ring-offset-1 ring-offset-base-100" : ""
                      }`}
                      onClick={() => handleModelSelect(customModel)}
                      title={customModel}
                    >
                      <span className="flex w-full items-center justify-between gap-2">
                        <span className="flex min-w-0 items-center gap-2">
                          {multiSelect && (
                            <input
                              type="checkbox"
                              readOnly
                              checked={isSelected}
                              className="checkbox checkbox-primary checkbox-sm pointer-events-none"
                            />
                          )}
                          <span className="truncate text-left">
                            {customModel}
                          </span>
                        </span>
                        <span className="flex shrink-0 items-center gap-1">
                          {multiSelect && selectedIndex >= 0 && (
                            <span className="badge badge-primary badge-sm font-bold">
                              #{selectedIndex + 1}
                            </span>
                          )}
                          <span
                            className={`badge badge-sm ${engineBadgeClass(compatibility.engine)}`}
                          >
                            {compatibility.label}
                          </span>
                        </span>
                      </span>
                      <span className="text-xs text-base-content/60">
                        {t("APP.MODEL_SELECTION.CUSTOM")} ·{" "}
                        {compatibility.requiresOptionalBackend
                          ? t("APP.MODEL_SELECTION.BACKEND_REQUIRED")
                          : t("APP.MODEL_SELECTION.BACKEND_NOT_REQUIRED")}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        </DialogContent>
      </Dialog>

      {multiSelect && selectedCompareModels.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {selectedCompareModels.map((modelId, idx) => (
            <span
              key={modelId}
              className="badge badge-neutral gap-1.5 py-2.5 text-xs"
              title={modelId}
            >
              <span className="font-bold text-primary">#{idx + 1}</span>
              <span className="max-w-[170px] truncate">
                {getModelDisplayName(modelId)}
              </span>
              <button
                type="button"
                aria-label={`Remove ${modelId}`}
                className="ml-0.5 opacity-70 hover:opacity-100"
                onClick={() => toggleCompareModel(modelId)}
              >
                ×
              </button>
            </span>
          ))}
        </div>
      )}

      <Dialog
        open={!!zoomedModel}
        onOpenChange={(open) => !open && setZoomedModel(null)}
      >
        <DialogContent
          className="h-screen w-screen max-w-full p-0"
          hideCloseButton
        >
          <div className="relative flex h-full w-full items-center justify-center bg-black">
            <div className="flex h-full w-full">
              <div className="relative h-full w-1/2">
                <img
                  src="original-placeholder.svg"
                  alt={`Zoomed in Image - Before`}
                  className="h-full w-full object-contain"
                />
                <div className="absolute bottom-4 left-4 rounded bg-black bg-opacity-50 px-2 py-1 text-sm text-white">
                  Before
                </div>
              </div>
              <div className="relative h-full w-1/2">
                <img
                  src="original-placeholder.svg"
                  alt={`Zoomed in Image - After`}
                  className="h-full w-full object-contain"
                />
                <div className="absolute bottom-4 right-4 rounded bg-black bg-opacity-50 px-2 py-1 text-sm text-white">
                  After
                </div>
              </div>
            </div>
            <button
              className="btn btn-circle btn-secondary absolute right-4 top-4"
              onClick={() => setZoomedModel(null)}
            >
              <X className="h-4 w-4" />
              <span className="sr-only">Close</span>
            </button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
};

export default SelectModelDialog;
