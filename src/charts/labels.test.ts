import { describe, expect, it } from "vitest";
import {
  chordWidth,
  ellipsize,
  fitsHorizontally,
  labelAngle,
  wrapLines,
} from "./labels";

const measure = (text: string) => text.length * 6;

describe("chordWidth", () => {
  it("is the straight line a label can run along at a radius", () => {
    expect(chordWidth(0, 100)).toBe(0);
    expect(chordWidth(Math.PI, 100)).toBeCloseTo(200, 9);
    expect(chordWidth(Math.PI / 3, 100)).toBeCloseTo(100, 9);
  });

  it("never asks for more than a half turn", () => {
    expect(chordWidth(Math.PI * 2, 100)).toBeCloseTo(200, 9);
  });
});

describe("labelAngle", () => {
  it("runs along the ring and flips so it never reads upside down", () => {
    expect(labelAngle(0)).toBeCloseTo(0, 9);
    expect(labelAngle(Math.PI / 4)).toBeCloseTo(Math.PI / 4, 9);
    expect(labelAngle(Math.PI / 2)).toBeCloseTo(Math.PI / 2, 9);
    expect(labelAngle((3 * Math.PI) / 4)).toBeCloseTo(-Math.PI / 4, 9);
    expect(labelAngle(Math.PI)).toBeCloseTo(0, 9);
    expect(labelAngle((5 * Math.PI) / 4)).toBeCloseTo(Math.PI / 4, 9);
    expect(labelAngle((3 * Math.PI) / 2)).toBeCloseTo(-Math.PI / 2, 9);
    expect(labelAngle((7 * Math.PI) / 4)).toBeCloseTo(-Math.PI / 4, 9);
  });
});

describe("fitsHorizontally", () => {
  it("keeps a wide label across the ring at the top", () => {
    expect(fitsHorizontally(0, 100, Math.PI / 2, 80, 120, 100, 14)).toBe(true);
  });

  it("rejects a label that runs out of the ring at the side", () => {
    expect(
      fitsHorizontally(Math.PI / 2, 100, Math.PI / 2, 80, 120, 100, 14),
    ).toBe(false);
  });

  it("rejects a label wider than its wedge's angle", () => {
    expect(fitsHorizontally(0, 100, 0.3, 80, 200, 120, 14)).toBe(false);
    expect(fitsHorizontally(0, 100, 0.3, 80, 200, 24, 14)).toBe(true);
  });
});

describe("ellipsize", () => {
  it("leaves a line that fits alone", () => {
    expect(ellipsize(measure, "Rugby", 72)).toBe("Rugby");
  });

  it("cuts a long line to the width, ellipsis included", () => {
    const cut = ellipsize(measure, "Extraordinarily", 72);
    expect(cut.endsWith("…")).toBe(true);
    expect(measure(cut)).toBeLessThanOrEqual(72);
  });

  it("has nothing to cut from an empty label", () => {
    expect(ellipsize(measure, "", 72)).toBe("");
  });
});

describe("wrapLines", () => {
  it("keeps words whole on the fewest lines that fit", () => {
    expect(wrapLines(measure, "Australian Rules", 72, 2)).toEqual([
      "Australian",
      "Rules",
    ]);
    expect(wrapLines(measure, "Rugby Union", 72, 2)).toEqual(["Rugby Union"]);
  });

  it("marks the last line when the lines run out", () => {
    expect(wrapLines(measure, "American Football Team", 72, 1)).toEqual([
      "American…",
    ]);
    expect(wrapLines(measure, "American Football Team", 72, 2)).toEqual([
      "American",
      "Football…",
    ]);
  });

  it("breaks names at their separators", () => {
    expect(wrapLines(measure, "jewar.app.dSYM", 72, 2)).toEqual([
      "jewar.app.",
      "dSYM",
    ]);
  });

  it("cuts a single word wider than the line", () => {
    const lines = wrapLines(measure, "Extraordinarily", 72, 1);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.endsWith("…")).toBe(true);
    expect(measure(lines[0]!)).toBeLessThanOrEqual(72);
  });

  it("preserves leading dots on extension and dotfile labels", () => {
    expect(wrapLines(measure, ".iso", 72, 1)).toEqual([".iso"]);
    expect(wrapLines(measure, ".gitignore", 72, 1)).toEqual([".gitignore"]);
  });

  it("returns nothing for an empty label or no room", () => {
    expect(wrapLines(measure, "  ", 72, 2)).toEqual([]);
    expect(wrapLines(measure, "Rugby", 72, 0)).toEqual([]);
    expect(wrapLines(measure, "Rugby", 2, 2)).toEqual([]);
  });
});
