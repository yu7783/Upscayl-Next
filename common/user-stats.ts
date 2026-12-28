export const EMPTY_STATS = {
  totalUpscayls: 0,
  doubleUpscayls: 0,
  batchUpscayls: 0,
  imageUpscayls: 0,
  averageUpscaylTime: 0,
  lastUpscaylDuration: 0,
  lastUsedAt: 0,
};

export type UserStats = typeof EMPTY_STATS;

/** Stored statistics can lack numbers, such as those of an older version. */
export const fillStats = (stored: unknown): UserStats => {
  const found = (stored ?? {}) as Partial<Record<keyof UserStats, unknown>>;
  const filled = { ...EMPTY_STATS };
  for (const key of Object.keys(filled) as Array<keyof UserStats>) {
    const value = found[key];
    if (Number.isFinite(value)) filled[key] = value as number;
  }
  return filled;
};
