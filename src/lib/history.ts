/** The parts of a history record needed to tell which location a run measured. */
export type LocatedScan = {
  id: string;
  created_at: string;
  roots: ReadonlyArray<{ display_path: string }>;
};

const TRAILING_SEPARATORS = /[\\/]+$/;

/** Newest first, matching the snapshot store's own `created_at` ordering. */
function byNewest(a: LocatedScan, b: LocatedScan): number {
  if (a.created_at === b.created_at) return 0;
  return a.created_at < b.created_at ? 1 : -1;
}

/**
 * Where a run looked: its roots as a set, so `A, B` and `B, A` are one location
 * and a trailing separator does not split it. A run with no roots has no
 * location, so it stands on its own.
 */
export function locationKey(scan: Pick<LocatedScan, "id" | "roots">): string {
  const roots = scan.roots.map((root) =>
    root.display_path.replace(TRAILING_SEPARATORS, ""),
  );
  return roots.length ? roots.sort().join("\n") : `scan:${scan.id}`;
}

/**
 * Recorded runs grouped by location. Each group is newest first, so its first
 * entry is that location's latest run; groups are ordered by the same rule.
 */
export function runsByLocation<T extends LocatedScan>(
  scans: readonly T[],
): Map<string, T[]> {
  const groups = new Map<string, T[]>();
  for (const scan of [...scans].sort(byNewest)) {
    const key = locationKey(scan);
    const runs = groups.get(key);
    if (runs) runs.push(scan);
    else groups.set(key, [scan]);
  }
  return groups;
}

/** The latest run at each location, newest location first. */
export function latestPerLocation<T extends LocatedScan>(
  scans: readonly T[],
  limit = Number.POSITIVE_INFINITY,
): T[] {
  const latest: T[] = [];
  for (const runs of runsByLocation(scans).values()) {
    latest.push(runs[0]!);
    if (latest.length === limit) break;
  }
  return latest;
}
