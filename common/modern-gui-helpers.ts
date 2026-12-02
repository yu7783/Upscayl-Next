export const STUDIO_SCALE_PRESETS = ["2", "3", "4", "8"] as const;

export const STUDIO_ZOOM_STEPS = [
  100, 125, 150, 200, 300, 400, 600, 800, 1000,
] as const;

/**
 * Determine whether the experimental Modern Studio GUI should be rendered.
 * Requires both the build-time feature flag and the user preference toggle.
 */
export function isModernGuiActive(
  featureFlagEnabled: boolean,
  userPreference: boolean,
): boolean {
  return Boolean(featureFlagEnabled && userPreference);
}

/**
 * Compute output image dimensions for preview in the studio inspector.
 */
export function computeStudioOutputDimensions(params: {
  width: number | null;
  height: number | null;
  scale: string;
  doubleUpscayl: boolean;
  useCustomWidth: boolean;
  customWidth: number;
}): { width: number; height: number } | null {
  const { width, height, scale, doubleUpscayl, useCustomWidth, customWidth } =
    params;
  if (!width || !height || width <= 0 || height <= 0) {
    return null;
  }

  if (useCustomWidth && customWidth > 0) {
    return {
      width: Math.round(customWidth),
      height: Math.max(1, Math.round(customWidth * (height / width))),
    };
  }

  const parsedScale = Number.parseInt(scale, 10);
  const safeScale =
    Number.isFinite(parsedScale) && parsedScale > 0 ? parsedScale : 4;
  const multiplier = doubleUpscayl ? safeScale * safeScale : safeScale;

  return {
    width: Math.round(width * multiplier),
    height: Math.round(height * multiplier),
  };
}

/**
 * Return a compact human-readable representation of a file or folder path
 * suitable for tight inspector cards.
 */
export function formatCompactPath(
  rawPath: string | null | undefined,
  maxSegments = 2,
): string {
  if (!rawPath) return "";
  const normalized = rawPath.replace(/\\/g, "/").replace(/\/+$/, "");
  if (!normalized) return "";
  const segments = normalized.split("/").filter(Boolean);
  if (segments.length <= maxSegments) {
    return normalized;
  }
  return `…/${segments.slice(-maxSegments).join("/")}`;
}

/**
 * Step zoom percentage up or down cleanly along STUDIO_ZOOM_STEPS.
 */
export function stepStudioZoom(
  currentZoom: number,
  direction: "in" | "out",
): number {
  const safe = Number.isFinite(currentZoom) ? currentZoom : 100;
  if (direction === "in") {
    const next = STUDIO_ZOOM_STEPS.find((step) => step > safe);
    return next ?? STUDIO_ZOOM_STEPS[STUDIO_ZOOM_STEPS.length - 1];
  }
  const prev = [...STUDIO_ZOOM_STEPS].reverse().find((step) => step < safe);
  return prev ?? STUDIO_ZOOM_STEPS[0];
}
