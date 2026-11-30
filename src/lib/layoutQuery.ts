import type { QueryClient, QueryKey } from "@tanstack/react-query";

export type LayoutGroupBy = "extension" | null;

/**
 * Queries that walk a whole subtree or folder (a layout grouped by
 * extension, a full list) refresh at this pace during a scan instead of on
 * every progress tick.
 */
export const FULL_REFRESH_MS = 3000;

export function layoutQueryKey(
  scanId: string | undefined,
  focusId: number | null,
  depth: number,
  maxChildren: number,
  metric: string,
  ext: string | null,
  groupBy: LayoutGroupBy,
) {
  return [
    "layout",
    scanId,
    focusId,
    depth,
    maxChildren,
    metric,
    ext,
    groupBy,
  ] as const;
}

export function isGroupedLayoutKey(queryKey: QueryKey): boolean {
  return queryKey[0] === "layout" && queryKey[7] === "extension";
}

/**
 * A list that loads every row of a folder or a whole-subtree filter walks
 * all of it; like a grouped layout it refreshes at the slower pace.
 */
export function isFullListKey(queryKey: QueryKey): boolean {
  return (
    queryKey[0] === "children" &&
    (queryKey.at(-1) === "all" || queryKey[2] === "filter")
  );
}

/**
 * The queries a scan progress tick makes stale: every list and layout of the
 * scan, leaving out grouped layouts and full lists unless `refreshFull`.
 */
export function scanProgressKeys(
  client: QueryClient,
  scanId: string,
  refreshFull: boolean,
): QueryKey[] {
  const cache = client.getQueryCache();
  const queries = [
    ...cache.findAll({ queryKey: ["children", scanId] }),
    ...cache.findAll({ queryKey: ["layout", scanId] }),
  ];
  return queries
    .map((query) => query.queryKey)
    .filter(
      (key) => refreshFull || (!isGroupedLayoutKey(key) && !isFullListKey(key)),
    );
}
