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
 *
 * The slices arrive in paint order, so the last one that contains the point is
 * the one the pointer sees. While a chart rebuilds, that is what keeps a moving
 * wedge from answering for the fading one underneath it.
 */
export function sliceAt<T extends DrawnSlice>(
  slices: readonly T[],
  x: number,
  y: number,
  cx: number,
  cy: number,
): T | null {
  const dx = x - cx;
  const dy = y - cy;
  const radius = Math.hypot(dx, dy);
  let angle = Math.atan2(dy, dx) + Math.PI / 2;
  if (angle < 0) angle += Math.PI * 2;
  for (let index = slices.length - 1; index >= 0; index -= 1) {
    const slice = slices[index];
    if (!slice) continue;
    if (
      angle >= slice.x0 &&
      angle <= slice.x1 &&
      radius >= slice.y0 &&
      radius <= slice.y1
    ) {
      return slice;
    }
  }
  return null;
}

const SEPARATOR_WIDTHS = [2, 1, 0.5] as const;
const SEPARATOR_MAX_SHARE = 0.3;

/**
 * The separator a slice can carry at its mid radius without the line covering
 * its colour, or zero when the slice is too thin for one. Widths come in steps
 * so slices that share one can be stroked as a single path.
 */
export function separatorWidth(slice: {
  a0: number;
  a1: number;
  y0: number;
  y1: number;
}): number {
  const across = ((slice.a1 - slice.a0) * (slice.y0 + slice.y1)) / 2;
  return (
    SEPARATOR_WIDTHS.find((width) => width <= across * SEPARATOR_MAX_SHARE) ?? 0
  );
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
 * it stays a labelled summary. Every ring is the same width, from the centre
 * disc to the outermost edge, so a ring's depth reads as a band of one size.
 * Depth is capped by that thickness, so a seven-ring setting in a short pane
 * draws fewer rings; entries below the cap keep their bytes in the slice that
 * holds them.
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
  const ringsThatFit = Math.max(
    1,
    Math.floor(available / MIN_SLICE_THICKNESS_PX),
  );
  const depth = Math.max(1, Math.min(source.height, ringsThatFit));

  const branches = new WeakMap<LayoutNode, number>();

  const build = (
    node: HierarchyNode<LayoutNode>,
    branch: number,
  ): LayoutNode => {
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
  // is then shared equally between the small centre and those rings, so every
  // band is as wide as the next and the deepest one reaches the edge.
  const rings = Math.max(1, root.height);
  const thickness = available / rings;
  root.each((node) => {
    if (node.depth === 0) return;
    node.y0 = innerRadius + thickness * (node.depth - 1);
    node.y1 = innerRadius + thickness * node.depth;
  });
  const nodes = root
    .descendants()
    .filter((node) => node.depth > 0 && (node.value ?? 0) > 0) as LaidNode[];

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
