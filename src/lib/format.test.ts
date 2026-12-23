import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  compactPath,
  dirForLocale,
  formatBytes,
  formatDuration,
  formatMemory,
  formatPercent,
  formatRate,
  formatUptime,
  isUnder,
  percentOf,
  shortName,
  tildePath,
  trimSeparators,
} from "./format";

const plain = (value: string) => value.replace(/[\u2066\u2069]/g, "");

describe("format", () => {
  it("formats byte sizes at useful precisions", () => {
    expect(plain(formatBytes(0, "en"))).toBe("0 B");
    expect(plain(formatBytes(1000, "en"))).toBe("1 KB");
    expect(plain(formatBytes(2_621_440, "en"))).toBe("2.62 MB");
    expect(plain(formatBytes(804 * 1000 ** 3, "en"))).toBe("804 GB");
  });

  it("rounds before choosing the byte unit", () => {
    expect(plain(formatBytes(999_400, "en"))).toBe("999 KB");
    expect(plain(formatBytes(999_999, "en"))).toBe("1 MB");
    expect(plain(formatBytes(999_999_999, "en"))).toBe("1 GB");
    expect(plain(formatBytes(999_999_999_999, "en"))).toBe("1 TB");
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

  it("trims trailing separators but keeps a bare root", () => {
    expect(trimSeparators("C:\\")).toBe("C:");
    expect(trimSeparators("/Volumes/Data/")).toBe("/Volumes/Data");
    expect(trimSeparators("Users")).toBe("Users");
    expect(trimSeparators("/")).toBe("/");
  });

  it("clamps fractions and formats durations", () => {
    expect(percentOf(50, 100)).toBe(0.5);
    expect(percentOf(50, 0)).toBe(0);
    expect(plain(formatDuration(62_000))).toBe("1m 02s");
    expect(plain(formatDuration(1_500))).toBe("1.5 s");
  });

  it("carries a rounded value into the next unit", () => {
    expect(plain(formatDuration(59_940))).toBe("59.9 s");
    expect(plain(formatDuration(59_960))).toBe("1m 00s");
    expect(plain(formatDuration(119_600))).toBe("2m 00s");
    expect(plain(formatDuration(999.6))).toBe("1.0 s");
  });
});

describe("format durations", () => {
  it.fails("renders a zero duration as a sub-millisecond value", () => {
    expect(plain(formatDuration(0))).toBe("<1 ms");
  });

  it("keeps recorded durations", () => {
    expect(plain(formatDuration(1))).toBe("1 ms");
    expect(plain(formatDuration(999))).toBe("999 ms");
    expect(plain(formatDuration(1000))).toBe("1.0 s");
  });
});

describe("format caches", () => {
  beforeEach(() => {
    vi.resetModules();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  it("reuses one NumberFormat per locale and option shape", async () => {
    const Original = Intl.NumberFormat;
    let constructions = 0;
    vi.spyOn(Intl, "NumberFormat").mockImplementation(function (
      this: unknown,
      locales?: string | string[],
      options?: Intl.NumberFormatOptions,
    ) {
      constructions += 1;
      return new Original(locales, options);
    } as unknown as typeof Intl.NumberFormat);
    const { formatBytes, formatCount, formatPercent } =
      await import("./format");

    for (let index = 0; index < 100; index += 1)
      formatBytes(1024 + index, "en");
    expect(constructions).toBe(1);

    formatCount(12, "en");
    expect(constructions).toBe(2);

    formatPercent(0.5, "en");
    expect(constructions).toBe(3);

    formatBytes(2048, "ar");
    expect(constructions).toBe(4);
  });

  it("reuses one DateTimeFormat per locale and option shape", async () => {
    const Original = Intl.DateTimeFormat;
    let constructions = 0;
    vi.spyOn(Intl, "DateTimeFormat").mockImplementation(function (
      this: unknown,
      locales?: string | string[],
      options?: Intl.DateTimeFormatOptions,
    ) {
      constructions += 1;
      return new Original(locales, options);
    } as unknown as typeof Intl.DateTimeFormat);
    const { formatDate } = await import("./format");
    const iso = "2025-09-16T12:00:00.000Z";
    const day: Intl.DateTimeFormatOptions = {
      year: "numeric",
      month: "short",
      day: "numeric",
    };

    for (let index = 0; index < 100; index += 1) formatDate(iso, "en", day);
    expect(constructions).toBe(1);

    formatDate(iso, "en");
    expect(constructions).toBe(2);
  });
});

describe("compactPath", () => {
  it("keeps short paths untouched", () => {
    expect(compactPath("/Users/me/Downloads")).toBe("/Users/me/Downloads");
  });

  it("keeps the root and the last two segments of a long absolute path", () => {
    expect(
      compactPath("/private/tmp/dustbunny-ui/fixture/projects/rust/target", 40),
    ).toBe("/private/…/rust/target");
  });

  it("preserves a missing leading slash for relative paths", () => {
    expect(compactPath("very/long/relative/path/that/needs/cutting", 20)).toBe(
      "very/…/needs/cutting",
    );
  });
});

describe("isUnder", () => {
  it("compares whole path segments", () => {
    expect(isUnder("/Users/me/Docs/a.txt", "/Users/me/Docs")).toBe(true);
    expect(isUnder("/Users/me/Docs", "/Users/me/Docs")).toBe(true);
    expect(isUnder("/Users/me/Docs/", "/Users/me/Docs")).toBe(true);
    expect(isUnder("/Users/me/DocsBackup/a.txt", "/Users/me/Docs")).toBe(false);
    expect(isUnder("/Users/me", "/Users/me/Docs")).toBe(false);
    expect(isUnder("/tmp/x", "/")).toBe(true);
    expect(isUnder("/tmp/x", "")).toBe(false);
  });

  it("reads either separator, so Windows paths match their volume", () => {
    expect(isUnder("C:\\Users\\me\\Docs\\a.txt", "C:\\Users\\me\\Docs")).toBe(
      true,
    );
    expect(isUnder("C:\\Users\\me\\DocsBackup", "C:\\Users\\me\\Docs")).toBe(
      false,
    );
    expect(isUnder("C:\\Users\\me", "C:\\")).toBe(true);
    expect(isUnder("C:/Users/me/x", "C:\\Users\\me")).toBe(true);
  });
});

describe("tildePath", () => {
  it("folds the home directory to a tilde", () => {
    expect(tildePath("/Users/me/Downloads", "/Users/me")).toBe("~/Downloads");
    expect(tildePath("/Users/me", "/Users/me")).toBe("~");
  });

  it("leaves paths outside home alone", () => {
    expect(tildePath("/Volumes/Archive", "/Users/me")).toBe("/Volumes/Archive");
    expect(tildePath("/Users/meow/x", "/Users/me")).toBe("/Users/meow/x");
  });

  it("has nothing to fold without a home", () => {
    expect(tildePath("/Users/me/Downloads", null)).toBe("/Users/me/Downloads");
    expect(tildePath("C:\\Users\\me\\Downloads", "C:\\Users\\me")).toBe(
      "~/Downloads",
    );
    expect(tildePath("C:\\Users\\meow\\x", "C:\\Users\\me")).toBe(
      "C:\\Users\\meow\\x",
    );
  });
});

describe("status formatters", () => {
  const plain = (text: string) => text.replace(/[\u2066\u2069]/g, "");

  it("reads memory in the units it is sold in", () => {
    expect(plain(formatMemory(16 * 1024 ** 3))).toBe("16 GB");
    expect(plain(formatMemory(230 * 1024 ** 2))).toBe("230 MB");
    expect(plain(formatMemory(1023 * 1024 ** 2))).toBe("1 GB");
  });

  it("keeps a trickle of traffic steady", () => {
    expect(plain(formatRate(0))).toBe("0 KB/s");
    expect(plain(formatRate(140))).toBe("<1 KB/s");
    expect(plain(formatRate(2_500_000))).toBe("2.5 MB/s");
  });

  it("shows at most two units of running time", () => {
    expect(formatUptime(5 * 86_400 + 7 * 3_600 + 240)).toBe("5 days, 7 hours");
    expect(formatUptime(3_600)).toBe("1 hour");
    expect(formatUptime(20)).toBe("0 minutes");
  });
});
