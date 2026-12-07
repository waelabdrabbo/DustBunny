import { useCallback, useEffect, useMemo, useState } from "react";
import { keepPreviousData, useQueries, useQuery } from "@tanstack/react-query";
import { api } from "@/lib/api";
import { FILTER_SETTLE_MS, toScanFilterClauses } from "@/lib/chartFilter";
import { HIDDEN_NODE_ID } from "@/lib/hidden";
import {
  EMPTY_SELECTION,
  pruneSelection,
  selectRow,
  type SelectMode,
  type SelectionState,
} from "@/lib/selection";
import type { ChartMetric, LayoutNode, NodeRow, SearchHit } from "@/lib/types";
import { layoutRow, rowBytes } from "./useRowActions";

export type ListSortField = "size" | "name" | "items" | "mtime";

export interface ListSort {
  field: ListSortField;
  desc: boolean;
}

/** One line of the table or a column. */
export type ListItem =
  | {
      kind: "row";
      key: string;
      row: NodeRow;
      /** The chart node, when the layout reaches this deep. */
      node: LayoutNode | null;
      parentId: number;
      /** A real file or folder; an extension group is not. */
      actionable: boolean;
      expandable: boolean;
    }
  | { kind: "hidden"; key: string; bytes: number };

export interface FolderPage {
  rows: NodeRow[];
}

/** The most rows the backend returns for one children request. */
export const FOLDER_PAGE = 500;

const LIST_SORT_KEY = "dustbunny.listSort";
const SORT_FIELDS: readonly ListSortField[] = [
  "size",
  "name",
  "items",
  "mtime",
];

function readListSort(): ListSort {
  try {
    const stored = JSON.parse(localStorage.getItem(LIST_SORT_KEY) ?? "null");
    if (stored && SORT_FIELDS.includes(stored.field)) {
      return { field: stored.field, desc: Boolean(stored.desc) };
    }
  } catch {
    // An unreadable value falls back to the default order.
  }
  return { field: "size", desc: true };
}

/** The order the table and the columns share, remembered across launches. */
export function useListSort() {
  const [sort, setSort] = useState<ListSort>(readListSort);
  useEffect(() => {
    localStorage.setItem(LIST_SORT_KEY, JSON.stringify(sort));
  }, [sort]);
  const chooseField = useCallback(
    (field: ListSortField) => setSort({ field, desc: field !== "name" }),
    [],
  );
  const toggleField = useCallback(
    (field: ListSortField) =>
      setSort((current) =>
        current.field === field
          ? { field, desc: !current.desc }
          : { field, desc: field !== "name" },
      ),
    [],
  );
  return { sort, chooseField, toggleField };
}

function compare(a: NodeRow, b: NodeRow, sort: ListSort, metric: ChartMetric) {
  const dir = sort.desc ? -1 : 1;
  switch (sort.field) {
    case "name":
      return dir * a.name.localeCompare(b.name);
    case "items":
      return dir * (a.file_count - b.file_count);
    case "mtime":
      return dir * (a.mtime - b.mtime);
    case "size":
    default:
      return dir * (rowBytes(a, metric) - rowBytes(b, metric));
  }
}

export function sortRows(
  rows: readonly NodeRow[],
  sort: ListSort,
  metric: ChartMetric,
): NodeRow[] {
  return [...rows].sort((a, b) => compare(a, b, sort, metric));
}

/**
 * The lines under `parent`: every child once its listing has loaded, the
 * chart's laid-out children until then, and the hidden-space line at the top.
 */
export function childItems(
  parent: LayoutNode,
  page: FolderPage | undefined,
  metric: ChartMetric,
  sort: ListSort,
  options: { top: boolean; filterActive: boolean },
): ListItem[] {
  const items: ListItem[] = [];
  const laidOut = new Map(
    parent.children
      .filter((child) => !child.is_other && child.id >= 0)
      .map((child) => [child.id, child]),
  );
  const entries = page
    ? page.rows.map((row) => ({ row, node: laidOut.get(row.id) ?? null }))
    : [...laidOut.values()].map((node) => ({ row: layoutRow(node), node }));
  entries.sort((a, b) => compare(a.row, b.row, sort, metric));
  for (const { row, node } of entries) {
    const actionable = node?.ext_group === undefined;
    items.push({
      kind: "row",
      key: `${parent.id}:${row.id}`,
      row,
      node,
      parentId: parent.id,
      actionable,
      expandable:
        row.is_dir &&
        (Boolean(node && node.children.length > 0) ||
          (actionable && !options.filterActive)),
    });
  }
  const hidden = parent.children.find((child) => child.id === HIDDEN_NODE_ID);
  if (hidden && options.top) {
    items.push({
      kind: "hidden",
      key: `${parent.id}:hidden`,
      bytes: hidden.allocated,
    });
  }
  return items;
}

/** The node a row stands for, so a loaded page can be walked like a layout. */
export function itemNode(item: ListItem & { kind: "row" }): LayoutNode {
  if (item.node) return item.node;
  const { row } = item;
  return {
    id: row.id,
    name: row.name,
    kind: row.kind,
    size: row.size,
    allocated: row.allocated,
    mtime: row.mtime,
    file_count: row.file_count,
    dir_count: 0,
    flags: row.flags,
    is_dir: row.is_dir,
    is_other: false,
    other_count: 0,
    children: [],
  };
}

async function listAll(
  scanId: string,
  id: number,
  sortKey: "size" | "allocated",
  signal?: AbortSignal,
) {
  const rows: NodeRow[] = [];
  for (;;) {
    signal?.throwIfAborted();
    const page = await api.scanChildren(
      scanId,
      id,
      sortKey,
      rows.length,
      FOLDER_PAGE,
    );
    rows.push(...page.rows);
    if (!page.has_more || page.rows.length === 0) return rows;
  }
}

/**
 * Loads every child of each folder opened in the list, and of the root when
 * `rootId` is given, instead of the slice the chart lays out. The keys sit under the inspector's
 * `children` prefix, so a cleanup that refreshes one refreshes all.
 */
export function useFolderPages(
  scanId: string,
  metric: ChartMetric,
  resetKey: string,
  rootId: number | null,
) {
  const [ids, setIds] = useState<number[]>([]);
  useEffect(() => {
    setIds([]);
  }, [resetKey]);
  const loaded = useMemo(
    () =>
      rootId !== null && rootId >= 0 && !ids.includes(rootId)
        ? [rootId, ...ids]
        : ids,
    [ids, rootId],
  );
  const sortKey = metric === "logical" ? "size" : "allocated";
  const queries = useMemo(
    () =>
      loaded.map((id) => ({
        queryKey: ["children", scanId, id, sortKey, "all"] as const,
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          listAll(scanId, id, sortKey, signal),
        staleTime: 3_000,
      })),
    [loaded, scanId, sortKey],
  );
  const combine = useCallback(
    (results: readonly { data?: NodeRow[] }[]) => {
      const map = new Map<number, FolderPage>();
      loaded.forEach((id, index) => {
        const rows = results[index]?.data;
        if (rows) map.set(id, { rows });
      });
      return map;
    },
    [loaded],
  );
  const pages = useQueries({ queries, combine });
  const load = useCallback((id: number) => {
    if (id < 0) return;
    setIds((current) => (current.includes(id) ? current : [...current, id]));
  }, []);
  return { pages, load };
}

export function hitRow(hit: SearchHit): NodeRow {
  return {
    id: hit.node_id,
    name: hit.name,
    path: hit.path,
    kind: hit.kind,
    size: hit.size,
    allocated: hit.allocated,
    mtime: hit.mtime,
    file_count: hit.is_dir ? 0 : 1,
    flags: 0,
    is_dir: hit.is_dir,
  };
}

/**
 * Every entry under `nodeId` that matches the chart filter, from the whole
 * subtree rather than the laid-out slice. `null` while disabled.
 */
export function useFilterMatches(
  scanId: string,
  nodeId: number | null,
  expression: string,
  metric: ChartMetric,
  enabled: boolean,
) {
  const [settled, setSettled] = useState(expression);
  useEffect(() => {
    const timer = window.setTimeout(
      () => setSettled(expression),
      FILTER_SETTLE_MS,
    );
    return () => window.clearTimeout(timer);
  }, [expression]);
  const clauses = useMemo(() => toScanFilterClauses(settled), [settled]);
  const active =
    enabled && nodeId !== null && nodeId >= 0 && clauses.length > 0;
  const query = useQuery({
    queryKey: ["children", scanId, "filter", nodeId, metric, clauses],
    queryFn: () => api.scanFilter(scanId, nodeId!, clauses, metric),
    enabled: active,
    staleTime: 3_000,
    placeholderData: keepPreviousData,
  });
  const rows = useMemo(
    () => (active && query.data ? query.data.hits.map(hitRow) : null),
    [active, query.data],
  );
  return {
    rows,
    total: active ? (query.data?.total_matched ?? null) : null,
    truncated: active && Boolean(query.data?.truncated),
  };
}

export function selectModeFor(event: {
  shiftKey: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
}): SelectMode {
  return event.shiftKey
    ? "extend"
    : event.metaKey || event.ctrlKey
      ? "toggle"
      : "replace";
}

/**
 * Click, Shift, and Cmd/Ctrl selection over `order`, cleared by a press
 * anywhere that is not a row, the tray, a menu, or a dialog.
 */
export function useRowSelection(
  order: readonly number[],
  rowSelector: string,
  onChange: (ids: number[]) => void,
) {
  const [selection, setSelection] = useState<SelectionState>(EMPTY_SELECTION);

  useEffect(() => {
    setSelection((current) => pruneSelection(current, order));
  }, [order]);

  useEffect(() => {
    onChange(selection.ids);
  }, [onChange, selection.ids]);

  useEffect(() => {
    if (selection.ids.length === 0) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (
        target.closest(
          `${rowSelector}, .inspector-tray, [role='menu'], [role='dialog'], [role='alertdialog']`,
        )
      ) {
        return;
      }
      setSelection(EMPTY_SELECTION);
    };
    window.addEventListener("pointerdown", onPointerDown);
    return () => window.removeEventListener("pointerdown", onPointerDown);
  }, [rowSelector, selection.ids.length]);

  const select = useCallback(
    (id: number, mode: SelectMode) =>
      setSelection((current) => selectRow(current, order, id, mode)),
    [order],
  );
  const clear = useCallback(() => setSelection(EMPTY_SELECTION), []);
  const selected = useMemo(() => new Set(selection.ids), [selection.ids]);
  return { selection, selected, select, clear };
}
