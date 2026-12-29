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

/** The part of `OrcaFamily` that says which members are there. */
type Members = { real: string | null; anime: string | null } | null;

/**
 * How much work "Auto" may do for a picture. The levels that are offered, in
 * the order shown; the Rust side keeps its own list in effort.rs.
 */
export const EFFORT_LEVELS = ["low", "medium"] as const;

export type Effort = (typeof EFFORT_LEVELS)[number];

export const DEFAULT_EFFORT: Effort = "medium";

/** Anything unknown or missing, such as from storage or a recipe, is medium. */
export const toEffort = (value: unknown): Effort =>
  EFFORT_LEVELS.find((level) => level === value) ?? DEFAULT_EFFORT;

/** For videos "Auto" mixes, so it needs something to mix. */
export const videoAutoOffered = (family: Members): boolean =>
  Boolean(family?.real || family?.anime);

/**
 * The model to name for a video. Without members "Auto" is the general model;
 * the stored id stays, so it mixes again as soon as members are there.
 */
export const shownVideoModel = (id: string, family: Members): string =>
  id === ORCA_AUTO_ID && !videoAutoOffered(family) ? "orca-sr-core-x2" : id;

export const isOrcaId = (id: string): id is OrcaId =>
  Object.prototype.hasOwnProperty.call(ORCA_KEYS, id);

/** Used when a file cannot be looked at. */
export const AUTO_FALLBACK_MODEL = "upscayl-standard-4x";
