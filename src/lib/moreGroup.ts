import type { ChartMetric, ExtensionStat, LayoutNode, NodeRow } from "./types";

export const DEFAULT_INSPECTOR_ROW_HEIGHT = 48;
export const MIN_ADAPTIVE_ITEMS = 4;
export const MAX_ADAPTIVE_ITEMS = 48;

/** The filtered chart's remainder slice; it has no tree row of its own. */
export const FILTER_MORE_NODE_ID = -3;

export interface FilteredRemainder {
  /** Fetched rows the capped listing hides. */
  ids: readonly number[];
  /** Every match the listing folds away, fetched or not. */
  count: number;
  /** Metric bytes of those matches. */
  bytes: number;
}

export interface MoreGroupFrame {
  /** Starting index in the folder's metric-sorted children for this page. */
  offset: number;
  /** Number of entries folded into this remainder group. */
  count: number;
  /** Allocated bytes of this remainder group. */
  allocated: number;
  /** Logical bytes of this remainder group. */
  size: number;
}

/**
 * Total rows (items plus an optional remainder row) that fit inside the
 * inspector list without scrolling. Returns null when layout height is zero.
 */
export function fitItemCount(
  listHeight: number,
  rowHeight = DEFAULT_INSPECTOR_ROW_HEIGHT,
  reservedRows = 0,
  gap = 0,
): number | null {
  if (!Number.isFinite(listHeight) || listHeight <= 0) return null;
  const spacing = Math.max(0, gap);
  const step = Math.max(28, rowHeight) + spacing;
  const available =
    Math.floor((listHeight + spacing) / step) - Math.max(0, reservedRows);
  return Math.max(MIN_ADAPTIVE_ITEMS, Math.min(MAX_ADAPTIVE_ITEMS, available));
}

/** How many real rows to fetch for a drilled remainder group so total rows fit. */
export function groupPageLimit(groupCount: number, totalSlots: number): number {
  const slots = Math.max(2, totalSlots);
  return groupCount > slots ? slots - 1 : slots;
}

/** A chart child built from a folder row, for the filtered chart. */
export function rowLayoutNode(row: NodeRow): LayoutNode {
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

/**
 * The filtered chart's root: the base layout's kept children plus any matching
 * rows it never listed, with the rows the capped listing hides replaced by one
 * remainder slice.
 */
export function buildFilteredRowsNode(
  base: LayoutNode,
  rows: readonly NodeRow[],
  remainder: FilteredRemainder | null,
): LayoutNode {
  const known = new Set(base.children.map((child) => child.id));
  const extras = rows
    .filter((row) => row.id >= 0 && !known.has(row.id))
    .map(rowLayoutNode);
  const hidden = new Set(remainder?.ids ?? []);
  const kept = [...base.children, ...extras].filter(
    (child) => !hidden.has(child.id),
  );
  if (!remainder && extras.length === 0) return base;
  const children =
    remainder && remainder.count > 0
      ? [...kept, buildFilterRemainderNode(remainder)]
      : kept;
  return {
    ...base,
    size: children.reduce((sum, node) => sum + node.size, 0),
    allocated: children.reduce((sum, node) => sum + node.allocated, 0),
    file_count: children.reduce((sum, node) => sum + node.file_count, 0),
    dir_count: children.filter((node) => node.is_dir).length,
    children,
  };
}

function buildFilterRemainderNode(remainder: FilteredRemainder): LayoutNode {
  return {
    id: FILTER_MORE_NODE_ID,
    name: "",
    kind: "other",
    size: remainder.bytes,
    allocated: remainder.bytes,
    mtime: 0,
    file_count: remainder.count,
    dir_count: 0,
    flags: 0,
    is_dir: false,
    is_other: true,
    other_count: remainder.count,
    children: [],
  };
}

export function buildGroupLayoutNode(
  frame: MoreGroupFrame,
  rows: readonly NodeRow[],
  total: number,
  label: string,
  metric: ChartMetric,
): LayoutNode {
  const rowNodes: LayoutNode[] = rows.map((row) => ({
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
  }));

  const shownAllocated = rows.reduce((sum, row) => sum + row.allocated, 0);
  const shownSize = rows.reduce((sum, row) => sum + row.size, 0);
  const remainingByTotal = total > 0 ? total - frame.offset - rows.length : 0;
  const remainingCount = Math.max(
    0,
    total > 0 ? remainingByTotal : frame.count - rows.length,
  );
  const remainingAllocated = Math.max(0, frame.allocated - shownAllocated);
  const remainingSize = Math.max(0, frame.size - shownSize);
  const hasRemainingMetric =
    metric === "logical" ? remainingSize > 0 : remainingAllocated > 0;

  const children = [...rowNodes];
  if (remainingCount > 0 && hasRemainingMetric) {
    children.push({
      id: -(frame.offset + rows.length + 100),
      name: "",
      kind: "other",
      size: remainingSize,
      allocated: remainingAllocated,
      mtime: 0,
      file_count: remainingCount,
      dir_count: 0,
      flags: 0,
      is_dir: false,
      is_other: true,
      other_count: remainingCount,
      children: [],
    });
  }

  return {
    id: -(frame.offset + 10),
    name: label,
    kind: "dir",
    size: Math.max(frame.size, shownSize),
    allocated: Math.max(frame.allocated, shownAllocated),
    mtime: 0,
    file_count: frame.count,
    dir_count: 0,
    flags: 0,
    is_dir: true,
    is_other: false,
    other_count: 0,
    children,
  };
}

const EXT_GROUP_ID_BASE = 0x7000_0000;

export function buildExtensionGroupLayoutNode(
  frame: MoreGroupFrame,
  entries: readonly ExtensionStat[],
  total: number,
  label: string,
  metric: ChartMetric,
  noExtensionLabel: string,
): LayoutNode {
  const rowNodes: LayoutNode[] = entries.map((entry, index) => ({
    id: EXT_GROUP_ID_BASE + frame.offset + index,
    name: entry.ext ? `.${entry.ext}` : noExtensionLabel,
    kind: "dir",
    size: entry.logical,
    allocated: entry.allocated,
    mtime: 0,
    file_count: entry.files,
    dir_count: 0,
    flags: 0,
    is_dir: true,
    is_other: false,
    other_count: 0,
    ext_group: entry.ext,
    children: [],
  }));

  const shownAllocated = entries.reduce(
    (sum, entry) => sum + entry.allocated,
    0,
  );
  const shownSize = entries.reduce((sum, entry) => sum + entry.logical, 0);
  const remainingByTotal =
    total > 0 ? total - frame.offset - entries.length : 0;
  const remainingCount = Math.max(
    0,
    total > 0 ? remainingByTotal : frame.count - entries.length,
  );
  const remainingAllocated = Math.max(0, frame.allocated - shownAllocated);
  const remainingSize = Math.max(0, frame.size - shownSize);
  const hasRemainingMetric =
    metric === "logical" ? remainingSize > 0 : remainingAllocated > 0;

  const children = [...rowNodes];
  if (remainingCount > 0 && hasRemainingMetric) {
    children.push({
      id: -(frame.offset + entries.length + 100),
      name: "",
      kind: "other",
      size: remainingSize,
      allocated: remainingAllocated,
      mtime: 0,
      file_count: remainingCount,
      dir_count: 0,
      flags: 0,
      is_dir: false,
      is_other: true,
      other_count: remainingCount,
      children: [],
    });
  }

  return {
    id: -(frame.offset + 10),
    name: label,
    kind: "dir",
    size: Math.max(frame.size, shownSize),
    allocated: Math.max(frame.allocated, shownAllocated),
    mtime: 0,
    file_count: frame.count,
    dir_count: 0,
    flags: 0,
    is_dir: true,
    is_other: false,
    other_count: 0,
    children,
  };
}
