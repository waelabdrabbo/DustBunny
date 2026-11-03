import { describe, expect, it } from "vitest";
import {
  blendOver,
  brighten,
  chartPalette,
  chartPalettes,
  contrastRatio,
  familyFill,
  hexToRgb,
  hiddenFill,
  inkFor,
  luminance,
} from "./colors";

describe("chart fill labels", () => {
  it.each(["light", "dark"] as const)("keep every %s palette label at 4.5:1", (theme) => {
    for (const fill of chartPalettes[theme]) {
      expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("picks the ink with more contrast on a mid tone", () => {
    for (const fill of ["#7AC7C4", "#B8A1F0", "#9E5F00", "#786650"]) {
      const chosen = contrastRatio(fill, inkFor(fill));
      const other = inkFor(fill) === "#101319" ? "#F7F7F7" : "#101319";
      expect(chosen).toBeGreaterThanOrEqual(contrastRatio(fill, other));
    }
  });
});

describe("chart hover", () => {
  it("brightens a fill by 120% and clamps at white", () => {
    expect(brighten("#7900ff")).toBe("#9100ff");
    expect(brighten("#7ac7c4")).toBe("#92efeb");
    expect(brighten("#ffffff")).toBe("#ffffff");
  });

  it.each(["light", "dark"] as const)(
    "keeps every %s brightened hover fill at 4.5:1",
    (theme) => {
      for (const fill of chartPalettes[theme]) {
        const hover = brighten(fill);
        expect(contrastRatio(hover, inkFor(hover))).toBeGreaterThanOrEqual(4.5);
      }
    },
  );
});

function hue(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((channel) => channel / 255) as [number, number, number];
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  if (delta === 0) return 0;
  const base =
    max === r ? ((g - b) / delta) % 6 : max === g ? (b - r) / delta + 2 : (r - g) / delta + 4;
  return (base * 60 + 360) % 360;
}

function hueDistance(left: number, right: number): number {
  const raw = Math.abs(left - right) % 360;
  return raw > 180 ? 360 - raw : raw;
}

describe("chart palette", () => {
  it.each(["light", "dark"] as const)("gives every %s slot its own hue", (theme) => {
    const hues = chartPalettes[theme].map(hue);
    for (let left = 0; left < hues.length; left += 1) {
      for (let right = left + 1; right < hues.length; right += 1) {
        expect(hueDistance(hues[left]!, hues[right]!)).toBeGreaterThanOrEqual(15);
      }
    }
  });

  it.each(["light", "dark"] as const)("keeps the %s last slot warm for remainders", (theme) => {
    const last = hue(chartPalettes[theme][chartPalettes[theme].length - 1]!);
    expect(last).toBeGreaterThan(15);
    expect(last).toBeLessThan(50);
  });
});

describe("color families", () => {
  it("starts with the app accent", () => {
    expect(chartPalette[0]).toBe("#7900FF");
  });

  it.each(["light", "dark"] as const)("keeps %s children inside the parent hue", (theme) => {
    for (const base of chartPalette) {
      for (const level of [1, 2, 3]) {
        const fill = familyFill(base, level, theme);
        expect(fill).not.toBe(base);
        expect(hueDistance(hue(fill), hue(base))).toBeLessThan(12);
      }
    }
  });

  it.each(["light", "dark"] as const)("brightens every child on the %s surface", (theme) => {
    const parent = luminance(familyFill("#7900FF", 0, theme));
    const child = luminance(familyFill("#7900FF", 1, theme));
    const grandchild = luminance(familyFill("#7900FF", 2, theme));
    expect(child).toBeGreaterThan(parent);
    expect(grandchild).toBeGreaterThan(child);
  });

  it("stops varying before a family turns white or black", () => {
    const deep = familyFill("#7900FF", 9, "dark");
    expect(contrastRatio(deep, "#FFFFFF")).toBeGreaterThan(1.4);
  });
});

describe("hidden space fill", () => {
  it.each(["light", "dark"] as const)("keeps the %s fill neutral and readable", (theme) => {
    const fill = hiddenFill(theme);
    expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    const [r, g, b] = hexToRgb(fill);
    expect(Math.max(r, g, b) - Math.min(r, g, b)).toBeLessThan(40);
  });
});

describe("chart remainder", () => {
  it("keeps the dimmed remainder label readable", () => {
    for (const [theme, surface] of [
      ["light", "#fafafa"],
      ["dark", "#161c26"],
    ] as const) {
      const fill = blendOver(chartPalettes[theme][chartPalettes[theme].length - 1]!, surface, 0.9);
      expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    }
  });
});
