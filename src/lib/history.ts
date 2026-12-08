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

/** A path as it reads in a location key, with a trailing separator dropped. */
export function pathKey(path: string): string {
  return stripVerbatim(path).replace(TRAILING_SEPARATORS, "");
}

/** `\\?\C:\x` reads as `C:\x` and `\\?\UNC\host\share` as `\\host\share`. */
function stripVerbatim(path: string): string {
  if (!path.startsWith("\\\\?\\")) return path;
  const rest = path.slice(4);
  if (/^UNC\\/i.test(rest)) return `\\\\${rest.slice(4)}`;
  return /^[A-Za-z]:[\\/]/.test(rest) ? rest : path;
}

/**
 * Where a run looked: its roots as a set, so `A, B` and `B, A` are one location
 * and a trailing separator does not split it. A run with no roots has no
 * location, so it stands on its own.
 */
export function locationKey(scan: Pick<LocatedScan, "id" | "roots">): string {
  const roots = scan.roots.map((root) => pathKey(root.display_path));
  return roots.length ? roots.sort().join("\n") : `scan:${scan.id}`;
}

/** The recorded runs at a path, newest first, when that path was scanned alone. */
export function runsForPath<T extends LocatedScan>(
  runs: Map<string, T[]>,
  path: string,
): T[] | undefined {
  return runs.get(pathKey(path));
}

/** The locations a set of mount points owns, so a disk surface can claim them. */
export function volumeLocationKeys(mounts: readonly string[]): Set<string> {
  return new Set(mounts.map(pathKey));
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
