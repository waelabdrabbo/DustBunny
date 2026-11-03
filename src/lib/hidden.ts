import type { LayoutNode } from "@/lib/types";

/** The slice that stands for used space no scanned file accounts for. */
export const HIDDEN_NODE_ID = -1;

/** Its rows are listed underneath it and are not drillable on their own. */
const HIDDEN_ROW_ID = -2;

export interface HiddenSlice {
  name: string;
  bytes: number;
}

/**
 * A chart node for the hidden-space breakdown.
 *
 * It is a directory so clicking it drills in, sized by the bytes it stands for,
 * and carries its rows as children so the chart paints them as a second ring
 * without asking the backend for a node that does not exist.
 */
export function buildHiddenNode(
  name: string,
  slices: readonly HiddenSlice[],
): LayoutNode | null {
  const total = slices.reduce((sum, slice) => sum + Math.max(0, slice.bytes), 0);
  if (total <= 0) return null;
  const children: LayoutNode[] = slices
    .filter((slice) => slice.bytes > 0)
    .map((slice, index) => ({
      id: HIDDEN_ROW_ID - index,
      name: slice.name,
      kind: "other",
      size: slice.bytes,
      allocated: slice.bytes,
      mtime: 0,
      child_count: 0,
      file_count: 0,
      dir_count: 0,
      flags: 0,
      is_dir: false,
      is_other: false,
      other_count: 0,
      children: [],
    }));
  return {
    id: HIDDEN_NODE_ID,
    name,
    kind: "other",
    size: total,
    allocated: total,
    mtime: 0,
    child_count: children.length,
    file_count: 0,
    dir_count: 0,
    flags: 0,
    is_dir: true,
    is_other: false,
    other_count: 0,
    children,
  };
}
