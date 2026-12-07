import { useCallback, useMemo } from "react";
import { keepPreviousData, useQueries, useQuery } from "@tanstack/react-query";
import { api } from "@/lib/api";
import type {
  ChartMetric,
  ExtensionFileRow,
  ExtensionStat,
  NodeRow,
} from "@/lib/types";
import { FOLDER_PAGE, type ListSort } from "./listItems";

export interface ExtensionEntry {
  ext: string;
  stat: ExtensionStat;
  bytes: number;
  /** A negative id, so an extension row never collides with a real file. */
  id: number;
}

/** The first id an extension row can take; real nodes are positive. */
const EXTENSION_ID_BASE = 1000;

export function extensionLabel(ext: string, noExtension: string): string {
  return ext ? `.${ext}` : noExtension;
}

export function extensionFileRow(file: ExtensionFileRow): NodeRow {
  return {
    id: file.id,
    name: file.name,
    path: file.path,
    kind: "file",
    size: file.size,
    allocated: file.allocated,
    mtime: file.mtime,
    file_count: 1,
    flags: 0,
    is_dir: false,
  };
}

export function sortExtensions(
  entries: readonly ExtensionEntry[],
  sort: ListSort,
): ExtensionEntry[] {
  const dir = sort.desc ? -1 : 1;
  return [...entries].sort((a, b) => {
    switch (sort.field) {
      case "name":
        return dir * a.ext.localeCompare(b.ext);
      case "items":
        return dir * (a.stat.files - b.stat.files);
      case "mtime":
        return 0;
      case "size":
      default:
        return dir * (a.bytes - b.bytes);
    }
  });
}

/** The server order that follows the shared sort; files have no item count. */
export function extensionSortKey(sort: ListSort): "size" | "name" | "mtime" {
  if (sort.field === "name") return "name";
  if (sort.field === "mtime") return "mtime";
  return "size";
}

/** Every file of one extension, page by page, the way a folder is listed. */
async function listExtensionFiles(
  scanId: string,
  focusId: number | null,
  ext: string,
  sortKey: "size" | "name" | "mtime",
  metric: ChartMetric,
  signal?: AbortSignal,
) {
  const rows: ExtensionFileRow[] = [];
  for (;;) {
    signal?.throwIfAborted();
    const page = await api.scanExtensionFiles(
      scanId,
      focusId,
      ext,
      sortKey,
      metric,
      rows.length,
      FOLDER_PAGE,
    );
    rows.push(...page.rows);
    if (!page.has_more || page.rows.length === 0) return rows;
  }
}

export function useExtensionEntries(
  scanId: string,
  focusId: number | null,
  metric: ChartMetric,
  enabled = true,
) {
  const query = useQuery({
    queryKey: ["extensions", scanId, focusId, metric],
    queryFn: () => api.scanExtensions(scanId, focusId, metric, 500),
    enabled: enabled && Boolean(scanId),
    staleTime: 3_000,
    placeholderData: keepPreviousData,
  });
  const entries = useMemo<ExtensionEntry[]>(() => {
    const data = query.data;
    if (!data) return [];
    return data.entries.map((stat, index) => ({
      ext: stat.ext,
      stat,
      bytes: metric === "logical" ? stat.logical : stat.allocated,
      id: -EXTENSION_ID_BASE - index,
    }));
  }, [query.data, metric]);
  const totalBytes = query.data
    ? metric === "logical"
      ? query.data.total_logical
      : query.data.total_allocated
    : 0;
  return { ...query, entries, totalBytes };
}

/**
 * Loads all the files of each opened extension. The keys sit under the
 * inspector's `extensionFiles` prefix, so a cleanup that refreshes one
 * refreshes every column and every expanded row.
 */
export function useExtensionFileRows(
  scanId: string,
  focusId: number | null,
  exts: readonly string[],
  sortKey: "size" | "name" | "mtime",
  metric: ChartMetric,
) {
  const queries = useMemo(
    () =>
      exts.map((ext) => ({
        queryKey: [
          "extensionFiles",
          scanId,
          focusId,
          ext,
          sortKey,
          metric,
          "all",
        ] as const,
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          listExtensionFiles(scanId, focusId, ext, sortKey, metric, signal),
        staleTime: 3_000,
        placeholderData: keepPreviousData,
      })),
    [exts, focusId, metric, scanId, sortKey],
  );
  const combine = useCallback(
    (results: readonly { data?: ExtensionFileRow[] }[]) => {
      const map = new Map<string, NodeRow[]>();
      exts.forEach((ext, index) => {
        const rows = results[index]?.data;
        if (rows) map.set(ext, rows.map(extensionFileRow));
      });
      return map;
    },
    [exts],
  );
  return useQueries({ queries, combine });
}
