import {
  hierarchy,
  partition,
  type HierarchyNode,
  type HierarchyRectangularNode,
} from "d3-hierarchy";
import type { ChartMetric, LayoutNode } from "@/lib/types";

export type LaidNode = HierarchyRectangularNode<LayoutNode>;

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
 * Every child the server returned is drawn, however thin, so a ring reports the
 * same counts as the treemap. Only the server's own remainder is aggregated, and
 * it stays a labelled summary. Depth is capped by the ring thickness, so a
 * seven-ring setting in a short pane draws fewer rings; entries below the cap
 * keep their bytes in the slice that holds them.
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
  // the outer ones stop being targets. Deeper entries are not dropped: they keep
  // their bytes in the slice that holds them.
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

  const branches = new WeakMap<LayoutNode, number>();

  const build = (node: HierarchyNode<LayoutNode>, branch: number): LayoutNode => {
    const data: LayoutNode = { ...node.data, children: [] };
    branches.set(data, branch);
    if (node.depth >= depth) return data;

    data.children = (node.children ?? []).map((child) => {
      if (child.data.is_other) {
        const summary: LayoutNode = { ...child.data, children: [] };
        branches.set(summary, -1);
        return summary;
      }
      const childBranch =
        node.depth === 0 ? branchOfChild(focus, child.data.id) : branch;
      return build(child, childBranch);
    });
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
  const nodes = root.descendants().filter(
    (node) => node.depth > 0 && (node.value ?? 0) > 0,
  ) as LaidNode[];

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
