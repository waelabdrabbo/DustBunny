import { describe, expect, it } from "vitest";
import type { LayoutNode } from "@/lib/types";
import { layoutSunburst, type LaidNode } from "./sunburstLayout";
import {
  SunburstAnimator,
  sunburstEase,
  wedgeTargets,
  type SunburstTarget,
} from "./sunburstMotion";

interface Shape {
  x0?: number;
  x1?: number;
  y0?: number;
  y1?: number;
  depth?: number;
}

function target(key: string, shape: Shape = {}): SunburstTarget {
  const depth = shape.depth ?? 1;
  return {
    key,
    node: { depth } as unknown as LaidNode,
    branch: 0,
    depth,
    x0: shape.x0 ?? 0,
    x1: shape.x1 ?? 1,
    y0: shape.y0 ?? 40,
    y1: shape.y1 ?? 80,
  };
}

function run(animator: SunburstAnimator, seconds: number): void {
  const frames = Math.round(seconds * 60);
  for (let frame = 0; frame < frames; frame += 1) animator.step(1 / 60);
}

describe("sunburstEase", () => {
  it("starts closed, ends whole, and opens fast", () => {
    expect(sunburstEase(0)).toBe(0);
    expect(sunburstEase(1)).toBe(1);
    expect(sunburstEase(-1)).toBe(0);
    expect(sunburstEase(2)).toBe(1);
    expect(sunburstEase(0.5)).toBeGreaterThan(0.5);
  });
});

describe("SunburstAnimator", () => {
  it("adopts a layout when motion is off, intro included", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a", { x1: 1.2, depth: 2 })], false, true);

    expect(animator.isSettled).toBe(true);
    const wedge = animator.wedgeForKey("a");
    expect(wedge?.x1).toBeCloseTo(1.2, 9);
    expect(wedge?.depth).toBe(2);
    expect(wedge?.alpha).toBeCloseTo(1, 9);
    expect(wedge?.grow).toBeCloseTo(1, 9);
  });

  it("approaches a new layout without overshoot and settles on it", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a", { x1: 1 })], false);
    animator.setTarget([target("a", { x1: 2 })], true);

    expect(animator.isSettled).toBe(false);
    let previous = animator.wedgeForKey("a")?.x1 ?? 0;
    for (let frame = 0; frame < 180; frame += 1) {
      animator.step(1 / 60);
      const end = animator.wedgeForKey("a")?.x1 ?? 0;
      expect(end).toBeGreaterThanOrEqual(previous - 1e-9);
      expect(end).toBeLessThanOrEqual(2 + 1e-6);
      previous = end;
    }

    expect(animator.isSettled).toBe(true);
    expect(animator.wedgeForKey("a")?.x1).toBeCloseTo(2, 6);
  });

  it("starts an entering wedge hidden and opens it after its delay", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a")], false);
    animator.setTarget(
      [target("a"), target("b", { x0: Math.PI, x1: 4 })],
      true,
    );

    const entering = animator.wedgeForKey("b");
    expect(entering?.alpha).toBe(0);
    expect(entering?.grow).toBeLessThan(0);

    run(animator, 0.3);
    expect(animator.wedgeForKey("b")?.grow).toBeGreaterThan(0);
  });

  it("opens the first ring at twelve o'clock before the wedges further round", () => {
    const animator = new SunburstAnimator();
    animator.setTarget(
      [target("first"), target("later", { x0: Math.PI, x1: 5 })],
      true,
      true,
    );
    run(animator, 0.05);

    expect(animator.wedgeForKey("first")?.grow).toBeGreaterThan(
      animator.wedgeForKey("later")?.grow ?? 0,
    );
  });

  it("fades a dropped wedge out and releases it", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a"), target("b")], false);
    animator.setTarget([target("a")], true);

    run(animator, 0.15);
    const fading = animator.wedgeForKey("b");
    expect(fading).toBeDefined();
    expect(fading?.alpha).toBeLessThan(1);

    run(animator, 3);
    expect(animator.wedgeForKey("b")).toBeUndefined();
    expect(animator.isSettled).toBe(true);
  });

  it("draws one wedge when a fading one comes back", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a"), target("b")], false);
    animator.setTarget([target("a")], true);
    run(animator, 0.1);
    animator.setTarget([target("a"), target("b")], true);

    const keys = animator.drawn.map((wedge) => wedge.key);
    expect(keys).toHaveLength(new Set(keys).size);
    expect(new Set(keys)).toEqual(new Set(["a", "b"]));

    run(animator, 3);
    const settledKeys = animator.drawn.map((wedge) => wedge.key);
    expect(settledKeys).toHaveLength(new Set(settledKeys).size);
    expect(new Set(settledKeys)).toEqual(new Set(["a", "b"]));
  });

  it("slides a drilled wedge to the inner ring instead of replacing it", () => {
    const animator = new SunburstAnimator();
    animator.setTarget(
      [target("folder"), target("one", { y0: 60, y1: 90, depth: 2 })],
      false,
    );
    animator.setTarget([target("one", { y0: 30, y1: 60, depth: 1 })], true);

    animator.step(1 / 60);
    const moving = animator.wedgeForKey("one");
    expect(moving?.y0).toBeLessThan(60);
    expect(moving?.y0).toBeGreaterThan(30);

    run(animator, 3);
    expect(animator.wedgeForKey("one")?.y0).toBeCloseTo(30, 6);
    expect(animator.wedgeForKey("one")?.y1).toBeCloseTo(60, 6);
    expect(animator.wedgeForKey("folder")).toBeUndefined();
    expect(animator.isSettled).toBe(true);
  });

  it("starts an entrance hidden and finishes with every wedge whole", () => {
    const animator = new SunburstAnimator();
    animator.setTarget(
      [target("a"), target("b", { x0: Math.PI, x1: 4 })],
      true,
      true,
    );

    expect(animator.isSettled).toBe(false);
    expect(animator.drawn).toHaveLength(2);
    expect(animator.drawn.every((wedge) => wedge.alpha === 0)).toBe(true);
    expect(animator.drawn.every((wedge) => wedge.grow <= 0)).toBe(true);

    run(animator, 1 / 60);
    expect(animator.isSettled).toBe(false);

    run(animator, 3);
    expect(animator.isSettled).toBe(true);
    expect(
      animator.drawn.every(
        (wedge) => wedge.alpha >= 1 - 1e-6 && wedge.grow >= 1,
      ),
    ).toBe(true);
  });

  it("stays settled when the same picture is handed over again", () => {
    const animator = new SunburstAnimator();
    const wedges = [target("a"), target("b", { x0: 1, x1: 2 })];
    animator.setTarget(wedges, false);
    animator.setTarget(
      [target("a"), target("b", { x0: 1, x1: 2 })],
      true,
      true,
    );

    expect(animator.isSettled).toBe(true);
    expect(animator.wedgeForKey("a")?.x1).toBeCloseTo(wedges[0]!.x1, 9);
  });

  it("adopts a first layout when no entrance is asked for", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a", { x1: 0.5 })], true);

    expect(animator.isSettled).toBe(true);
    expect(animator.wedgeForKey("a")?.x1).toBeCloseTo(0.5, 9);
  });

  it("drops everything when the chart has nothing to draw", () => {
    const animator = new SunburstAnimator();
    animator.setTarget([target("a")], false);
    animator.reset();

    expect(animator.drawn).toHaveLength(0);
    expect(animator.isSettled).toBe(true);
  });
});

describe("wedgeTargets", () => {
  let nextId = 1;

  function leaf(name: string, allocated: number): LayoutNode {
    return {
      id: nextId++,
      name,
      kind: "file",
      size: allocated,
      allocated,
      mtime: 0,
      child_count: 0,
      file_count: 1,
      dir_count: 0,
      flags: 0,
      is_dir: false,
      is_other: false,
      other_count: 0,
      children: [],
    };
  }

  function dir(name: string, children: LayoutNode[]): LayoutNode {
    const allocated = children.reduce((sum, child) => sum + child.allocated, 0);
    return {
      id: nextId++,
      name,
      kind: "dir",
      size: allocated,
      allocated,
      mtime: 0,
      child_count: children.length,
      file_count: 0,
      dir_count: children.length,
      flags: 0,
      is_dir: true,
      is_other: false,
      other_count: 0,
      children,
    };
  }

  function other(allocated: number, count: number): LayoutNode {
    return {
      id: 0xffffffff,
      name: "",
      kind: "other",
      size: allocated,
      allocated,
      mtime: 0,
      child_count: count,
      file_count: 0,
      dir_count: 0,
      flags: 0,
      is_dir: false,
      is_other: true,
      other_count: count,
      children: [],
    };
  }

  it("keys each remainder by the folder that holds it", () => {
    const focus = dir("root", [
      dir("a", [other(100, 2)]),
      dir("b", [other(200, 3)]),
      leaf("c", 300),
    ]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);
    const targets = wedgeTargets(layout!);

    const keys = targets.map((item) => item.key);
    expect(keys).toHaveLength(new Set(keys).size);

    const remainders = targets.filter((item) => item.node.data.is_other);
    expect(remainders).toHaveLength(2);
    expect(remainders[0]?.key).not.toBe(remainders[1]?.key);
  });

  it("carries every drawn slice's branch and target geometry", () => {
    const focus = dir("root", [
      dir("big", [leaf("inside", 400_000)]),
      leaf("small", 100_000),
    ]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);
    const targets = wedgeTargets(layout!);

    expect(targets).toHaveLength(layout!.nodes.length);
    for (const [index, item] of targets.entries()) {
      const node = layout!.nodes[index]!;
      expect(item.node).toBe(node);
      expect(item.branch).toBe(layout!.branchOf(node));
      expect(item.x0).toBe(node.x0);
      expect(item.x1).toBe(node.x1);
      expect(item.y0).toBe(node.y0);
      expect(item.y1).toBe(node.y1);
    }
  });
});
