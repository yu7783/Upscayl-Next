import { MultiModelResult } from "./types/types";

export const ORIGINAL_COMPARE_ID = "__original__";

/**
 * Pick the initial pair (A vs B) for the multi-model comparison viewer.
 *
 * - If 2+ models succeeded, compare the first two generated models directly.
 * - If only 1 model succeeded, compare Original vs that model.
 * - If none succeeded, fall back to Original on both sides.
 */
export function resolveDefaultComparePair(
  results: readonly MultiModelResult[],
): { leftId: string; rightId: string } {
  const succeeded = results.filter(
    (item) => item.status === "done" && item.outputPath.length > 0,
  );

  if (succeeded.length >= 2) {
    return {
      leftId: succeeded[0].modelId,
      rightId: succeeded[1].modelId,
    };
  }

  if (succeeded.length === 1) {
    return {
      leftId: ORIGINAL_COMPARE_ID,
      rightId: succeeded[0].modelId,
    };
  }

  return {
    leftId: ORIGINAL_COMPARE_ID,
    rightId: ORIGINAL_COMPARE_ID,
  };
}
