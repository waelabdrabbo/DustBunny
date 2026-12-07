import { chartNodeKey } from "./nodeKey";
import type { LaidNode, SunburstLayout } from "./sunburstLayout";

/**
 * How far a wedge has opened, from its inner edge towards its rim.
 *
 * A cubic ease-out: most of the band appears early and it settles at the rim,
 * so an entering wedge grows out of the platter rather than appearing whole.
 */
export function sunburstEase(t: number): number {
  const progress = Math.min(Math.max(t, 0), 1);
  return 1 - Math.pow(1 - progress, 3);
}

/** One wedge as the current layout asks for it. */
export interface SunburstTarget {
  /** What the wedge stands for, stable while the node stays on screen. */
  key: string;
  node: LaidNode;
  /** Palette slot of the branch the wedge belongs to. */
  branch: number;
  /** Ring the wedge belongs to; 1 is the focused folder's children. */
  depth: number;
  /** Radians from twelve o'clock, clockwise. */
  x0: number;
  x1: number;
  /** Radii of the band. */
  y0: number;
  y1: number;
}

/** One wedge as drawn between two layouts. */
export interface SunburstAnimatedWedge extends SunburstTarget {
  alpha: number;
  /**
   * Reveal of the radial band: negative while the wedge waits its turn, then
   * 0...1 as it opens from its inner edge. Read through `sunburstEase`.
   */
  grow: number;
  targetX0: number;
  targetX1: number;
  targetY0: number;
  targetY1: number;
}

/**
 * Response of the angle, radius, and opacity approach, in reciprocal seconds;
 * the time constant is about 90 ms.
 */
const RESPONSE = 11.0;
/** How fast a wedge reveals, in reveal units per second. */
const REVEAL_RATE = 2.6;
/** Reveal delay per ring the wedge sits out, and per turn from twelve. */
const STAGGER_PER_RING = 0.12;
const STAGGER_PER_TURN = 0.25;

const ANGLE_EPSILON = 1e-3;
const RADIUS_EPSILON = 0.5;
const ALPHA_EPSILON = 0.005;

/**
 * The sunburst's motion between two layouts.
 *
 * Every drawn value approaches the value the current layout asks for by the
 * same frame-rate independent step:
 *
 *     value += (target - value) * (1 - exp(-dt * response))
 *
 * which is a first-order exponential approach: no spring, no overshoot, and the
 * same feel whether the display runs at 60 or 120 Hz. A wedge new to the chart
 * starts invisible and opens its band after a delay that grows with its ring
 * and its angle, so a rebuilt chart reveals as a wave running outwards and
 * clockwise. A wedge the layout drops keeps its shape and fades out underneath
 * the live ones.
 */
export class SunburstAnimator {
  /** Every wedge to draw: the fading ones, then the standing, then arriving. */
  private output: SunburstAnimatedWedge[] = [];
  private alive: SunburstAnimatedWedge[] = [];
  private fading: SunburstAnimatedWedge[] = [];
  isSettled = true;

  get drawn(): readonly SunburstAnimatedWedge[] {
    return this.output;
  }

  /** Number of leading entries in `drawn` that are fading out underneath. */
  get fadingCount(): number {
    return this.fading.length;
  }

  /** The wedge drawn for `key`, whether it is live or still fading. */
  wedgeForKey(key: string): SunburstAnimatedWedge | undefined {
    return (
      this.alive.find((wedge) => wedge.key === key) ??
      this.fading.find((wedge) => wedge.key === key)
    );
  }

  /**
   * Points the animator at a layout. `animated` false adopts the layout as it
   * stands, which is what Reduce Motion does.
   *
   * `intro` is read only when the animator is empty: a fresh chart that asks
   * for it starts hidden and opens as the wave described on the type, rather
   * than appearing settled in its first frame.
   */
  setTarget(
    targets: readonly SunburstTarget[],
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

    const live = new Map(this.alive.map((wedge) => [wedge.key, wedge]));
    if (sameLayout(live, targets)) {
      // The parent can hand the chart a fresh layout object for the same
      // picture; adopting it as motion would keep re-settling an idle chart.
      // The wedges still take the newer nodes, so labels and tooltips follow.
      for (const target of targets) {
        const wedge = live.get(target.key);
        if (!wedge) continue;
        wedge.node = target.node;
        wedge.branch = target.branch;
        wedge.depth = target.depth;
      }
      return;
    }

    const dead = new Map(this.fading.map((wedge) => [wedge.key, wedge]));
    const next: SunburstAnimatedWedge[] = [];

    for (const target of targets) {
      const wedge =
        live.get(target.key) ?? dead.get(target.key) ?? entering(target);
      live.delete(target.key);
      dead.delete(target.key);
      wedge.node = target.node;
      wedge.branch = target.branch;
      wedge.depth = target.depth;
      wedge.targetX0 = target.x0;
      wedge.targetX1 = target.x1;
      wedge.targetY0 = target.y0;
      wedge.targetY1 = target.y1;
      next.push(wedge);
    }

    // Whatever the new layout does not draw holds its shape and fades, so a
    // replaced chart reads as a change rather than a cut.
    const gone: SunburstAnimatedWedge[] = Array.from(dead.values());
    for (const wedge of live.values()) {
      freeze(wedge);
      gone.push(wedge);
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
    for (const wedge of this.alive) snap(wedge);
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

    for (const wedge of this.alive) {
      wedge.x0 += (wedge.targetX0 - wedge.x0) * approach;
      wedge.x1 += (wedge.targetX1 - wedge.x1) * approach;
      wedge.y0 += (wedge.targetY0 - wedge.y0) * approach;
      wedge.y1 += (wedge.targetY1 - wedge.y1) * approach;
      wedge.alpha += (1 - wedge.alpha) * approach;
      wedge.grow = Math.min(1, wedge.grow + dt * REVEAL_RATE);
      if (
        Math.abs(wedge.targetX0 - wedge.x0) > ANGLE_EPSILON ||
        Math.abs(wedge.targetX1 - wedge.x1) > ANGLE_EPSILON ||
        Math.abs(wedge.targetY0 - wedge.y0) > RADIUS_EPSILON ||
        Math.abs(wedge.targetY1 - wedge.y1) > RADIUS_EPSILON ||
        wedge.alpha < 1 - ALPHA_EPSILON ||
        wedge.grow < 1
      ) {
        moving = true;
      }
    }

    if (this.fading.length > 0) {
      let write = 0;
      for (let i = 0; i < this.fading.length; i++) {
        const wedge = this.fading[i]!;
        wedge.alpha = Math.max(
          0,
          wedge.alpha - wedge.alpha * approach * 1.4 - dt * 0.5,
        );
        if (wedge.alpha > 0.01) {
          this.fading[write++] = wedge;
        }
      }
      this.fading.length = write;
      if (write > 0) moving = true;
    }

    if (!moving) {
      // The thresholds above stop inside a hair of the layout; land on it
      // exactly so a settled chart is the layout, not a near miss.
      for (const wedge of this.alive) snap(wedge);
    }

    this.isSettled = !moving;
    this.refresh();
    return this.isSettled;
  }

  /**
   * Starts a chart that has nothing yet: every wedge waits its turn, then opens
   * out of the platter. The rings already sit at their final widths, so only
   * the reveal moves and the picture arrives rather than re-laying-out.
   */
  private reveal(targets: readonly SunburstTarget[]): void {
    this.alive = targets.map(entering);
    this.fading = [];
    this.isSettled = false;
    this.refresh();
  }

  private adopt(targets: readonly SunburstTarget[]): void {
    this.alive = targets.map((target) => ({
      ...target,
      alpha: 1,
      grow: 1,
      targetX0: target.x0,
      targetX1: target.x1,
      targetY0: target.y0,
      targetY1: target.y1,
    }));
    this.fading = [];
    this.isSettled = true;
    this.refresh();
  }

  /**
   * Fading wedges first so they pass underneath, then the wedges that are
   * standing, then the ones still arriving on top: a wedge opening out of the
   * plate paints over the neighbours that are moving out of its way, so its
   * reveal is never cut in half by a wedge that is about to leave the space.
   */
  private refresh(): void {
    this.output.length = 0;
    for (const wedge of this.fading) this.output.push(wedge);
    for (const wedge of this.alive) {
      if (wedge.alpha >= 0.999 && wedge.grow >= 1) this.output.push(wedge);
    }
    for (const wedge of this.alive) {
      if (wedge.alpha < 0.999 || wedge.grow < 1) this.output.push(wedge);
    }
  }
}

function sameLayout(
  live: ReadonlyMap<string, SunburstAnimatedWedge>,
  targets: readonly SunburstTarget[],
): boolean {
  if (live.size !== targets.length) return false;
  for (const target of targets) {
    const wedge = live.get(target.key);
    if (
      !wedge ||
      !near(wedge.targetX0, target.x0) ||
      !near(wedge.targetX1, target.x1) ||
      !near(wedge.targetY0, target.y0) ||
      !near(wedge.targetY1, target.y1)
    ) {
      return false;
    }
  }
  return true;
}

function near(a: number, b: number): boolean {
  return Math.abs(a - b) < 1e-9;
}

function entering(target: SunburstTarget): SunburstAnimatedWedge {
  return {
    ...target,
    alpha: 0,
    grow: -revealDelay(target),
    targetX0: target.x0,
    targetX1: target.x1,
    targetY0: target.y0,
    targetY1: target.y1,
  };
}

function revealDelay(target: SunburstTarget): number {
  const turn = Math.min(Math.max(target.x0 / (Math.PI * 2), 0), 1);
  const ring = Math.max(target.depth, 1) - 1;
  return STAGGER_PER_RING * ring + STAGGER_PER_TURN * turn;
}

function freeze(wedge: SunburstAnimatedWedge): void {
  wedge.targetX0 = wedge.x0;
  wedge.targetX1 = wedge.x1;
  wedge.targetY0 = wedge.y0;
  wedge.targetY1 = wedge.y1;
}

function snap(wedge: SunburstAnimatedWedge): void {
  wedge.x0 = wedge.targetX0;
  wedge.x1 = wedge.targetX1;
  wedge.y0 = wedge.targetY0;
  wedge.y1 = wedge.targetY1;
  wedge.alpha = 1;
  wedge.grow = 1;
}

/** The wedges the current layout asks for, keyed by what they stand for. */
export function wedgeTargets(layout: SunburstLayout): SunburstTarget[] {
  return layout.nodes.map((node) => ({
    key: chartNodeKey(node),
    node,
    branch: layout.branchOf(node),
    depth: node.depth,
    x0: node.x0,
    x1: node.x1,
    y0: node.y0,
    y1: node.y1,
  }));
}
