import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { contrastRatio } from "@/charts/colors";

type Tokens = Record<string, string>;

const css = readFileSync("src/styles/app.css", "utf8");

function featureStylesheets(): string[] {
  return readdirSync("src/features", { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .flatMap((entry) =>
      readdirSync(join("src/features", entry.name))
        .filter((name) => name.endsWith(".css"))
        .map((name) => join("src/features", entry.name, name)),
    );
}

/** The two theme blocks are the only `:root` blocks that declare a ground. */
function themeBlocks(): { dark: Tokens; light: Tokens } {
  const found: Tokens[] = [];
  for (const match of css.matchAll(
    /:root(?:\[data-theme="light"\])?\s*\{([^}]*)\}/g,
  )) {
    const tokens: Tokens = {};
    // A declaration may wrap across lines once Prettier reaches the print
    // width, so read declarations rather than lines.
    for (const declaration of (match[1] ?? "").split(";")) {
      const token = declaration.match(/^\s*(--[\w-]+)\s*:\s*([\s\S]+?)\s*$/);
      if (token?.[1] && token[2]) {
        tokens[token[1]] = token[2].replace(/\s+/g, " ").trim();
      }
    }
    if (tokens["--bg"]) found.push(tokens);
  }
  return { dark: found[0] ?? {}, light: found[1] ?? {} };
}

const { dark, light } = themeBlocks();

const themes = { dark, light } as const;

function value(tokens: Tokens, name: string): string {
  const raw = tokens[name] ?? dark[name] ?? "";
  const reference = raw.match(/^var\((--[\w-]+)\)$/);
  return reference?.[1] ? value(tokens, reference[1]) : raw;
}

function ratio(tokens: Tokens, foreground: string, background: string): number {
  return contrastRatio(value(tokens, foreground), value(tokens, background));
}

const required = [
  "--bg",
  "--surface",
  "--surface-raised",
  "--surface-hover",
  "--surface-sunken",
  "--active",
  "--border",
  "--border-strong",
  "--text",
  "--text-soft",
  "--muted",
  "--accent",
  "--accent-ink",
  "--accent-text",
  "--accent-wash",
  "--positive",
  "--negative",
  "--negative-strong",
  "--negative-ink",
  "--negative-soft",
  "--row-hover",
  "--row-expanded",
  "--hover-overlay",
  "--press-overlay",
  "--warning",
  "--warning-mark",
  "--info",
  "--focus",
  "--scrim",
  "--shadow-card",
] as const;

describe("theme palette", () => {
  it("keeps the four brand colours canonical", () => {
    expect(dark["--brand-ink"]).toBe("#0b2149");
    expect(dark["--brand-primary"]).toBe("#007aff");
    expect(dark["--brand-secondary"]).toBe("#ff9500");
    expect(dark["--brand-soft"]).toBe("#c6d6f0");
  });

  it("never uses the warning fill as text", () => {
    for (const file of ["src/styles/app.css", ...featureStylesheets()]) {
      expect(readFileSync(file, "utf8"), file).not.toMatch(
        /(?<![-\w])color:\s*var\(--warning-mark\)/,
      );
    }
  });

  it("never references an undeclared custom property in stylesheets", () => {
    const stylesheets = [
      "src/styles/app.css",
      "src/styles/motion.css",
      "src/styles/reset.css",
      ...featureStylesheets(),
    ];
    const declared = new Set<string>([
      "--inspector-width",
      "--quick-search-max",
      "--row-swatch",
      "--scroll-bottom",
      "--scroll-top",
      "--radix-select-trigger-width",
      "--radix-select-content-available-height",
      "--radix-select-content-transform-origin",
      "--radix-popover-content-transform-origin",
      "--radix-tooltip-content-transform-origin",
    ]);
    for (const file of stylesheets) {
      const content = readFileSync(file, "utf8");
      for (const match of content.matchAll(/(--[a-zA-Z0-9-]+)\s*:/g)) {
        if (match[1]) declared.add(match[1]);
      }
    }
    const missing: string[] = [];
    for (const file of stylesheets) {
      const content = readFileSync(file, "utf8");
      for (const match of content.matchAll(/var\((--[a-zA-Z0-9-]+)/g)) {
        const token = match[1];
        if (token && !declared.has(token)) {
          missing.push(`${file}: ${token}`);
        }
      }
    }
    expect(missing).toEqual([]);
  });

  it("declares every light override in the dark block", () => {
    for (const token of Object.keys(light)) {
      expect(dark[token], token).toBeDefined();
    }
  });

  it.each(["light", "dark"] as const)("defines every %s token", (name) => {
    const tokens = themes[name];
    expect(Object.keys(tokens).length).toBeGreaterThan(20);
    for (const token of required) {
      expect(value(tokens, token), token).not.toBe("");
    }
  });

  it.each(["light", "dark"] as const)(
    "keeps %s text readable on every ground",
    (name) => {
      const tokens = themes[name];
      expect(ratio(tokens, "--text", "--bg")).toBeGreaterThanOrEqual(7);
      expect(ratio(tokens, "--text", "--surface")).toBeGreaterThanOrEqual(7);
      expect(ratio(tokens, "--text-soft", "--bg")).toBeGreaterThanOrEqual(7);
      for (const ground of [
        "--active",
        "--surface-sunken",
        "--surface-hover",
      ] as const) {
        expect(ratio(tokens, "--muted", ground), ground).toBeGreaterThanOrEqual(
          3,
        );
      }
      for (const ground of ["--bg", "--surface"] as const) {
        expect(ratio(tokens, "--muted", ground)).toBeGreaterThanOrEqual(4.5);
        expect(ratio(tokens, "--accent-text", ground)).toBeGreaterThanOrEqual(
          4.5,
        );
      }
    },
  );

  it.each(["light", "dark"] as const)(
    "draws %s control hovers as an overlay on whatever ground they sit on",
    (name) => {
      const tokens = themes[name];
      for (const token of ["--hover-overlay", "--press-overlay"] as const) {
        expect(value(tokens, token)).toMatch(/transparent\)$/);
      }
    },
  );

  it.each(["light", "dark"] as const)(
    "keeps %s action ink and marks visible",
    (name) => {
      const tokens = themes[name];
      expect(ratio(tokens, "--accent-ink", "--accent")).toBeGreaterThanOrEqual(
        4.5,
      );
      expect(
        ratio(tokens, "--negative-ink", "--negative"),
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        ratio(tokens, "--negative-ink", "--negative-strong"),
      ).toBeGreaterThanOrEqual(4.5);
      expect(value(tokens, "--surface-hover")).not.toBe(
        value(tokens, "--surface"),
      );
      expect(ratio(tokens, "--text", "--surface-hover")).toBeGreaterThanOrEqual(
        7,
      );
      expect(ratio(tokens, "--accent", "--bg")).toBeGreaterThanOrEqual(3);
      expect(ratio(tokens, "--focus", "--bg")).toBeGreaterThanOrEqual(3);
      for (const ground of [
        "--surface-sunken",
        "--surface",
        "--surface-raised",
      ] as const) {
        expect(
          ratio(tokens, "--warning-mark", ground),
          ground,
        ).toBeGreaterThanOrEqual(3);
      }
    },
  );

  it.each(["light", "dark"] as const)(
    "keeps %s status text readable",
    (name) => {
      const tokens = themes[name];
      for (const tone of [
        "--positive",
        "--negative",
        "--warning",
        "--info",
      ] as const) {
        for (const ground of ["--surface", "--surface-raised"] as const) {
          expect(
            ratio(tokens, tone, ground),
            `${tone} on ${ground}`,
          ).toBeGreaterThanOrEqual(4.5);
        }
      }
    },
  );
});

describe("runtime marks", () => {
  function hues(prefix: string): Record<string, string> {
    const found: Record<string, string> = {};
    const pattern = new RegExp(
      `(?:^|\\n)${prefix}\\.runtimes-mark\\[data-runtime="(\\w+)"\\]\\s*\\{\\s*--runtime-hue:\\s*(#[0-9a-f]{6});`,
      "g",
    );
    for (const match of css.matchAll(pattern)) {
      if (match[1] && match[2]) found[match[1]] = match[2];
    }
    return found;
  }

  function mixed(hue: string, muted: string): string {
    const channel = (hex: string, index: number) =>
      Number.parseInt(hex.slice(1 + index * 2, 3 + index * 2), 16);
    return `#${[0, 1, 2]
      .map((index) =>
        Math.round(channel(hue, index) * 0.58 + channel(muted, index) * 0.42)
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")}`;
  }

  it.each([
    ["dark", "", dark],
    ["light", ':root\\[data-theme="light"\\] ', light],
  ] as const)(
    "keeps every %s runtime mark visible on its tile",
    (_, prefix, tokens) => {
      const marks = hues(prefix);
      expect(Object.keys(marks).length).toBe(8);
      for (const [runtime, hue] of Object.entries(marks)) {
        const ink = mixed(hue, value(tokens, "--muted"));
        expect(
          contrastRatio(ink, value(tokens, "--surface-sunken")),
          runtime,
        ).toBeGreaterThanOrEqual(3);
      }
    },
  );
});
