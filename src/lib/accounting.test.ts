import { describe, expect, it } from "vitest";
import { accounting } from "./accounting";

const GB = 1000 ** 3;

describe("accounting", () => {
  it("splits used space into scanned and hidden bytes", () => {
    const result = accounting(338 * GB, 420 * GB);
    expect(result.scanned).toBe(338 * GB);
    expect(result.used).toBe(420 * GB);
    expect(result.hidden).toBe(82 * GB);
    expect(result.share).toBeCloseTo(338 / 420, 10);
  });

  it("has no share without a volume figure", () => {
    const result = accounting(5 * GB, 0);
    expect(result.share).toBeNull();
    expect(result.hidden).toBe(0);
  });

  it("never reports negative hidden space or more than the whole disk", () => {
    const result = accounting(120 * GB, 100 * GB);
    expect(result.hidden).toBe(0);
    expect(result.share).toBe(1);
  });

  it("treats negative input as empty", () => {
    const result = accounting(-5, 10);
    expect(result.scanned).toBe(0);
    expect(result.hidden).toBe(10);
  });
});
