import { describe, expect, it } from "vitest";
import type { LayoutNode, NodeRow } from "./types";
import {
  FILTER_MORE_NODE_ID,
  buildExtensionGroupLayoutNode,
  buildFilteredRowsNode,
  buildGroupLayoutNode,
  fitItemCount,
  groupPageLimit,
} from "./moreGroup";

function makeRow(id: number, bytes: number, isDir = false): NodeRow {
  return {
    id,
    name: `item-${id}`,
    path: `/root/item-${id}`,
    kind: isDir ? "dir" : "file",
    size: bytes,
    allocated: bytes,
    mtime: 1_700_000_000,
    file_count: isDir ? 2 : 0,
    flags: 0,
    is_dir: isDir,
  };
}

function makeNode(id: number, bytes: number): LayoutNode {
  return {
    id,
    name: `node-${id}`,
    kind: "file",
    size: bytes,
    allocated: bytes,
    mtime: 1_700_000_000,
    file_count: 1,
    dir_count: 0,
    flags: 0,
    is_dir: false,
    is_other: false,
    other_count: 0,
    children: [],
  };
}

describe("buildGroupLayoutNode", () => {
  it("builds a chart node with the page rows and a nested remainder slice", () => {
    const rows = [makeRow(20, 300), makeRow(21, 200, true)];
    const node = buildGroupLayoutNode(
      { offset: 12, count: 50, allocated: 1000, size: 1000 },
      rows,
      62,
      "50 more",
      "allocated",
    );

    expect(node.name).toBe("50 more");
    expect(node.allocated).toBe(1000);
    expect(node.children).toHaveLength(3);
    expect(node.children[0]?.id).toBe(20);
    expect(node.children[1]?.is_dir).toBe(true);
    expect(node.children[2]?.is_other).toBe(true);
    expect(node.children[2]?.other_count).toBe(48);
    expect(node.children[2]?.allocated).toBe(500);
  });

  it("omits the remainder slice on the final page", () => {
    const rows = [makeRow(30, 400), makeRow(31, 100)];
    const node = buildGroupLayoutNode(
      { offset: 12, count: 2, allocated: 500, size: 500 },
      rows,
      14,
      "2 more",
      "allocated",
    );

    expect(node.children).toHaveLength(2);
    expect(node.children.some((child) => child.is_other)).toBe(false);
  });
});

describe("buildFilteredRowsNode", () => {
  const base: LayoutNode = {
    ...makeNode(1, 0),
    name: "fixture",
    is_dir: true,
    children: [makeNode(10, 1000), makeNode(11, 500)],
  };

  it("adds the matching rows the layout never listed", () => {
    const node = buildFilteredRowsNode(
      base,
      [makeRow(10, 1000), makeRow(12, 300)],
      null,
    );

    expect(node.children.map((child) => child.id)).toEqual([10, 11, 12]);
    expect(node.allocated).toBe(1800);
  });

  it("replaces the rows the capped listing hides with one remainder slice", () => {
    const node = buildFilteredRowsNode(
      base,
      [makeRow(10, 1000), makeRow(11, 500), makeRow(12, 300)],
      { ids: [11, 12], count: 4, bytes: 700 },
    );

    expect(node.children.map((child) => child.id)).toEqual([
      10,
      FILTER_MORE_NODE_ID,
    ]);
    const fold = node.children[1]!;
    expect(fold.is_other).toBe(true);
    expect(fold.other_count).toBe(4);
    expect(fold.allocated).toBe(700);
    expect(node.allocated).toBe(1700);
  });

  it("leaves the base untouched when nothing was merged or folded", () => {
    expect(buildFilteredRowsNode(base, [], null)).toBe(base);
  });
});

describe("fitItemCount and groupPageLimit", () => {
  it("adapts row capacity to viewport height and reserves optional rows", () => {
    expect(fitItemCount(0, 48)).toBeNull();
    expect(fitItemCount(440, 48)).toBe(9);
    expect(fitItemCount(970, 48)).toBe(20);
    expect(fitItemCount(440, 48, 1)).toBe(8);
    expect(fitItemCount(120, 48)).toBe(4);
    expect(fitItemCount(4000, 48)).toBe(48);
    expect(fitItemCount(478, 46, 0, 2)).toBe(10);
    expect(fitItemCount(477, 46, 0, 2)).toBe(9);
  });

  it("reserves one slot for a nested remainder only when more items remain", () => {
    expect(groupPageLimit(50, 10)).toBe(9);
    expect(groupPageLimit(10, 10)).toBe(10);
    expect(groupPageLimit(6, 10)).toBe(10);
  });
});

describe("buildExtensionGroupLayoutNode", () => {
  it("builds extension slices with ext_group tags and a nested remainder", () => {
    const node = buildExtensionGroupLayoutNode(
      { offset: 10, count: 5, allocated: 1000, size: 900 },
      [
        {
          ext: "svg",
          file_type: "image",
          allocated: 400,
          logical: 350,
          files: 12,
        },
        {
          ext: "",
          file_type: "other",
          allocated: 200,
          logical: 180,
          files: 4,
        },
      ],
      15,
      "5 more",
      "allocated",
      "(no extension)",
    );

    expect(node.children).toHaveLength(3);
    expect(node.children[0]?.name).toBe(".svg");
    expect(node.children[0]?.ext_group).toBe("svg");
    expect(node.children[1]?.name).toBe("(no extension)");
    expect(node.children[1]?.ext_group).toBe("");
    expect(node.children[2]?.is_other).toBe(true);
    expect(node.children[2]?.other_count).toBe(3);
    expect(node.children[2]?.allocated).toBe(400);
  });
});
