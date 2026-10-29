import { describe, expect, it } from "vitest";
import type { LayoutNode } from "@/lib/types";
import {
  MIN_SLICE_ARC_PX,
  MIN_SLICE_THICKNESS_PX,
  layoutSunburst,
  sliceAt,
  type DrawnSlice,
  type LaidNode,
} from "./sunburstLayout";

let nextId = 1;

function leaf(name: string, size: number): LayoutNode {
  return {
    id: nextId++,
    name,
    kind: "file",
    size,
    allocated: size,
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
  const size = children.reduce((sum, child) => sum + child.allocated, 0);
  return {
    id: nextId++,
    name,
    kind: "dir",
    size,
    allocated: size,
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

function other(size: number, count: number): LayoutNode {
  return {
    id: 0xffffffff,
    name: "",
    kind: "other",
    size,
    allocated: size,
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

function rootOf(children: LayoutNode[]): LayoutNode {
  const root = dir("root", children);
  root.is_dir = true;
  return root;
}

function named(layout: ReturnType<typeof layoutSunburst>, name: string) {
  return layout?.nodes.find((node) => node.data.name === name);
}

function remainder(layout: ReturnType<typeof layoutSunburst>) {
  return layout?.nodes.find((node) => node.data.is_other);
}

describe("layoutSunburst", () => {
  it("folds siblings below the clickable floor into one remainder", () => {
    const tiny = Array.from({ length: 10 }, (_, index) =>
      leaf(`tiny-${index}`, 9_000),
    );
    const focus = rootOf([dir("big", [leaf("inside", 910_000)]), ...tiny]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);

    expect(layout).not.toBeNull();
    for (const item of tiny) expect(named(layout, item.name)).toBeUndefined();

    const group = remainder(layout);
    expect(group).toBeDefined();
    expect(group?.data.other_count).toBe(10);
    expect(group?.data.size).toBe(90_000);
    expect(group?.depth).toBe(1);
    expect(layout?.branchOf(group!)).toBe(-1);
  });

  it("keeps a slice that clears the floor even when a sibling is much larger", () => {
    const focus = rootOf([leaf("big", 800_000), leaf("medium", 200_000)]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);

    expect(named(layout, "medium")).toBeDefined();
    expect(remainder(layout)).toBeUndefined();
  });

  it("never draws an individual slice below the hit floor", () => {
    const sizes = [
      500_000, 200_000, 100_000, 90_000, 80_000, 20_000, 9_000, 1_000,
    ];
    const focus = rootOf(
      sizes.map((size, index) => leaf(`item-${index}`, size)),
    );
    const layout = layoutSunburst(focus, "allocated", 640, 640);

    expect(layout?.nodes.length).toBeGreaterThan(1);
    for (const node of layout!.nodes) {
      const arc = (node.x1 - node.x0) * (node.y0 + 1);
      expect(arc).toBeGreaterThanOrEqual(MIN_SLICE_ARC_PX - 1e-6);
      expect(node.y1 - node.y0).toBeGreaterThanOrEqual(
        MIN_SLICE_THICKNESS_PX - 1e-6,
      );
    }
  });

  it("folds the server's remainder and small siblings into one group", () => {
    const focus = rootOf([
      leaf("big", 900_000),
      other(99_000, 7),
      leaf("tiny", 1_000),
    ]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);
    const groups = layout!.nodes.filter((node) => node.data.is_other);

    expect(groups).toHaveLength(1);
    expect(groups[0]?.data.other_count).toBe(8);
    expect(groups[0]?.data.size).toBe(100_000);
    expect(groups[0]?.data.id).toBeLessThan(0);
  });

  it("caps the rings at the pane's clickable thickness", () => {
    let deep = leaf("leaf", 1_000);
    for (let level = 0; level < 6; level += 1)
      deep = dir(`level-${level}`, [deep]);
    const focus = rootOf([deep]);

    const tiny = layoutSunburst(focus, "allocated", 120, 120);
    expect(tiny?.nodes.length).toBeGreaterThan(0);
    expect(Math.max(...tiny!.nodes.map((node) => node.depth))).toBe(2);
    for (const node of tiny!.nodes) {
      expect(node.y1 - node.y0).toBeGreaterThanOrEqual(
        MIN_SLICE_THICKNESS_PX - 1e-6,
      );
    }

    const roomy = layoutSunburst(focus, "allocated", 200, 200);
    expect(Math.max(...roomy!.nodes.map((node) => node.depth))).toBe(3);
    for (const node of roomy!.nodes) {
      expect(node.y1 - node.y0).toBeGreaterThanOrEqual(
        MIN_SLICE_THICKNESS_PX - 1e-6,
      );
    }
  });

  it("keeps branch colours tied to the focused folder's order", () => {
    const tiny = Array.from({ length: 10 }, (_, index) =>
      leaf(`tiny-${index}`, 4_000),
    );
    const focus = rootOf([leaf("b", 400_000), leaf("c", 560_000), ...tiny]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);

    expect(layout?.branchOf(named(layout, "b")!)).toBe(0);
    expect(layout?.branchOf(named(layout, "c")!)).toBe(1);
    expect(layout?.branchOf(remainder(layout)!)).toBe(-1);
  });

  it("keeps a server-folded remainder as a labelled summary", () => {
    const focus = rootOf([leaf("big", 900_000), other(100_000, 40)]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);
    const group = remainder(layout);

    expect(layout?.root.children?.some((child) => child.data.is_other)).toBe(
      true,
    );
    expect(group).toBeDefined();
    expect(group?.data.is_other).toBe(true);
    expect(group?.data.other_count).toBe(40);
  });

  it("does not paint a remainder too thin to see or click", () => {
    const focus = rootOf([leaf("big", 999_000), leaf("tiny", 1_000)]);
    const layout = layoutSunburst(focus, "allocated", 800, 800);

    expect(layout?.root.children?.some((child) => child.data.is_other)).toBe(
      true,
    );
    expect(layout?.nodes.some((node) => node.data.is_other)).toBe(false);
  });

  it("keeps every parent's bytes when it folds", () => {
    const focus = rootOf([
      dir("big", [
        leaf("one", 400_000),
        leaf("two", 300_000),
        leaf("three", 1),
      ]),
      leaf("middle", 250_000),
      leaf("tiny", 49_999),
    ]);
    const layout = layoutSunburst(focus, "allocated", 700, 700);

    for (const node of layout!.nodes) {
      const children = node.data.children;
      if (!children || children.length === 0) continue;
      const sum = children.reduce((total, child) => total + child.allocated, 0);
      expect(sum).toBe(node.data.allocated);
    }
  });

  it("refuses a pane too small to lay out", () => {
    expect(
      layoutSunburst(rootOf([leaf("a", 1)]), "allocated", 20, 20),
    ).toBeNull();
  });
});

describe("sliceAt", () => {
  const fake = (depth: number) => ({ depth }) as unknown as LaidNode;

  it("reads angles from twelve o'clock, clockwise", () => {
    const quadrant: DrawnSlice = {
      node: fake(1),
      x0: 0,
      x1: Math.PI / 2,
      y0: 100,
      y1: 200,
    };

    expect(sliceAt([quadrant], 0, -150, 0, 0)).toBe(quadrant);
    expect(sliceAt([quadrant], 150, 0, 0, 0)).toBe(quadrant);
    expect(sliceAt([quadrant], -150, 0, 0, 0)).toBeNull();
    expect(sliceAt([quadrant], 0, 150, 0, 0)).toBeNull();
    expect(sliceAt([quadrant], 0, -50, 0, 0)).toBeNull();
  });

  it("prefers the deeper slice when two overlap", () => {
    const full: DrawnSlice = {
      node: fake(1),
      x0: 0,
      x1: Math.PI * 2,
      y0: 100,
      y1: 200,
    };
    const quadrant: DrawnSlice = {
      node: fake(2),
      x0: 0,
      x1: Math.PI / 2,
      y0: 100,
      y1: 200,
    };

    expect(sliceAt([full, quadrant], 100, 0, 0, 0)).toBe(quadrant);
    expect(sliceAt([full, quadrant], -100, 0, 0, 0)).toBe(full);
  });
});
