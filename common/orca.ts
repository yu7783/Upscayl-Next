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

/** How much work "Automatic" puts into a picture. */
export const EFFORTS = ["low", "medium", "high", "xhigh"] as const;

export type Effort = (typeof EFFORTS)[number];

/** The same in every language. */
export const EFFORT_NAMES: Record<Effort, string> = {
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "XHigh",
};

export const isEffort = (value: unknown): value is Effort =>
  (EFFORTS as readonly unknown[]).includes(value);

/**
 * What "Automatic" does with a picture of this kind, sent and shown in the
 * place of a model id. See effort.rs.
 */
export const autoPlanId = (
  effort: Effort,
  kind: "photo" | "anime" | "text",
): string => `orca-auto-${effort}-${kind}`;

/** The effort in such an id, or null for any other model. */
export const planEffort = (id: string): Effort | null => {
  const effort = /^orca-auto-([a-z]+)-(photo|anime|text)$/.exec(id)?.[1];
  return isEffort(effort) ? effort : null;
};

/** Used when a file cannot be looked at. */
export const AUTO_FALLBACK_MODEL = "upscayl-standard-4x";
