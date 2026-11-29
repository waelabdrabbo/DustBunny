import { useState } from "react";
import type { ScanProgress } from "./types";

/**
 * How far a scan has come, from 0 to 1: bytes against what the volume or
 * source reports in use when either is known, otherwise directories listed
 * against directories found. `null` before the scan has reported anything it
 * can be measured by.
 */
export function scanShare(
  progress: ScanProgress | null | undefined,
  usedBytes?: number | null,
): number | null {
  if (!progress) return null;
  const expected =
    usedBytes && usedBytes > 0 ? usedBytes : (progress.expected_bytes ?? 0);
  if (expected > 0) return Math.min(1, progress.allocated / expected);
  const pending = progress.dirs_pending ?? 0;
  if (pending <= 0) return null;
  return progress.dirs_visited / (progress.dirs_visited + pending);
}

/**
 * Holds the highest share seen for `key`, so an estimate that dips while the
 * work grows never moves a bar backwards.
 */
export function useSteadyShare(
  share: number | null,
  key: string | null | undefined,
): number | null {
  const [held, setHeld] = useState<{
    key: string | null | undefined;
    share: number | null;
  }>({ key, share });
  const base = held.key === key ? held.share : null;
  const next = share !== null && (base === null || share > base) ? share : base;
  if (held.key !== key || held.share !== next) {
    setHeld({ key, share: next });
  }
  return next;
}
