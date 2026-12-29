import { EstimateRequest } from "@common/types/types";
import { Effort, effortMixes, ORCA_AUTO_ID } from "@common/orca";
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
  scale,
  double,
  tta,
  gpuId,
  effort,
}: {
  batch: boolean;
  folder: string;
  files: string[];
  includeSubfolders: boolean;
  imagePath: string;
  dimensions: { width: number | null; height: number | null };
  models: string[];
  scale: string;
  double: boolean;
  tta: boolean;
  gpuId: string;
  effort: Effort;
}): EstimateRequest[] => {
  // "Automatic" takes the time of the model that it would choose.
  const automatic = models.includes(ORCA_AUTO_ID);
  const analysis = useAnalysis(
    automatic ? (batch ? folder : imagePath) : "",
    effort,
  );
  if (batch ? !folder : !imagePath || !dimensions.width) return [];
  if (automatic && !analysis) return [];
  return models.map((model) => ({
    kind: "image" as const,
    width: batch ? 0 : dimensions.width,
    height: batch ? 0 : dimensions.height,
    count: 1,
    // A mixture is one request: the app adds up the time of its parts.
    ...(model !== ORCA_AUTO_ID
      ? { model }
      : effortMixes(effort)
        ? { model, effort, shares: analysis.shares }
        : { model: analysis.suggestedModel }),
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
