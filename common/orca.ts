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

export const isOrcaId = (id: string): id is OrcaId =>
  Object.prototype.hasOwnProperty.call(ORCA_KEYS, id);

/** Used when a file cannot be looked at. */
export const AUTO_FALLBACK_MODEL = "upscayl-standard-4x";
