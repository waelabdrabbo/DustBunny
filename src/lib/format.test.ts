import { describe, expect, it } from "vitest";
import {
  dirForLocale,
  formatBytes,
  formatDuration,
  formatPercent,
  percentOf,
  shortName,
} from "./format";

const plain = (value: string) => value.replace(/[\u2066\u2069]/g, "");

describe("format", () => {
  it("formats byte sizes at useful precisions", () => {
    expect(plain(formatBytes(0, "en"))).toBe("0 B");
    expect(plain(formatBytes(1024, "en"))).toBe("1 KB");
    expect(plain(formatBytes(1024 * 1024 * 2.5, "en"))).toBe("2.5 MB");
    expect(plain(formatBytes(1024 ** 3 * 804, "en"))).toContain("GB");
  });

  it("formats percentages with Intl", () => {
    expect(plain(formatPercent(0.873, "en"))).toBe("87.3%");
    expect(plain(formatPercent(1, "en"))).toBe("100%");
    expect(plain(formatPercent(0.5, "ar"))).toContain("50");
  });

  it("detects RTL locales", () => {
    expect(dirForLocale("ar")).toBe("rtl");
    expect(dirForLocale("he-IL")).toBe("rtl");
    expect(dirForLocale("fa")).toBe("rtl");
    expect(dirForLocale("ur-PK")).toBe("rtl");
    expect(dirForLocale("fr")).toBe("ltr");
  });

  it("shortens absolute paths without losing the basename", () => {
    expect(shortName("/Users/me/Documents/report.pdf")).toBe("report.pdf");
    expect(shortName("C:\\Users\\me\\report.pdf")).toBe("report.pdf");
    expect(shortName("plain")).toBe("plain");
  });

  it("clamps fractions and formats durations", () => {
    expect(percentOf(50, 100)).toBe(0.5);
    expect(percentOf(50, 0)).toBe(0);
    expect(plain(formatDuration(62_000))).toBe("1m 02s");
    expect(plain(formatDuration(1_500))).toBe("1.5 s");
  });
});
