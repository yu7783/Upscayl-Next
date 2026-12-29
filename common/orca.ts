/** The ids of our own models, "Orca SR". */
export const ORCA_AUTO_ID = "orca-sr-auto-x2";

/** The translation key of each, without the namespace. */
export const ORCA_KEYS = {
  "orca-sr-auto-x2": "AUTO",
  "orca-sr-core-x2": "CORE",
  "orca-sr-real-x2": "REAL",
  "orca-sr-anime-x2": "ANIME",
} as const;

export type OrcaId = keyof typeof ORCA_KEYS;

/** The model that "Auto" mixes into drawn scenes of a video at high effort. */
export const ANIME_VIDEO_ID = "realesr-animevideov3-x2";

/**
 * How much work "Auto" may do. The levels that are offered, in the order shown;
 * the Rust side keeps its own list in effort.rs.
 */
export const EFFORT_LEVELS = ["low", "medium", "high", "xhigh"] as const;

export type Effort = (typeof EFFORT_LEVELS)[number];

/** Low and medium do the same for a video, so only medium is offered there. */
export const VIDEO_EFFORT_LEVELS = ["medium", "high", "xhigh"] as const;

export const DEFAULT_EFFORT: Effort = "medium";

/** Anything unknown or missing, such as from storage or a recipe, is medium. */
export const toEffort = (value: unknown): Effort =>
  EFFORT_LEVELS.find((level) => level === value) ?? DEFAULT_EFFORT;

export const toVideoEffort = (value: unknown): Effort =>
  VIDEO_EFFORT_LEVELS.find((level) => level === value) ?? DEFAULT_EFFORT;

/**
 * The levels above medium look at each picture on its own and may run more than
 * one model, so the id "Auto" stays in their jobs.
 */
export const effortMixes = (effort: unknown): boolean =>
  effort === "high" || effort === "xhigh";

/** What "Auto" takes for a picture that cannot be looked at. */
export const fallbackModel = (effort: Effort): string => {
  if (effortMixes(effort)) return ORCA_AUTO_ID;
  return effort === "low" ? "upscayl-lite-4x" : "upscayl-standard-4x";
};

/** The models that will run, as the analysis says. */
export const runningModels = (analysis: {
  suggestedModel: string;
  models?: string[];
}): string[] =>
  analysis.models?.length ? analysis.models : [analysis.suggestedModel];

/**
 * The model to name for a video. "Auto" is offered with and without members;
 * only an app without the files of the family shows the general model.
 */
export const shownVideoModel = (
  id: string,
  family: { auto: string | null } | null,
): string =>
  id === ORCA_AUTO_ID && family && !family.auto ? "orca-sr-core-x2" : id;

export const isOrcaId = (id: string): id is OrcaId =>
  Object.prototype.hasOwnProperty.call(ORCA_KEYS, id);
