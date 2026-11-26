import type { HierarchyRectangularNode } from "d3-hierarchy";
import type { LayoutNode } from "@/lib/types";
import { chartNodeKey } from "./nodeKey";

export type TreemapNode = HierarchyRectangularNode<LayoutNode>;

/** One box as the current layout asks for it. */
export interface TreemapTarget {
  /** What the box stands for, stable while the node stays on screen. */
  key: string;
  node: TreemapNode;
  /** Palette slot of the branch the box belongs to. */
  branch: number;
  depth: number;
  x0: number;
  y0: number;
  x1: number;
  y1: number;
  /** Height of the strip this folder reserves for its name, or zero. */
  header: number;
}

/** One box as drawn between two layouts. */
export interface TreemapAnimatedTile extends TreemapTarget {
  alpha: number;
  targetX0: number;
  targetY0: number;
  targetX1: number;
  targetY1: number;
}

/**
 * Response of the rectangle and opacity approach, in reciprocal seconds; the
 * time constant is about 80 ms.
 */
const RESPONSE = 12.0;
/** How much of its rectangle a box occupies on its first frame. */
const ENTERING_SCALE = 0.6;

/** Height of the strip a nested box gives its name and size. */
export const TREEMAP_HEADER_HEIGHT = 18;
/** The smallest box that can give its children a header and still show them. */
const HEADER_MIN_WIDTH = 64;
const HEADER_MIN_HEIGHT = 44;

const RECT_EPSILON = 0.3;
const ALPHA_EPSILON = 0.005;
const HIT_ALPHA = 0.5;

/**
 * The treemap's motion between two layouts.
 *
 * Every drawn value approaches the value the current layout asks for by the
 * same frame-rate independent step the sunburst uses:
 *
 *     value += (target - value) * (1 - exp(-dt * response))
 *
 * A box new to the chart starts at 60% of its rectangle, centred on it, and
 * fades in, so it opens out of the layout instead of appearing whole. A box the
 * layout drops keeps its last rectangle and fades out underneath. A resize is
 * not a new layout: adopting puts every box where the new size asks for it
 * without motion.
 */
export class TreemapAnimator {
  /** Every box to draw: the fading ones, then the boxes that are standing. */
  private output: TreemapAnimatedTile[] = [];
  private alive: TreemapAnimatedTile[] = [];
  private fading: TreemapAnimatedTile[] = [];
  isSettled = true;

  get drawn(): readonly TreemapAnimatedTile[] {
    return this.output;
  }

  /** The box drawn for `key`, whether it is live or still fading. */
  tileForKey(key: string): TreemapAnimatedTile | undefined {
    return (
      this.alive.find((tile) => tile.key === key) ??
      this.fading.find((tile) => tile.key === key)
    );
  }

  /**
   * The deepest live box under a point, or null outside every box. Fading boxes
   * are leaving, so they are not targets.
   */
  tileAt(x: number, y: number): TreemapAnimatedTile | null {
    for (let index = this.alive.length - 1; index >= 0; index -= 1) {
      const tile = this.alive[index];
      if (
        tile &&
        tile.alpha > HIT_ALPHA &&
        x >= tile.x0 &&
        x <= tile.x1 &&
        y >= tile.y0 &&
        y <= tile.y1
      ) {
        return tile;
      }
    }
    return null;
  }

  /**
   * Points the animator at a layout. `animated` false adopts it as it stands,
   * which is what Reduce Motion does.
   *
   * `intro` is read only when the animator is empty: a fresh chart starts from
   * 60% of every box instead of appearing settled in its first frame.
   */
  setTarget(
    targets: readonly TreemapTarget[],
    animated: boolean,
    intro = false,
  ): void {
    if (!animated) {
      this.adopt(targets);
      return;
    }
    if (this.alive.length === 0) {
      if (intro && targets.length > 0) this.reveal(targets);
      else this.adopt(targets);
      return;
    }

    const live = new Map(this.alive.map((tile) => [tile.key, tile]));
    if (sameLayout(live, targets)) {
      // A fresh layout object for the same picture is not motion; only the
      // boxes take the newer nodes so labels and tooltips follow.
      for (const target of targets) {
        const tile = live.get(target.key);
        if (!tile) continue;
        tile.node = target.node;
        tile.branch = target.branch;
        tile.depth = target.depth;
        tile.header = target.header;
      }
      return;
    }

    const dead = new Map(this.fading.map((tile) => [tile.key, tile]));
    const next: TreemapAnimatedTile[] = [];

    for (const target of targets) {
      const tile =
        live.get(target.key) ?? dead.get(target.key) ?? entering(target);
      live.delete(target.key);
      dead.delete(target.key);
      tile.node = target.node;
      tile.branch = target.branch;
      tile.depth = target.depth;
      tile.header = target.header;
      tile.targetX0 = target.x0;
      tile.targetY0 = target.y0;
      tile.targetX1 = target.x1;
      tile.targetY1 = target.y1;
      next.push(tile);
    }

    // Whatever the layout does not draw holds its rectangle and fades, so a
    // changed chart reads as a change rather than a cut.
    const gone: TreemapAnimatedTile[] = Array.from(dead.values());
    for (const tile of live.values()) {
      freeze(tile);
      gone.push(tile);
    }
    this.alive = next;
    this.fading = gone;
    this.isSettled = false;
    this.refresh();
  }

  /** The chart has nothing to draw: drop everything. */
  reset(): void {
    this.alive = [];
    this.fading = [];
    this.isSettled = true;
    this.refresh();
  }

  /** Finishes the motion at once, which is what Reduce Motion shows. */
  settle(): void {
    for (const tile of this.alive) snap(tile);
    this.fading = [];
    this.isSettled = true;
    this.refresh();
  }

  /**
   * Advances the motion by `dt` seconds. Returns whether the motion has come to
   * rest, which is what releases the frame driver.
   */
  step(dt: number): boolean {
    if (this.isSettled || dt <= 0) return this.isSettled;
    const approach = 1 - Math.exp(-dt * RESPONSE);
    let moving = false;

    for (const tile of this.alive) {
      tile.x0 += (tile.targetX0 - tile.x0) * approach;
      tile.y0 += (tile.targetY0 - tile.y0) * approach;
      tile.x1 += (tile.targetX1 - tile.x1) * approach;
      tile.y1 += (tile.targetY1 - tile.y1) * approach;
      tile.alpha += (1 - tile.alpha) * approach;
      if (
        Math.abs(tile.targetX0 - tile.x0) > RECT_EPSILON ||
        Math.abs(tile.targetY0 - tile.y0) > RECT_EPSILON ||
        Math.abs(tile.targetX1 - tile.x1) > RECT_EPSILON ||
        Math.abs(tile.targetY1 - tile.y1) > RECT_EPSILON ||
        tile.alpha < 1 - ALPHA_EPSILON
      ) {
        moving = true;
      }
    }

    if (this.fading.length > 0) {
      let write = 0;
      for (let i = 0; i < this.fading.length; i++) {
        const tile = this.fading[i]!;
        tile.alpha = Math.max(
          0,
          tile.alpha - tile.alpha * approach * 1.4 - dt * 0.5,
        );
        if (tile.alpha > 0.01) {
          this.fading[write++] = tile;
        }
      }
      this.fading.length = write;
      if (write > 0) moving = true;
    }

    if (!moving) {
      // The thresholds above stop inside a hair of the layout; land on it
      // exactly so a settled chart is the layout, not a near miss.
      for (const tile of this.alive) snap(tile);
    }

    this.isSettled = !moving;
    this.refresh();
    return this.isSettled;
  }

  /**
   * Starts a chart that has nothing yet: every box opens from its centre so the
   * picture arrives instead of being cut on.
   */
  private reveal(targets: readonly TreemapTarget[]): void {
    this.alive = targets.map(entering);
    this.fading = [];
    this.isSettled = false;
    this.refresh();
  }

  private adopt(targets: readonly TreemapTarget[]): void {
    this.alive = targets.map((target) => ({
      ...target,
      alpha: 1,
      targetX0: target.x0,
      targetY0: target.y0,
      targetX1: target.x1,
      targetY1: target.y1,
    }));
    this.fading = [];
    this.isSettled = true;
    this.refresh();
  }

  /** Fading boxes first so they pass underneath, then the boxes themselves. */
  private refresh(): void {
    this.output.length = 0;
    for (const tile of this.fading) this.output.push(tile);
    for (const tile of this.alive) this.output.push(tile);
  }
}

function entering(target: TreemapTarget): TreemapAnimatedTile {
  const cx = (target.x0 + target.x1) / 2;
  const cy = (target.y0 + target.y1) / 2;
  const halfWidth = ((target.x1 - target.x0) * ENTERING_SCALE) / 2;
  const halfHeight = ((target.y1 - target.y0) * ENTERING_SCALE) / 2;
  return {
    ...target,
    x0: cx - halfWidth,
    y0: cy - halfHeight,
    x1: cx + halfWidth,
    y1: cy + halfHeight,
    alpha: 0,
    targetX0: target.x0,
    targetY0: target.y0,
    targetX1: target.x1,
    targetY1: target.y1,
  };
}

function freeze(tile: TreemapAnimatedTile): void {
  tile.targetX0 = tile.x0;
  tile.targetY0 = tile.y0;
  tile.targetX1 = tile.x1;
  tile.targetY1 = tile.y1;
}

function snap(tile: TreemapAnimatedTile): void {
  tile.x0 = tile.targetX0;
  tile.y0 = tile.targetY0;
  tile.x1 = tile.targetX1;
  tile.y1 = tile.targetY1;
  tile.alpha = 1;
}

function sameLayout(
  live: ReadonlyMap<string, TreemapAnimatedTile>,
  targets: readonly TreemapTarget[],
): boolean {
  if (live.size !== targets.length) return false;
  for (const target of targets) {
    const tile = live.get(target.key);
    if (
      !tile ||
      !near(tile.targetX0, target.x0) ||
      !near(tile.targetY0, target.y0) ||
      !near(tile.targetX1, target.x1) ||
      !near(tile.targetY1, target.y1)
    ) {
      return false;
    }
  }
  return true;
}

function near(a: number, b: number): boolean {
  return Math.abs(a - b) < 1e-9;
}

/**
 * The boxes the current layout asks for, keyed by what they stand for.
 *
 * `headers` carries the strip each folder reserved while the layout ran. It is
 * needed because a folder's own rectangle is final before the layout rounds
 * rectangles to whole pixels, and the drawn strip must match the space the
 * children were actually given.
 */
export function treemapTargets(
  nodes: readonly TreemapNode[],
  root: TreemapNode,
  headers?: WeakMap<TreemapNode, number>,
): TreemapTarget[] {
  const childIndex = new Map<TreemapNode, number>();
  if (root.children) {
    for (let i = 0; i < root.children.length; i++) {
      childIndex.set(root.children[i]!, i);
    }
  }
  return nodes.map((node) => ({
    key: chartNodeKey(node),
    node,
    branch: branchIndex(node, root, childIndex),
    depth: node.depth,
    x0: node.x0,
    y0: node.y0,
    x1: node.x1,
    y1: node.y1,
    header: headers?.get(node) ?? treemapHeader(node),
  }));
}

/**
 * Height of the header a folder draws above its children, or zero when the box
 * is too small to give one up. The root is not drawn, so it never reserves one.
 */
export function treemapHeader(node: TreemapNode): number {
  if (node.depth === 0) return 0;
  if (!node.children || node.children.length === 0) return 0;
  if (
    node.x1 - node.x0 < HEADER_MIN_WIDTH ||
    node.y1 - node.y0 < HEADER_MIN_HEIGHT
  ) {
    return 0;
  }
  return TREEMAP_HEADER_HEIGHT;
}

function branchIndex(
  node: TreemapNode,
  root: TreemapNode,
  childIndex: ReadonlyMap<TreemapNode, number>,
): number {
  let current: TreemapNode = node;
  while (current.parent && current.parent !== root) {
    current = current.parent;
  }
  return childIndex.get(current) ?? 0;
}

const TILE_RADIUS = 6;

/** Corner radius for a tile, shrunk so a narrow box keeps a straight edge. */
export function treemapTileRadius(width: number, height: number): number {
  return Math.max(0, Math.min(TILE_RADIUS, width / 4, height / 4));
}
