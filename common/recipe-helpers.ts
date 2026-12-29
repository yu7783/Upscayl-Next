import {
  ImageFormat,
  VideoCodec,
  VideoContainerFormat,
  VideoIntermediateFormat,
  VideoInterpolationFactor,
  VideoQualityPreset,
} from "./types/types";
import { Effort, toEffort, toVideoEffort } from "./orca";

export type UpscaylRecipeSettings = {
  model: string;
  multiModelMode: boolean;
  compareModels: string[];
  scale: string;
  doubleUpscayl: boolean;
  saveImageAs: ImageFormat;
  compression: number;
  tileSize: number | null;
  ttaMode: boolean;
  threads: string | null;
  useCustomWidth: boolean;
  customWidth: number;
  videoCodec: VideoCodec;
  videoContainer: VideoContainerFormat;
  videoQuality: VideoQualityPreset;
  videoKeepAudio: boolean;
  videoIntermediateFormat: VideoIntermediateFormat;
  videoUseHwEncode: boolean;
  videoDeduplicateFrames: boolean;
  videoInterpolation: VideoInterpolationFactor;
  videoResumable: boolean;
  /** Missing in recipes of version 2, which used `model` and `scale`. */
  videoModel?: string;
  videoScale?: string;
  differential?: "off" | "exact" | "noise";
  /** Missing in older recipes: medium. */
  effort?: Effort;
  videoEffort?: Effort;
  blendAlpha: number;
  blendSecondModel: string | null;
  faceRestore: boolean;
  faceRestoreStrength: number;
};

export type UpscaylRecipe = {
  id: string;
  name: string;
  description?: string;
  builtin?: boolean;
  createdAt: number;
  settings: UpscaylRecipeSettings;
};

export const BUILTIN_RECIPES: UpscaylRecipe[] = [
  {
    id: "builtin-photo-natural",
    name: "Photo Natural (4x + Subtle Blend)",
    description: "High-fidelity photo upscale with natural 80% blend & face restore ready",
    builtin: true,
    createdAt: 1,
    settings: {
      model: "high-fidelity-4x",
      multiModelMode: false,
      compareModels: ["high-fidelity-4x", "upscayl-standard-4x"],
      scale: "4",
      doubleUpscayl: false,
      saveImageAs: "png",
      compression: 0,
      tileSize: null,
      ttaMode: false,
      threads: null,
      useCustomWidth: false,
      customWidth: 0,
      videoCodec: "h264",
      videoContainer: "mp4",
      videoQuality: "high",
      videoKeepAudio: true,
      videoIntermediateFormat: "jpg",
      videoUseHwEncode: true,
      videoDeduplicateFrames: true,
      videoInterpolation: 1,
      videoResumable: true,
      videoModel: "orca-sr-auto-x2",
      videoScale: "2",
      differential: "exact",
      effort: "medium",
      videoEffort: "medium",
      blendAlpha: 80,
      blendSecondModel: null,
      faceRestore: true,
      faceRestoreStrength: 65,
    },
  },
  {
    id: "builtin-anime-smooth-60",
    name: "Anime 2x + 2x FPS Video",
    description: "Clean anime lines with frame deduplication and 2x FPS interpolation",
    builtin: true,
    createdAt: 2,
    settings: {
      model: "digital-art-4x",
      multiModelMode: false,
      compareModels: ["digital-art-4x", "ultrasharp-4x"],
      scale: "2",
      doubleUpscayl: false,
      saveImageAs: "png",
      compression: 0,
      tileSize: null,
      ttaMode: false,
      threads: null,
      useCustomWidth: false,
      customWidth: 0,
      videoCodec: "h265",
      videoContainer: "mp4",
      videoQuality: "balanced",
      videoKeepAudio: true,
      videoIntermediateFormat: "jpg",
      videoUseHwEncode: true,
      videoDeduplicateFrames: true,
      videoInterpolation: 2,
      videoResumable: true,
      videoModel: "realesr-animevideov3-x2",
      videoScale: "2",
      differential: "exact",
      effort: "medium",
      videoEffort: "medium",
      blendAlpha: 100,
      blendSecondModel: null,
      faceRestore: false,
      faceRestoreStrength: 50,
    },
  },
  {
    id: "builtin-web-compact",
    name: "Fast Web Export (WebP)",
    description: "Fast 2x upscale compressed to crisp WebP for web publishing",
    builtin: true,
    createdAt: 3,
    settings: {
      model: "upscayl-lite-4x",
      multiModelMode: false,
      compareModels: ["upscayl-lite-4x", "upscayl-standard-4x"],
      scale: "2",
      doubleUpscayl: false,
      saveImageAs: "webp",
      compression: 15,
      tileSize: null,
      ttaMode: false,
      threads: null,
      useCustomWidth: false,
      customWidth: 0,
      videoCodec: "h264",
      videoContainer: "mp4",
      videoQuality: "compact",
      videoKeepAudio: true,
      videoIntermediateFormat: "jpg",
      videoUseHwEncode: true,
      videoDeduplicateFrames: true,
      videoInterpolation: 1,
      videoResumable: true,
      videoModel: "orca-sr-auto-x2",
      videoScale: "2",
      differential: "exact",
      effort: "medium",
      videoEffort: "medium",
      blendAlpha: 100,
      blendSecondModel: null,
      faceRestore: false,
      faceRestoreStrength: 50,
    },
  },
];

const VALID_FORMATS = new Set<ImageFormat>(["png", "jpg", "webp"]);
const VALID_CODECS = new Set<VideoCodec>(["h264", "h265", "vp9"]);
const VALID_CONTAINERS = new Set<VideoContainerFormat>(["mp4", "mkv", "webm"]);
const VALID_QUALITIES = new Set<VideoQualityPreset>([
  "high",
  "balanced",
  "compact",
]);

/** An integer within the range, or the fallback. */
const integerIn = <T>(
  value: unknown,
  min: number,
  max: number,
  fallback: T,
): number | T =>
  typeof value === "number" &&
  Number.isInteger(value) &&
  value >= min &&
  value <= max
    ? value
    : fallback;

/** Model names become a program argument and part of a file name. */
const toModelName = (value: unknown): string | null => {
  const name = typeof value === "string" ? value.trim() : "";
  const unsafe =
    !name ||
    name.length > 200 ||
    name.startsWith("-") ||
    name.includes("..") ||
    /[<>:"/\\|?*\x00-\x1f]/.test(name);
  return unsafe ? null : name;
};

/** The same range as the slider and the command line: 1 to 16. */
const toScale = (value: unknown): string => {
  const text = typeof value === "string" ? value.trim() : "";
  return /^([1-9]|1[0-6])$/.test(text) ? text : "4";
};

/** "load:proc:save", as accepted by the settings field. */
const toThreads = (value: unknown): string | null => {
  const text = typeof value === "string" ? value.trim() : "";
  return /^[1-9]\d?:[1-9]\d?:[1-9]\d?$/.test(text) ? text : null;
};

export function sanitizeRecipe(raw: any): UpscaylRecipe | null {
  if (!raw || typeof raw !== "object") return null;
  const name = typeof raw.name === "string" ? raw.name.trim() : "";
  if (!name) return null;
  const s = raw.settings;
  if (!s || typeof s !== "object") return null;

  const id =
    typeof raw.id === "string" && raw.id.trim().length > 0
      ? raw.id.trim()
      : `recipe-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;

  const interp = s.videoInterpolation === 4 ? 4 : s.videoInterpolation === 2 ? 2 : 1;

  return {
    id,
    name: name.slice(0, 80),
    description:
      typeof raw.description === "string"
        ? raw.description.trim().slice(0, 160)
        : undefined,
    builtin: Boolean(raw.builtin),
    createdAt:
      typeof raw.createdAt === "number" && Number.isFinite(raw.createdAt)
        ? raw.createdAt
        : Date.now(),
    settings: {
      model: toModelName(s.model) ?? "upscayl-standard-4x",
      multiModelMode: Boolean(s.multiModelMode),
      compareModels: Array.isArray(s.compareModels)
        ? s.compareModels.map(toModelName).filter(Boolean)
        : ["upscayl-standard-4x", "high-fidelity-4x"],
      scale: toScale(s.scale),
      doubleUpscayl: Boolean(s.doubleUpscayl),
      saveImageAs: VALID_FORMATS.has(s.saveImageAs) ? s.saveImageAs : "png",
      compression:
        typeof s.compression === "number" && Number.isFinite(s.compression)
          ? Math.max(0, Math.min(100, Math.round(s.compression)))
          : 0,
      // 0 and null are automatic. upscayl-bin refuses tiles below 32.
      tileSize:
        s.tileSize === 0 ? 0 : integerIn(s.tileSize, 32, 4096, null),
      ttaMode: Boolean(s.ttaMode),
      threads: toThreads(s.threads),
      useCustomWidth: Boolean(s.useCustomWidth),
      customWidth: integerIn(s.customWidth, 0, 32768, 0),
      videoCodec: VALID_CODECS.has(s.videoCodec) ? s.videoCodec : "h264",
      videoContainer: VALID_CONTAINERS.has(s.videoContainer)
        ? s.videoContainer
        : "mp4",
      videoQuality: VALID_QUALITIES.has(s.videoQuality)
        ? s.videoQuality
        : "balanced",
      videoKeepAudio: s.videoKeepAudio !== false,
      videoIntermediateFormat:
        s.videoIntermediateFormat === "png" ? "png" : "jpg",
      videoUseHwEncode: s.videoUseHwEncode !== false,
      videoDeduplicateFrames: s.videoDeduplicateFrames !== false,
      videoInterpolation: interp,
      videoResumable: s.videoResumable !== false,
      videoModel:
        toModelName(s.videoModel) ??
        toModelName(s.model) ??
        "orca-sr-auto-x2",
      videoScale: toScale(s.videoScale ?? s.scale),
      differential:
        s.differential === "off" || s.differential === "noise"
          ? s.differential
          : "exact",
      effort: toEffort(s.effort),
      videoEffort: toVideoEffort(s.videoEffort),
      blendAlpha:
        typeof s.blendAlpha === "number" && Number.isFinite(s.blendAlpha)
          ? Math.max(0, Math.min(100, Math.round(s.blendAlpha)))
          : 100,
      blendSecondModel: toModelName(s.blendSecondModel),
      faceRestore: Boolean(s.faceRestore),
      faceRestoreStrength:
        typeof s.faceRestoreStrength === "number" &&
        Number.isFinite(s.faceRestoreStrength)
          ? Math.max(0, Math.min(100, Math.round(s.faceRestoreStrength)))
          : 70,
    },
  };
}

export function serializeRecipes(recipes: UpscaylRecipe[]): string {
  return JSON.stringify(
    {
      schemaVersion: 1,
      exportedAt: new Date().toISOString(),
      recipes: recipes.map((r) => ({ ...r, builtin: false })),
    },
    null,
    2,
  );
}

export function parseRecipesJson(jsonText: string): UpscaylRecipe[] {
  const parsed = JSON.parse(jsonText);
  const rawList = Array.isArray(parsed)
    ? parsed
    : Array.isArray(parsed?.recipes)
      ? parsed.recipes
      : [];
  const valid: UpscaylRecipe[] = [];
  for (const item of rawList) {
    const cleaned = sanitizeRecipe(item);
    if (cleaned) {
      valid.push({ ...cleaned, builtin: false });
    }
  }
  return valid;
}

/**
 * Give imported recipes an id of their own where theirs is taken or belongs to
 * the built in ones: those could be neither selected nor deleted.
 */
export function assignRecipeIds(
  imported: UpscaylRecipe[],
  existing: UpscaylRecipe[],
): UpscaylRecipe[] {
  const taken = new Set([...BUILTIN_RECIPES, ...existing].map((r) => r.id));
  let counter = 0;
  return imported.map((recipe) => {
    let { id } = recipe;
    while (taken.has(id) || id.startsWith("builtin-")) {
      counter += 1;
      id = `custom-${Date.now()}-${counter}`;
    }
    taken.add(id);
    return { ...recipe, id };
  });
}
