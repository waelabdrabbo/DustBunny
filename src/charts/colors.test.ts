import { describe, expect, it } from "vitest";
import {
  blendOver,
  brighten,
  chartBase,
  chartNeutrals,
  chartPalettes,
  chartSurface,
  contrastRatio,
  familyFill,
  hexToRgb,
  hiddenFill,
  inkFor,
  luminance,
  neutralFill,
} from "./colors";

const ACCENT = "#26825C";

describe("chart fill labels", () => {
  it.each(["light", "dark"] as const)("keep every %s palette label at 4.5:1", (theme) => {
    for (const fill of chartPalettes[theme]) {
      expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(["light", "dark"] as const)("keep every %s neutral label at 4.5:1", (theme) => {
    for (const fill of [hiddenFill(theme), neutralFill(theme, "other")]) {
      expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("picks the ink with more contrast on a mid tone", () => {
    for (const fill of ["#7AC7C4", "#B8A1F0", "#9E5F00", "#786650"]) {
      const chosen = contrastRatio(fill, inkFor(fill));
      const other = inkFor(fill) === "#000000" ? "#FFFFFF" : "#000000";
      expect(chosen).toBeGreaterThanOrEqual(contrastRatio(fill, other));
    }
  });
});

describe("chart hover", () => {
  it("brightens a fill by 120% and clamps at white", () => {
    expect(brighten("#3fa37a")).toBe("#4cc492");
    expect(brighten("#7ac7c4")).toBe("#92efeb");
    expect(brighten("#ffffff")).toBe("#ffffff");
  });

  it.each(["light", "dark"] as const)(
    "keeps every %s brightened hover fill at 4.5:1",
    (theme) => {
      for (const fill of [...chartPalettes[theme], neutralFill(theme, "other")]) {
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

function chroma(hex: string): number {
  const [r, g, b] = hexToRgb(hex);
  return Math.max(r, g, b) - Math.min(r, g, b);
}

function lab(hex: string): [number, number, number] {
  const [r, g, b] = hexToRgb(hex).map((channel) => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  const curve = (value: number) =>
    value > 0.008856 ? Math.cbrt(value) : 7.787 * value + 16 / 116;
  const x = curve((r * 0.4124 + g * 0.3576 + b * 0.1805) / 0.95047);
  const y = curve(r * 0.2126 + g * 0.7152 + b * 0.0722);
  const z = curve((r * 0.0193 + g * 0.1192 + b * 0.9505) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}

function deltaE(left: string, right: string): number {
  const [firstL, firstA, firstB] = lab(left);
  const [secondL, secondA, secondB] = lab(right);
  return Math.hypot(firstL - secondL, firstA - secondA, firstB - secondB);
}

describe("chart palette", () => {
  it("caps each theme at three branch hues", () => {
    expect(chartPalettes.light).toHaveLength(3);
    expect(chartPalettes.dark).toHaveLength(3);
  });

  it("gives light and dark their own lifted values", () => {
    expect(chartPalettes.light).not.toEqual(chartPalettes.dark);
    expect(luminance(chartPalettes.dark[0])).toBeGreaterThan(luminance(chartPalettes.light[0]));
    for (let slot = 0; slot < chartPalettes.light.length; slot += 1) {
      expect(
        hueDistance(hue(chartPalettes.dark[slot]!), hue(chartPalettes.light[slot]!)),
      ).toBeLessThan(20);
    }
  });

  it.each(["light", "dark"] as const)("keeps every %s pair of slots apart", (theme) => {
    const palette = chartPalettes[theme];
    for (let left = 0; left < palette.length; left += 1) {
      for (let right = left + 1; right < palette.length; right += 1) {
        expect(deltaE(palette[left]!, palette[right]!)).toBeGreaterThanOrEqual(12);
      }
    }
  });

  it.each(["light", "dark"] as const)(
    "keeps every %s fill readable against the chart card",
    (theme) => {
      const card = chartSurface(theme);
      for (const fill of [
        ...chartPalettes[theme],
        neutralFill(theme, "other"),
        hiddenFill(theme),
      ]) {
        expect(contrastRatio(fill, card)).toBeGreaterThanOrEqual(3);
        expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
      }
    },
  );

  it("keeps the two neutrals free of a data hue", () => {
    for (const theme of ["light", "dark"] as const) {
      expect(chroma(neutralFill(theme, "other"))).toBeLessThan(40);
      expect(chroma(neutralFill(theme, "hidden"))).toBeLessThan(40);
      expect(chartPalettes[theme]).not.toContain(neutralFill(theme, "other"));
      expect(chartPalettes[theme]).not.toContain(neutralFill(theme, "hidden"));
      expect(chartNeutrals[theme].other).not.toBe(chartNeutrals[theme].hidden);
    }
  });

  it("does not reuse a status colour as a data hue", () => {
    const status = ["#ae3b2d", "#f07c6c", "#8a5a00", "#f2c46d", "#2f7d5f", "#8bd3b4"];
    for (const theme of ["light", "dark"] as const) {
      for (const fill of chartPalettes[theme]) {
        expect(status).not.toContain(fill);
      }
    }
  });
});

describe("color families", () => {
  it("starts with the app accent in the light set", () => {
    expect(chartPalettes.light[0]).toBe(ACCENT);
  });

  it.each(["light", "dark"] as const)("keeps %s children inside the parent hue", (theme) => {
    for (const base of chartPalettes[theme]) {
      for (const level of [1, 2, 3]) {
        const fill = familyFill(base, level, theme);
        expect(fill).not.toBe(base);
        expect(hueDistance(hue(fill), hue(base))).toBeLessThan(theme === "light" ? 12 : 32);
      }
    }
  });

  it("steps light children toward white and dark children toward the surface", () => {
    const parent = chartPalettes.light[0]!;
    expect(luminance(familyFill(parent, 1, "light"))).toBeGreaterThan(luminance(parent));
    expect(luminance(familyFill(parent, 2, "light"))).toBeGreaterThan(
      luminance(familyFill(parent, 1, "light")),
    );
    const darkParent = chartPalettes.dark[0]!;
    expect(luminance(familyFill(darkParent, 1, "dark"))).toBeLessThan(luminance(darkParent));
    expect(luminance(familyFill(darkParent, 2, "dark"))).toBeLessThan(
      luminance(familyFill(darkParent, 1, "dark")),
    );
  });

  it("stops varying before a family turns white or black", () => {
    const light = familyFill(ACCENT, 9, "light");
    expect(contrastRatio(light, "#FFFFFF")).toBeGreaterThan(1.4);
    const dark = familyFill(ACCENT, 9, "dark");
    expect(luminance(dark)).toBeGreaterThan(luminance(chartSurface("dark")));
  });
});

describe("chart fill source", () => {
  const remainder = { id: -1, is_other: true };
  const branch = { id: 7, is_other: false };

  it.each(["light", "dark"] as const)(
    "paints %s hidden space and remainders with the neutrals",
    (theme) => {
      expect(chartBase({ id: -1, is_other: false }, 3, chartPalettes[theme], theme)).toBe(
        hiddenFill(theme),
      );
      expect(chartBase(remainder, -1, chartPalettes[theme], theme)).toBe(
        neutralFill(theme, "other"),
      );
      expect(chartPalettes[theme]).not.toContain(neutralFill(theme, "other"));
    },
  );

  it("paints the server's remainder like a folded one", () => {
    expect(chartBase({ id: 4294967294, is_other: true }, 4, chartPalettes.light, "light")).toBe(
      neutralFill("light", "other"),
    );
  });

  it("gives every other node its branch hue, wrapping past the palette", () => {
    expect(chartBase(branch, 2, chartPalettes.dark, "dark")).toBe(chartPalettes.dark[2]);
    expect(chartBase(branch, chartPalettes.dark.length + 1, chartPalettes.dark, "dark")).toBe(
      chartPalettes.dark[1],
    );
  });
});

describe("hidden space fill", () => {
  it.each(["light", "dark"] as const)("keeps the %s fill neutral and readable", (theme) => {
    const fill = hiddenFill(theme);
    expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(fill, chartSurface(theme))).toBeGreaterThanOrEqual(3);
    expect(chroma(fill)).toBeLessThan(40);
  });
});

describe("chart remainder", () => {
  it("keeps the dimmed remainder label readable", () => {
    for (const theme of ["light", "dark"] as const) {
      const fill = blendOver(neutralFill(theme, "other"), chartSurface(theme), 0.9);
      expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
    }
  });
});
