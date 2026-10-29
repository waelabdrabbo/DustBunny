import {
  hierarchy,
  partition,
  type HierarchyNode,
  type HierarchyRectangularNode,
} from "d3-hierarchy";
import type { ChartMetric, LayoutNode } from "@/lib/types";

export type LaidNode = HierarchyRectangularNode<LayoutNode>;

/**
 * The narrowest arc, in CSS pixels, a slice may have and still be a pointer
 * target. Siblings below it are folded into their parent's remainder instead of
 * being painted as hairlines nobody can hit.
 */
export const MIN_SLICE_ARC_PX = 12;

/** The thinnest ring, in CSS pixels, a slice may have and still be a target. */
export const MIN_SLICE_THICKNESS_PX = 8;

/** Breathing room between the outermost ring and the pane's edge. */
const PANE_PADDING_PX = 10;

/**
 * Where the centre disc ends, as a fraction of the outer radius. Kept small so
 * the rings, not the spindle hole, are what fills the pane.
 */
const CENTER_FRACTION = 0.2;

/**
 * Each ring is this fraction of the width of the one inside it. Inner rings are
 * where a folder's own children live, so they get the room; the outer rings
 * still reach the edge and stay thick enough to hit.
 */
const RING_FALLOFF = 0.45;

/** One slice as drawn: partition angles and the radii the band was painted at. */
export interface DrawnSlice {
  node: LaidNode;
  /** Radians from twelve o'clock, clockwise. */
  x0: number;
  x1: number;
  y0: number;
  y1: number;
}

/**
 * The slice under a pointer, or null. Angles are the partition's own (twelve
 * o'clock, clockwise), which is also what the canvas is told after shifting:
 * hit testing and drawing must use one convention or a click lands a quarter
 * turn away from the slice it names.
 */
export function sliceAt(
  slices: readonly DrawnSlice[],
  x: number,
  y: number,
  cx: number,
  cy: number,
): DrawnSlice | null {
  const dx = x - cx;
  const dy = y - cy;
  const radius = Math.hypot(dx, dy);
  let angle = Math.atan2(dy, dx) + Math.PI / 2;
  if (angle < 0) angle += Math.PI * 2;
  let best: DrawnSlice | null = null;
  for (const slice of slices) {
    if (
      angle >= slice.x0 &&
      angle <= slice.x1 &&
      radius >= slice.y0 &&
      radius <= slice.y1
    ) {
      if (!best || slice.node.depth > best.node.depth) best = slice;
    }
  }
  return best;
}

export interface SunburstLayout {
  /** The partitioned tree, already pruned to its clickable slices. */
  root: LaidNode;
  /** Every slice to draw, depth first, root excluded. */
  nodes: LaidNode[];
  /** Radius of the centre disc. */
  innerRadius: number;
  /**
   * Palette slot for a slice. Non-negative values name a branch of the focused
   * folder; `-1` marks the remainder group, which has no branch of its own.
   */
  branchOf: (node: LaidNode) => number;
}

/**
 * Lays out one sunburst at the pane's current size.
 *
 * An individual slice is only drawn when a pointer can land on it: it must be
 * at least `MIN_SLICE_ARC_PX` wide at its inner edge and
 * `MIN_SLICE_THICKNESS_PX` thick. Everything smaller is folded into one truthful
 * remainder per parent, and a remainder too thin to see is left off rather than
 * painted as a hairline. Depth is capped by the same thickness, so a seven-ring
 * setting in a short pane draws fewer, usable rings rather than skimming
 * everything away.
 *
 * Folding never changes a parent's angle: hidden siblings are replaced by one
 * slice holding exactly their bytes, so every visible proportion stays true.
 */
export function layoutSunburst(
  focus: LayoutNode,
  metric: ChartMetric,
  width: number,
  height: number,
): SunburstLayout | null {
  if (
    !Number.isFinite(width) ||
    !Number.isFinite(height) ||
    width < 40 ||
    height < 40
  ) {
    return null;
  }
  const maxRadius = Math.max(20, Math.min(width, height) / 2 - PANE_PADDING_PX);
  const innerRadius = maxRadius * CENTER_FRACTION;
  const available = maxRadius - innerRadius;
  const source = measure(hierarchy(focus), metric);

  // Rings share one thickness, so the pane can only hold so many of them before
  // the outer ones stop being targets. Deeper entries are not dropped: they are
  // part of the slice that holds them and stay in the remainder below.
  const radiiFor = (rings: number): number[] => {
    const weights = Array.from({ length: rings }, (_, index) =>
      Math.pow(RING_FALLOFF, index),
    );
    const total = weights.reduce((sum, weight) => sum + weight, 0);
    const radii = [innerRadius];
    for (const weight of weights) {
      const previous = radii[radii.length - 1] ?? innerRadius;
      radii.push(previous + (available * weight) / total);
    }
    return radii;
  };
  let depth = Math.max(1, source.height);
  let radii = radiiFor(depth);
  while (
    depth > 1 &&
    (radii[depth] ?? 0) - (radii[depth - 1] ?? 0) < MIN_SLICE_THICKNESS_PX
  ) {
    depth -= 1;
    radii = radiiFor(depth);
  }

  // First pass: the geometry each slice would have if nothing were folded.
  // Folding replaces hidden siblings with a slice of their exact total, so a
  // slice that is too small here stays too small after the fold, and one that
  // is large enough only grows when the rings are recalculated for the capped
  // depth.
  const preview = partition<LayoutNode>().size([Math.PI * 2, maxRadius])(
    source,
  );
  const kept = new Set<HierarchyNode<LayoutNode>>();
  preview.each((node) => {
    if (node.depth === 0) {
      kept.add(node);
      return;
    }
    if (node.depth > depth || !node.parent || !kept.has(node.parent)) return;
    // The preview's own radii belong to the uncapped tree; use the radii the
    // capped tree will actually draw, or a deep setting would fold ring one
    // away before the cap had a chance to widen it.
    const ringStart = radii[node.depth - 1] ?? innerRadius;
    const ringEnd = radii[node.depth] ?? maxRadius;
    const arc = (node.x1 - node.x0) * (ringStart + 1);
    if (
      arc >= MIN_SLICE_ARC_PX &&
      ringEnd - ringStart >= MIN_SLICE_THICKNESS_PX
    ) {
      kept.add(node);
    }
  });

  const branches = new WeakMap<LayoutNode, number>();
  let syntheticId = -1;

  const build = (
    node: HierarchyNode<LayoutNode>,
    branch: number,
  ): LayoutNode => {
    const data: LayoutNode = { ...node.data, children: [] };
    branches.set(data, branch);
    if (node.depth >= depth) return data;

    const shown: LayoutNode[] = [];
    let hiddenSize = 0;
    let hiddenAllocated = 0;
    let hiddenValue = 0;
    let hiddenCount = 0;
    let hiddenFiles = 0;
    let hiddenDirs = 0;

    for (const child of node.children ?? []) {
      if (!child.data.is_other && kept.has(child)) {
        const childBranch =
          node.depth === 0 ? branchOfChild(focus, child.data.id) : branch;
        shown.push(build(child, childBranch));
        continue;
      }
      // A remainder the server already drew, or a slice too small to hit, is
      // folded into this parent's single remainder.
      hiddenSize += child.data.size;
      hiddenAllocated += child.data.allocated;
      hiddenValue += metricValue(child.data, metric);
      hiddenCount += child.data.is_other
        ? Math.max(child.data.other_count, 1)
        : 1;
      hiddenFiles += child.data.file_count;
      hiddenDirs += child.data.dir_count;
    }

    if (hiddenCount > 0 && hiddenValue > 0) {
      const aggregate: LayoutNode = {
        id: syntheticId,
        name: "",
        kind: "other",
        size: hiddenSize,
        allocated: hiddenAllocated,
        mtime: 0,
        child_count: hiddenCount,
        file_count: hiddenFiles,
        dir_count: hiddenDirs,
        flags: 0,
        is_dir: false,
        is_other: true,
        other_count: hiddenCount,
        children: [],
      };
      syntheticId -= 1;
      branches.set(aggregate, -1);
      shown.push(aggregate);
    }

    data.children = shown;
    return data;
  };

  const displayRoot = build(source, -1);
  const display = measure(hierarchy(displayRoot), metric);
  const root = partition<LayoutNode>().size([Math.PI * 2, maxRadius])(display);
  // The tree's own height decides how many rings are drawn; the pane's radius
  // is then shared evenly between the small centre and those rings, so the
  // deepest ring always reaches the edge.
  const drawRadii = radiiFor(Math.max(1, root.height));
  root.each((node) => {
    if (node.depth === 0) return;
    node.y0 = drawRadii[node.depth - 1] ?? innerRadius;
    node.y1 = drawRadii[node.depth] ?? maxRadius;
  });
  const nodes = root.descendants().filter((node) => {
    if (node.depth === 0 || (node.value ?? 0) <= 0) return false;
    const arc = (node.x1 - node.x0) * (node.y0 + 1);
    return arc >= MIN_SLICE_ARC_PX;
  }) as LaidNode[];

  return {
    root,
    nodes,
    innerRadius,
    branchOf: (node) => branches.get(node.data) ?? -1,
  };
}

function metricValue(node: LayoutNode, metric: ChartMetric): number {
  return metric === "logical" ? node.size : node.allocated;
}

function measure(
  root: HierarchyNode<LayoutNode>,
  metric: ChartMetric,
): HierarchyNode<LayoutNode> {
  root.each((node) => {
    (node as { value?: number }).value = metricValue(node.data, metric);
  });
  return root;
}

function branchOfChild(focus: LayoutNode, id: number): number {
  const index = focus.children?.findIndex((child) => child.id === id) ?? -1;
  return index >= 0 ? index : -1;
}
