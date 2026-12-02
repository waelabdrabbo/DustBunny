import { describe, expect, it } from "vitest";
import {
  blendOver,
  brighten,
  centerInks,
  chartBase,
  chartNeutrals,
  chartSurface,
  contrastRatio,
  familyFill,
  hexToRgb,
  hiddenFill,
  inkFor,
  luminance,
  neutralFill,
  paletteFor,
} from "./colors";

function hue(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((channel) => channel / 255) as [
    number,
    number,
    number,
  ];
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  if (delta === 0) return 0;
  const base =
    max === r
      ? ((g - b) / delta) % 6
      : max === g
        ? (b - r) / delta + 2
        : (r - g) / delta + 4;
  return (base * 60 + 360) % 360;
}

function hueDistance(left: number, right: number): number {
  const raw = Math.abs(left - right) % 360;
  return raw > 180 ? 360 - raw : raw;
}

function chroma(hex: string): number {
  const [r, g, b] = hexToRgb(hex);
  return Math.max(r, g, b) - Math.min(r, g, b);
}

describe("chart gradient", () => {
  it("samples one colour per branch", () => {
    for (const count of [1, 2, 5, 12, 30, 60]) {
      expect(paletteFor("light", count)).toHaveLength(count);
      expect(paletteFor("dark", count)).toHaveLength(count);
    }
  });

  it("starts at terracotta and ends at slate denim", () => {
    for (const theme of ["light", "dark"] as const) {
      const palette = paletteFor(theme, 12);
      expect(hue(palette[0]!)).toBeGreaterThan(5);
      expect(hue(palette[0]!)).toBeLessThan(35);
      expect(hue(palette[11]!)).toBeGreaterThan(195);
      expect(hue(palette[11]!)).toBeLessThan(235);
    }
  });

  it("keeps the endpoints stable as the branch count changes", () => {
    const two = paletteFor("light", 2);
    const twelve = paletteFor("light", 12);
    expect(two[0]).toBe(twelve[0]);
    expect(two[1]).toBe(twelve[11]);
  });

  it("never repeats a colour within a palette", () => {
    for (const theme of ["light", "dark"] as const) {
      const palette = paletteFor(theme, 12);
      expect(new Set(palette).size).toBe(12);
    }
  });

  it("lifts the dark samples above their light counterparts", () => {
    const light = paletteFor("light", 12);
    const dark = paletteFor("dark", 12);
    for (let index = 0; index < 12; index += 1) {
      expect(luminance(dark[index]!)).toBeGreaterThan(luminance(light[index]!));
    }
  });

  it.each(["light", "dark"] as const)(
    "keeps every %s sample at 3:1 on the card and 4.5:1 for its label",
    (theme) => {
      for (const fill of paletteFor(theme, 12)) {
        expect(contrastRatio(fill, chartSurface(theme))).toBeGreaterThanOrEqual(
          3,
        );
        expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
      }
    },
  );

  it("widens the hue step as the branch count falls", () => {
    const few = paletteFor("light", 3);
    const many = paletteFor("light", 12);
    const fewStep = hueDistance(hue(few[0]!), hue(few[1]!));
    const manyStep = hueDistance(hue(many[0]!), hue(many[1]!));
    expect(fewStep).toBeGreaterThan(manyStep);
  });

  it("reuses the sampled palette for a theme and count", () => {
    expect(paletteFor("light", 7)).toBe(paletteFor("light", 7));
  });

  it("takes white labels on light and black labels on dark", () => {
    for (const fill of paletteFor("light", 12)) {
      expect(inkFor(fill)).toBe("#FFFFFF");
    }
    for (const fill of paletteFor("dark", 12)) {
      expect(inkFor(fill)).toBe("#000000");
    }
    for (const slot of ["other", "hidden"] as const) {
      expect(inkFor(neutralFill("light", slot))).toBe("#FFFFFF");
    }
  });
});

describe("chart labels and hover", () => {
  it("picks the ink with more contrast on a mid tone", () => {
    for (const fill of ["#7AC7C4", "#B8A1F0", "#9E5F00", "#786650"]) {
      const chosen = contrastRatio(fill, inkFor(fill));
      const other = inkFor(fill) === "#000000" ? "#FFFFFF" : "#000000";
      expect(chosen).toBeGreaterThanOrEqual(contrastRatio(fill, other));
    }
  });

  it("brightens a fill by 120% and clamps at white", () => {
    expect(brighten("#3fa37a")).toBe("#4cc492");
    expect(brighten("#7ac7c4")).toBe("#92efeb");
    expect(brighten("#ffffff")).toBe("#ffffff");
  });

  it.each(["light", "dark"] as const)(
    "keeps the %s sunburst center legible on its disc",
    (theme) => {
      const center = centerInks(theme);
      expect(contrastRatio(center.title, center.disc)).toBeGreaterThanOrEqual(
        4.5,
      );
      expect(contrastRatio(center.meta, center.disc)).toBeGreaterThanOrEqual(
        4.5,
      );
    },
  );

  it.each(["light", "dark"] as const)(
    "keeps every %s brightened hover fill at 4.5:1",
    (theme) => {
      for (const fill of [
        ...paletteFor(theme, 12),
        neutralFill(theme, "other"),
      ]) {
        const hover = brighten(fill);
        expect(contrastRatio(hover, inkFor(hover))).toBeGreaterThanOrEqual(4.5);
      }
    },
  );
});

describe("color families", () => {
  it.each(["light", "dark"] as const)(
    "lightens %s children toward white",
    (theme) => {
      for (const base of paletteFor(theme, 6)) {
        for (const level of [1, 2, 3]) {
          const fill = familyFill(base, level, theme);
          expect(fill).not.toBe(base);
          expect(luminance(fill)).toBeGreaterThan(luminance(base));
          expect(hueDistance(hue(fill), hue(base))).toBeLessThan(12);
        }
      }
    },
  );

  it("steps one shade per level and stops before white", () => {
    const base = paletteFor("light", 1)[0]!;
    const first = familyFill(base, 1, "light");
    const second = familyFill(base, 2, "light");
    expect(luminance(first)).toBeGreaterThan(luminance(base));
    expect(luminance(second)).toBeGreaterThan(luminance(first));
    expect(
      contrastRatio(familyFill(base, 9, "light"), "#FFFFFF"),
    ).toBeGreaterThan(1.4);
  });
});

describe("chart fill source", () => {
  it.each(["light", "dark"] as const)(
    "paints %s hidden space and remainders with the neutrals",
    (theme) => {
      const palette = paletteFor(theme, 5);
      expect(chartBase({ id: -1, is_other: false }, 3, palette, theme)).toBe(
        hiddenFill(theme),
      );
      expect(chartBase({ id: -1, is_other: true }, -1, palette, theme)).toBe(
        neutralFill(theme, "other"),
      );
      expect(
        chartBase({ id: 4294967294, is_other: true }, 4, palette, theme),
      ).toBe(neutralFill(theme, "other"));
    },
  );

  it("takes the sample that matches the branch position", () => {
    const palette = paletteFor("dark", 5);
    expect(chartBase({ id: 7, is_other: false }, 0, palette, "dark")).toBe(
      palette[0],
    );
    expect(chartBase({ id: 7, is_other: false }, 4, palette, "dark")).toBe(
      palette[4],
    );
    expect(chartBase({ id: 7, is_other: false }, 99, palette, "dark")).toBe(
      palette[4],
    );
  });
});

describe("chart neutrals", () => {
  it.each(["light", "dark"] as const)(
    "keep the %s neutrals warm and readable",
    (theme) => {
      for (const slot of ["other", "hidden"] as const) {
        const fill = neutralFill(theme, slot);
        expect(chroma(fill)).toBeLessThan(40);
        expect(hue(fill)).toBeGreaterThanOrEqual(25);
        expect(hue(fill)).toBeLessThanOrEqual(65);
        expect(contrastRatio(fill, chartSurface(theme))).toBeGreaterThanOrEqual(
          3,
        );
        expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
        expect(paletteFor(theme, 12)).not.toContain(fill);
      }
      expect(chartNeutrals[theme].other).not.toBe(chartNeutrals[theme].hidden);
    },
  );

  it("keeps the dimmed remainder label readable", () => {
    for (const theme of ["light", "dark"] as const) {
      const fill = blendOver(
        neutralFill(theme, "other"),
        chartSurface(theme),
        0.9,
      );
      expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    }
  });
});
