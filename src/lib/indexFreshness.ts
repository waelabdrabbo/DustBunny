import type { IndexLiveState, IndexStatus } from "./types";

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

export function indexFreshnessTimestamp(
  status: Pick<IndexStatus, "built_at" | "updated_at"> | null | undefined,
): string | null {
  return status?.updated_at ?? status?.built_at ?? null;
}

export function isIndexStatusStale(
  status:
    | Pick<IndexStatus, "built_at" | "updated_at" | "live_state">
    | null
    | undefined,
  now = Date.now(),
): boolean {
  const live: IndexLiveState = status?.live_state ?? "off";
  if (live === "watching" || live === "syncing") return false;
  if (live === "out_of_sync") return true;
  return isIndexStale(indexFreshnessTimestamp(status), now);
}
