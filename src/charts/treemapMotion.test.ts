import { describe, expect, it } from "vitest";
import { hierarchy, treemap } from "d3-hierarchy";
import type { LayoutNode } from "@/lib/types";
import {
  TREEMAP_HEADER_HEIGHT,
  TreemapAnimator,
  treemapHeader,
  treemapTargets,
  treemapTileRadius,
  type TreemapNode,
  type TreemapTarget,
} from "./treemapMotion";

interface Rect {
  x0?: number;
  y0?: number;
  x1?: number;
  y1?: number;
}

function target(key: string, rect: Rect = {}, depth = 1): TreemapTarget {
  return {
    key,
    node: { depth } as unknown as TreemapNode,
    branch: 0,
    depth,
    x0: rect.x0 ?? 0,
    y0: rect.y0 ?? 0,
    x1: rect.x1 ?? 100,
    y1: rect.y1 ?? 100,
    header: 0,
  };
}

function run(animator: TreemapAnimator, seconds: number): void {
  const frames = Math.round(seconds * 60);
  for (let frame = 0; frame < frames; frame += 1) animator.step(1 / 60);
}

describe("TreemapAnimator", () => {
  it("adopts a layout when motion is off", () => {
    const animator = new TreemapAnimator();
    animator.setTarget([target("a", { x1: 240, y1: 120 })], false, true);

    expect(animator.isSettled).toBe(true);
    const tile = animator.tileForKey("a");
    expect(tile?.x1).toBe(240);
    expect(tile?.y1).toBe(120);
    expect(tile?.alpha).toBe(1);
  });

  it("opens a new box from 60 per cent of its rectangle", () => {
    const animator = new TreemapAnimator();
    animator.setTarget([target("a")], false);
    animator.setTarget(
      [target("a"), target("b", { x0: 100, y0: 50, x1: 300, y1: 250 })],
      true,
    );

    const entering = animator.tileForKey("b");
    expect(entering?.alpha).toBe(0);
    expect(entering?.x0).toBeCloseTo(140, 9);
    expect(entering?.x1).toBeCloseTo(260, 9);
    expect(entering?.y0).toBeCloseTo(90, 9);
    expect(entering?.y1).toBeCloseTo(210, 9);

    run(animator, 0.5);
    expect(animator.tileForKey("b")?.alpha).toBeGreaterThan(0.9);

    run(animator, 3);
    expect(animator.isSettled).toBe(true);
    expect(animator.tileForKey("b")?.x0).toBeCloseTo(100, 6);
    expect(animator.tileForKey("b")?.alpha).toBe(1);
  });

  it("approaches a new rectangle without overshoot and settles on it", () => {
    const animator = new TreemapAnimator();
    animator.setTarget([target("a", { x1: 100 })], false);
    animator.setTarget([target("a", { x1: 200 })], true);

    expect(animator.isSettled).toBe(false);
    let previous = animator.tileForKey("a")?.x1 ?? 0;
    for (let frame = 0; frame < 180; frame += 1) {
      animator.step(1 / 60);
      const edge = animator.tileForKey("a")?.x1 ?? 0;
      expect(edge).toBeGreaterThanOrEqual(previous - 1e-9);
      expect(edge).toBeLessThanOrEqual(200 + 1e-6);
      previous = edge;
    }

    expect(animator.isSettled).toBe(true);
    expect(animator.tileForKey("a")?.x1).toBeCloseTo(200, 6);
  });

  it("fades a dropped box out and releases it", () => {
    const animator = new TreemapAnimator();
    animator.setTarget([target("a"), target("b")], false);
    animator.setTarget([target("a")], true);

    run(animator, 0.15);
    const fading = animator.tileForKey("b");
    expect(fading).toBeDefined();
    expect(fading?.alpha).toBeLessThan(1);

    run(animator, 3);
    expect(animator.tileForKey("b")).toBeUndefined();
    expect(animator.isSettled).toBe(true);
  });

  it("draws one box when a fading one comes back", () => {
    const animator = new TreemapAnimator();
    animator.setTarget([target("a"), target("b")], false);
    animator.setTarget([target("a")], true);
    run(animator, 0.1);
    animator.setTarget([target("a"), target("b")], true);

    const keys = animator.drawn.map((tile) => tile.key);
    expect(keys).toHaveLength(new Set(keys).size);
    expect(new Set(keys)).toEqual(new Set(["a", "b"]));
  });

  it("moves a box to its new rectangle instead of replacing it", () => {
    const animator = new TreemapAnimator();
    animator.setTarget(
      [target("folder", {}, 1), target("one", { x0: 200, x1: 300 }, 2)],
      false,
    );
    animator.setTarget([target("one", { x0: 100, x1: 200 }, 1)], true);

    animator.step(1 / 60);
    const moving = animator.tileForKey("one");
    expect(moving?.x0).toBeGreaterThan(100);
    expect(moving?.x0).toBeLessThan(200);

    run(animator, 3);
    expect(animator.tileForKey("one")?.x0).toBeCloseTo(100, 6);
    expect(animator.tileForKey("one")?.x1).toBeCloseTo(200, 6);
    expect(animator.tileForKey("folder")).toBeUndefined();
    expect(animator.isSettled).toBe(true);
  });

  it("stays settled when the same picture is handed over again", () => {
    const animator = new TreemapAnimator();
    animator.setTarget([target("a"), target("b", { x1: 40 })], false);
    animator.setTarget([target("a"), target("b", { x1: 40 })], true, true);

    expect(animator.isSettled).toBe(true);
    expect(animator.tileForKey("a")?.x1).toBeCloseTo(100, 9);
  });

  it("starts an entrance from every box's centre and finishes settled", () => {
    const animator = new TreemapAnimator();
    animator.setTarget(
      [target("a"), target("b", { x0: 100, x1: 200 })],
      true,
      true,
    );

    expect(animator.isSettled).toBe(false);
    expect(animator.drawn).toHaveLength(2);
    expect(animator.drawn.every((tile) => tile.alpha === 0)).toBe(true);
    run(animator, 3);
    expect(animator.isSettled).toBe(true);
    expect(animator.drawn.every((tile) => tile.alpha >= 1 - 1e-6)).toBe(true);
    expect(animator.drawn[0]?.x1).toBeCloseTo(100, 6);
  });

  it("finds the topmost live box and never a fading one", () => {
    const animator = new TreemapAnimator();
    animator.setTarget(
      [
        target("parent", { x0: 0, y0: 0, x1: 200, y1: 200 }, 1),
        target("child", { x0: 20, y0: 20, x1: 80, y1: 80 }, 2),
      ],
      false,
    );

    expect(animator.tileAt(30, 30)?.key).toBe("child");
    expect(animator.tileAt(150, 150)?.key).toBe("parent");
    expect(animator.tileAt(300, 300)).toBeNull();

    animator.setTarget(
      [target("parent", { x0: 0, y0: 0, x1: 200, y1: 200 }, 1)],
      true,
    );
    expect(animator.tileAt(30, 30)?.key).toBe("parent");
  });
});

describe("treemapHeader", () => {
  function box(
    depth: number,
    x1: number,
    y1: number,
    children: boolean,
  ): TreemapNode {
    return {
      depth,
      x0: 0,
      y0: 0,
      x1,
      y1,
      children: children ? [{}] : [],
    } as unknown as TreemapNode;
  }

  it("gives a folder a header only when the box can spare one", () => {
    expect(treemapHeader(box(1, 200, 120, true))).toBe(TREEMAP_HEADER_HEIGHT);
    expect(treemapHeader(box(1, 200, 30, true))).toBe(0);
    expect(treemapHeader(box(1, 40, 120, true))).toBe(0);
    expect(treemapHeader(box(1, 200, 120, false))).toBe(0);
    expect(treemapHeader(box(0, 900, 600, true))).toBe(0);
  });
});

describe("treemapTargets", () => {
  let nextId = 1;

  function leaf(name: string, allocated: number): LayoutNode {
    return {
      id: nextId++,
      name,
      kind: "file",
      size: allocated,
      allocated,
      mtime: 0,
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
      file_count: 0,
      dir_count: 0,
      flags: 0,
      is_dir: false,
      is_other: true,
      other_count: count,
      children: [],
    };
  }

  it("keys each remainder by the folder that holds it and follows branches", () => {
    const focus = dir("root", [
      dir("a", [other(100, 2)]),
      dir("b", [other(200, 3)]),
      leaf("c", 300),
    ]);
    const root = hierarchy<LayoutNode>(focus);
    root.each((node) => {
      (node as { value?: number }).value = node.data.allocated;
    });
    const laid = treemap<LayoutNode>().size([400, 300])(root) as TreemapNode;
    const nodes = laid
      .descendants()
      .filter((node) => node.depth > 0 && (node.value ?? 0) > 0)
      .sort((a, b) => a.depth - b.depth);

    const headers = new WeakMap<TreemapNode, number>();
    for (const node of nodes) {
      if (node.depth === 1 && node.children) headers.set(node, 18);
    }
    const targets = treemapTargets(nodes, laid, headers);
    const keys = targets.map((item) => item.key);
    expect(keys).toHaveLength(new Set(keys).size);

    const remainders = targets.filter((item) => item.node.data.is_other);
    expect(remainders).toHaveLength(2);
    expect(remainders[0]?.key).not.toBe(remainders[1]?.key);

    const branches = new Set(targets.map((item) => item.branch));
    expect(branches.size).toBeGreaterThan(1);

    for (const item of targets) {
      if (item.node.depth === 1 && item.node.children) {
        expect(item.header).toBe(18);
      }
    }
  });
});

describe("treemapTileRadius", () => {
  it("rounds a roomy tile and never exceeds a quarter of its shorter side", () => {
    expect(treemapTileRadius(200, 120)).toBe(6);
    for (const [width, height] of [
      [8, 200],
      [200, 3],
      [1, 1],
      [0, 50],
    ] as const) {
      const radius = treemapTileRadius(width, height);
      expect(radius).toBeGreaterThanOrEqual(0);
      expect(radius).toBeLessThanOrEqual(Math.min(width, height) / 4);
    }
  });
});
