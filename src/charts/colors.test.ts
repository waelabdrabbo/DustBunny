import { describe, expect, it } from "vitest";
import { blendOver, brighten, chartPalettes, contrastRatio, hexToRgb, inkFor } from "./colors";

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

describe("chart palette", () => {
  it("keeps at most four chromatic hues in either theme", () => {
    for (const theme of ["light", "dark"] as const) {
      const chromatic = chartPalettes[theme].filter((hex) => {
        const [r, g, b] = hexToRgb(hex);
        return Math.max(r, g, b) - Math.min(r, g, b) > 30;
      });
      expect(chromatic.length).toBeLessThanOrEqual(4);
    }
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
