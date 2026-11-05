import { describe, expect, it } from "vitest";
import { sparklineArea, sparklinePath, sparklinePoints } from "./sparkline";

describe("sparkline geometry", () => {
  it("spans the full width, oldest first", () => {
    const points = sparklinePoints([1, 2, 3], 100, 20);

    expect(points).toHaveLength(3);
    expect(points.map((point) => point.x)).toEqual([0, 50, 100]);
  });

  it("maps the smallest value to the floor and the largest to the top", () => {
    const points = sparklinePoints([10, 30, 20], 100, 20);

    expect(points[0]!.y).toBe(20);
    expect(points[1]!.y).toBe(0);
    expect(points[2]!.y).toBe(10);
  });

  it("keeps a flat series on the middle line", () => {
    const points = sparklinePoints([7, 7, 7], 100, 20);

    expect(points.every((point) => point.y === 10)).toBe(true);
  });

  it("has no shape for fewer than two values", () => {
    expect(sparklinePoints([], 100, 20)).toEqual([]);
    expect(sparklinePoints([5], 100, 20)).toEqual([]);
  });

  it("refuses a box with no size", () => {
    expect(sparklinePoints([1, 2], 0, 20)).toEqual([]);
    expect(sparklinePoints([1, 2], 100, 0)).toEqual([]);
  });

  it("writes a path that starts with a move and joins every point", () => {
    const path = sparklinePath(sparklinePoints([1, 2, 3], 100, 20));

    expect(path.startsWith("M")).toBe(true);
    expect(path.match(/L/g)).toHaveLength(2);
  });

  it("closes the area against the floor", () => {
    const points = sparklinePoints([1, 2, 3], 100, 20);
    const area = sparklineArea(points, 20);

    expect(area.endsWith("Z")).toBe(true);
    expect(area).toContain("L100 20");
    expect(area).toContain("L0 20");
  });

  it("has an empty area without points", () => {
    expect(sparklineArea([], 20)).toBe("");
  });
});
