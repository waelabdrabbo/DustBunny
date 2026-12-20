import { describe, expect, it } from "vitest";
import { hiddenCrumbCount } from "./crumbFit";

describe("hiddenCrumbCount", () => {
  const widths = [40, 100, 100, 100, 80];

  it("keeps every crumb when the trail fits", () => {
    expect(hiddenCrumbCount(widths, 1000, 30, 2)).toBe(0);
  });

  it("folds the oldest middle crumbs first, only as many as needed", () => {
    // All five: 420 + 4 gaps = 428. Folding one: 320 + 30 + 4 gaps = 358.
    expect(hiddenCrumbCount(widths, 400, 30, 2)).toBe(1);
    // Folding two: 220 + 30 + 3 gaps = 256.
    expect(hiddenCrumbCount(widths, 300, 30, 2)).toBe(2);
  });

  it("never folds the first or last crumb", () => {
    expect(hiddenCrumbCount(widths, 10, 30, 2)).toBe(3);
    expect(hiddenCrumbCount([40, 80], 10, 30, 2)).toBe(0);
  });
});
