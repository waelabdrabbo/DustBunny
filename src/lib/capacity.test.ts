import { describe, expect, it } from "vitest";
import { capacity } from "./capacity";

const GB = 1024 ** 3;

const volume = (id: string, total: number, used: number) => ({
  id,
  total_bytes: total,
  used_bytes: used,
});

describe("capacity", () => {
  it("splits one volume into used and free", () => {
    const result = capacity([volume("disk", 460 * GB, 380 * GB)]);
    expect(result.slices).toHaveLength(1);
    expect(result.slices[0]?.percent).toBeCloseTo(82.6087, 3);
    expect(result.usedPercent).toBeCloseTo(82.6087, 3);
    expect(result.freePercent).toBeCloseTo(17.3913, 3);
  });

  it("keeps the segments and the free remainder at 100 across volumes", () => {
    const result = capacity([
      volume("a", 500 * GB, 100 * GB),
      volume("b", 300 * GB, 150 * GB),
    ]);
    const segmented = result.slices.reduce((sum, slice) => sum + slice.percent, 0);
    expect(segmented).toBeCloseTo(result.usedPercent, 9);
    expect(segmented + result.freePercent).toBeCloseTo(100, 9);
    expect(result.totalBytes).toBe(800 * GB);
    expect(result.usedBytes).toBe(250 * GB);
  });

  it("leaves out volumes with no used space", () => {
    const result = capacity([
      volume("empty", 100 * GB, 0),
      volume("full", 100 * GB, 40 * GB),
    ]);
    expect(result.slices.map((slice) => slice.volume.id)).toEqual(["full"]);
    expect(result.usedPercent).toBeCloseTo(20, 6);
  });

  it("returns an empty bar when no volume reports a total", () => {
    const result = capacity([volume("unknown", 0, 0), volume("broken", 0, 5 * GB)]);
    expect(result.slices).toEqual([]);
    expect(result.usedPercent).toBe(0);
    expect(result.freePercent).toBe(0);
    expect(result.totalBytes).toBe(0);
  });

  it("clamps a volume that reports more used than total", () => {
    const result = capacity([volume("odd", 100 * GB, 130 * GB)]);
    expect(result.usedBytes).toBe(100 * GB);
    expect(result.usedPercent).toBe(100);
    expect(result.freePercent).toBe(0);
    expect(result.slices[0]?.percent).toBe(100);
  });
});
