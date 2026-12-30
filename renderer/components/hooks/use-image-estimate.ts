import { EstimateRequest } from "@common/types/types";
import { autoPlanId, Effort, ORCA_AUTO_ID } from "@common/orca";
import useAnalysis from "./use-analysis";

/** What to ask for the time of the picture job as it is set up now. */
const useImageEstimate = ({
  batch,
  folder,
  files,
  includeSubfolders,
  imagePath,
  dimensions,
  models,
  effort,
  scale,
  double,
  tta,
  gpuId,
}: {
  batch: boolean;
  folder: string;
  files: string[];
  includeSubfolders: boolean;
  imagePath: string;
  dimensions: { width: number | null; height: number | null };
  models: string[];
  effort: Effort;
  scale: string;
  double: boolean;
  tta: boolean;
  gpuId: string;
}): EstimateRequest[] => {
  // "Automatic" takes the time of the models that it would run.
  const automatic = models.includes(ORCA_AUTO_ID);
  const analysis = useAnalysis(automatic ? (batch ? folder : imagePath) : "");
  if (batch ? !folder : !imagePath || !dimensions.width) return [];
  if (automatic && !analysis) return [];
  return models.map((model) => ({
    kind: "image" as const,
    width: batch ? 0 : dimensions.width,
    height: batch ? 0 : dimensions.height,
    count: 1,
    model: model === ORCA_AUTO_ID ? autoPlanId(effort, analysis.kind) : model,
    scale,
    double,
    tta,
    gpuId: gpuId || null,
    ...(batch
      ? {
          path: folder,
          files: files.length > 0 ? files : undefined,
          includeSubfolders,
        }
      : {}),
  }));
};

export default useImageEstimate;
