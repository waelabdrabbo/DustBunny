/** The index is rebuilt by hand, so its age is the only freshness signal. */
export const INDEX_STALE_DAYS = 7;

const MS_PER_DAY = 24 * 60 * 60 * 1000;

/**
 * Whole days since the index was built. A missing or unparsable timestamp has
 * no age, and a clock that jumped backwards never makes the index look stale.
 */
export function indexAgeDays(
  builtAt: string | null | undefined,
  now = Date.now(),
): number | null {
  if (!builtAt) return null;
  const built = Date.parse(builtAt);
  if (Number.isNaN(built)) return null;
  return Math.floor(Math.max(0, now - built) / MS_PER_DAY);
}

export function isIndexStale(
  builtAt: string | null | undefined,
  now = Date.now(),
): boolean {
  const age = indexAgeDays(builtAt, now);
  return age !== null && age >= INDEX_STALE_DAYS;
}
