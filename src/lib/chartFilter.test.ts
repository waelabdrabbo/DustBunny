import { describe, expect, it } from "vitest";
import {
  filterLayoutTree,
  parseChartFilter,
  toScanFilterClauses,
} from "./chartFilter";
import type { LayoutNode } from "./types";

const NOW = 1_750_000_000;
const DAY = 86_400;

function makeNode(
  id: number,
  name: string,
  opts: Partial<LayoutNode> = {},
): LayoutNode {
  return {
    id,
    name,
    kind: opts.is_dir ? "dir" : "file",
    size: opts.size ?? 1024,
    allocated: opts.allocated ?? opts.size ?? 1024,
    mtime: opts.mtime ?? NOW - 5 * DAY,
    file_count: opts.file_count ?? (opts.is_dir ? 0 : 1),
    dir_count: opts.dir_count ?? 0,
    flags: opts.flags ?? 0,
    is_dir: opts.is_dir ?? false,
    is_other: opts.is_other ?? false,
    other_count: opts.other_count ?? 0,
    children: opts.children ?? [],
  };
}

describe("chartFilter", () => {
  const sampleTree = makeNode(1, "root", {
    is_dir: true,
    allocated: 400_000_000,
    size: 400_000_000,
    children: [
      makeNode(2, "logs", {
        is_dir: true,
        allocated: 250_000_000,
        size: 250_000_000,
        children: [
          makeNode(3, "app.log", {
            size: 150 * 1024 * 1024,
            allocated: 150 * 1024 * 1024,
            mtime: NOW - 2 * DAY,
          }),
          makeNode(4, "old.log", {
            size: 100 * 1024 * 1024,
            allocated: 100 * 1024 * 1024,
            mtime: NOW - 90 * DAY,
          }),
        ],
      }),
      makeNode(5, "node_modules", {
        is_dir: true,
        allocated: 120 * 1024 * 1024,
        size: 120 * 1024 * 1024,
        children: [
          makeNode(6, "bundle.js", {
            size: 120 * 1024 * 1024,
            allocated: 120 * 1024 * 1024,
            mtime: NOW - 10 * DAY,
          }),
        ],
      }),
      makeNode(7, "scratch.tmp", {
        size: 30 * 1024 * 1024,
        allocated: 30 * 1024 * 1024,
        mtime: NOW - 1 * DAY,
      }),
    ],
  });

  it("parses globs, sizes, ages, and negations", () => {
    const parsed = parseChartFilter("*.log >100mb <30d !old*");
    expect(parsed.clauses).toHaveLength(4);
    expect(parsed.clauses[0]?.kind).toBe("glob");
    expect(parsed.clauses[1]?.kind).toBe("size");
    expect(parsed.clauses[2]?.kind).toBe("age");
    expect(parsed.clauses[3]?.negated).toBe(true);
  });

  it("filters by glob, size, and age and recomputes directory subtotals", () => {
    const res = filterLayoutTree(
      sampleTree,
      "*.log >100mb <30d",
      "allocated",
      NOW,
    );
    expect(res.active).toBe(true);
    expect(res.matchedCount).toBe(1);
    expect(res.node.children).toHaveLength(1);
    expect(res.node.children[0]?.name).toBe("logs");
    expect(res.node.children[0]?.children.map((c) => c.name)).toEqual([
      "app.log",
    ]);
    expect(res.node.allocated).toBe(150 * 1024 * 1024);
  });

  it("excludes directories and files matching negated globs", () => {
    const res = filterLayoutTree(
      sampleTree,
      "!node_modules !*.tmp",
      "allocated",
      NOW,
    );
    expect(res.matchedCount).toBe(2);
    expect(res.node.children.map((c) => c.name)).toEqual(["logs"]);
  });

  it("returns original node unmodified when expression is empty", () => {
    const res = filterLayoutTree(sampleTree, "   ", "allocated", NOW);
    expect(res.active).toBe(false);
    expect(res.node).toBe(sampleTree);
  });
});

describe("toScanFilterClauses", () => {
  it("keeps each glob as typed and converts sizes and ages", () => {
    expect(toScanFilterClauses("*.log >100mb <30d -*.tmp")).toEqual([
      { kind: "glob", negated: false, pattern: "*.log" },
      { kind: "size", negated: false, op: ">", bytes: 100 * 1024 ** 2 },
      { kind: "age", negated: false, op: "<", seconds: 30 * 86_400 },
      { kind: "glob", negated: true, pattern: "*.tmp" },
    ]);
  });

  it("is empty for a blank filter", () => {
    expect(toScanFilterClauses("   ")).toEqual([]);
  });
});
