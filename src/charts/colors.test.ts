import { describe, expect, it } from "vitest";
import {
  blendOver,
  brighten,
  chartBase,
  chartPalette,
  chartPalettes,
  contrastRatio,
  familyFill,
  hexToRgb,
  hiddenFill,
  inkFor,
  luminance,
} from "./colors";

const ACCENT = "#26825C";

describe("chart fill labels", () => {
  it.each(["light", "dark"] as const)("keep every %s palette label at 4.5:1", (theme) => {
    for (const fill of chartPalettes[theme]) {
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
  it.each(["light", "dark"] as const)("keeps every %s pair of slots apart", (theme) => {
    const palette = chartPalettes[theme];
    for (let left = 0; left < palette.length; left += 1) {
      for (let right = left + 1; right < palette.length; right += 1) {
        expect(deltaE(palette[left]!, palette[right]!)).toBeGreaterThanOrEqual(12);
      }
    }
  });

  it.each(["light", "dark"] as const)("keeps the %s last slot warm for remainders", (theme) => {
    const last = hue(chartPalettes[theme][chartPalettes[theme].length - 1]!);
    expect(last < 50 || last > 330).toBe(true);
  });
});

describe("chart palette budget", () => {
  const CARD_SURFACE = { light: "#fafafa", dark: "#161c26" } as const;

  it.fails("caps each theme at three branch hues", () => {
    expect(chartPalettes.light.length).toBeLessThanOrEqual(3);
    expect(chartPalettes.dark.length).toBeLessThanOrEqual(3);
  });

  it.fails("gives light and dark their own hue values", () => {
    expect(chartPalettes.light).not.toEqual(chartPalettes.dark);
  });

  it.fails.each(["light", "dark"] as const)(
    "keeps every %s fill readable against the chart card",
    (theme) => {
      for (const fill of [...chartPalettes[theme], hiddenFill(theme)]) {
        expect(contrastRatio(fill, CARD_SURFACE[theme])).toBeGreaterThanOrEqual(3);
        expect(contrastRatio(fill, inkFor(fill))).toBeGreaterThanOrEqual(4.5);
      }
    },
  );

  it.fails.each(["light", "dark"] as const)(
    "keeps the %s remainder neutral instead of a branch hue",
    (theme) => {
      const remainder = chartBase({ id: -1, is_other: true }, -1, chartPalettes[theme], theme);
      const [r, g, b] = hexToRgb(remainder);
      expect(chartPalettes[theme]).not.toContain(remainder);
      expect(Math.max(r, g, b) - Math.min(r, g, b)).toBeLessThan(40);
    },
  );
});

describe("color families", () => {
  it("starts with the app accent", () => {
    expect(chartPalette[0]).toBe(ACCENT);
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
    const parent = luminance(familyFill(ACCENT, 0, theme));
    const child = luminance(familyFill(ACCENT, 1, theme));
    const grandchild = luminance(familyFill(ACCENT, 2, theme));
    expect(child).toBeGreaterThan(parent);
    expect(grandchild).toBeGreaterThan(child);
  });

  it("stops varying before a family turns white or black", () => {
    const deep = familyFill(ACCENT, 9, "dark");
    expect(contrastRatio(deep, "#FFFFFF")).toBeGreaterThan(1.4);
  });
});

describe("chart fill source", () => {
  const remainder = { id: -1, is_other: true };
  const branch = { id: 7, is_other: false };

  it.each(["light", "dark"] as const)(
    "paints %s hidden space with the neutral and a remainder with the warm slot",
    (theme) => {
      expect(chartBase({ id: -1, is_other: false }, 3, chartPalette, theme)).toBe(
        hiddenFill(theme),
      );
      expect(chartBase(remainder, -1, chartPalette, theme)).toBe(
        chartPalette[chartPalette.length - 1],
      );
    },
  );

  it("paints the server's remainder like a folded one", () => {
    expect(chartBase({ id: 4294967294, is_other: true }, 4, chartPalette, "light")).toBe(
      chartPalette[chartPalette.length - 1],
    );
  });

  it("gives every other node its branch hue, wrapping past the palette", () => {
    expect(chartBase(branch, 2, chartPalette, "dark")).toBe(chartPalette[2]);
    expect(chartBase(branch, chartPalette.length + 1, chartPalette, "dark")).toBe(
      chartPalette[1],
    );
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
