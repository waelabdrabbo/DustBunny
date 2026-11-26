import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const appCss = readFileSync("src/styles/app.css", "utf8");
const debloatCss = readFileSync("src/features/debloat/debloat.css", "utf8");
const homeCss = readFileSync("src/features/home/home.css", "utf8");
const connectionsCss = readFileSync(
  "src/features/connections/connections.css",
  "utf8",
);
const allCss = [appCss, debloatCss, homeCss, connectionsCss].join("\n");

describe("button skin", () => {
  it("guards every variant hover against disabled controls", () => {
    const rules = [...appCss.matchAll(/\.button\.[a-z-]+:hover([^{]*)\{/g)];

    expect(rules.length).toBeGreaterThanOrEqual(5);
    for (const [rule, tail] of rules) {
      expect(tail, rule).toContain(":not(:disabled)");
    }
  });

  it("guards icon-button, segmented, select, switch, and debloat control hovers against disabled", () => {
    const guarded = [
      ...appCss.matchAll(
        /\.(?:icon-button(?:\.[a-z-]+)*|segmented button|select-trigger|switch(?:\[data-state="checked"\])?):hover([^{]*)\{/g,
      ),
      ...debloatCss.matchAll(
        /\.(?:debloat-preset|debloat-posture-item):hover([^{]*)\{/g,
      ),
    ];

    expect(guarded.length).toBeGreaterThanOrEqual(8);
    for (const [rule, tail] of guarded) {
      expect(tail, rule).toContain(":not(:disabled)");
    }
  });

  it("keeps desktop pointer conventions and no text-button underlines", () => {
    expect(allCss).not.toMatch(/cursor:\s*pointer/);
    expect(appCss).not.toMatch(
      /\.text-button[^{]*\{[^}]*text-decoration:\s*underline/,
    );
  });

  it("keeps chart-hint dismiss button clickable", () => {
    expect(appCss).toMatch(
      /\.chart-hint\s+button\s*\{[^}]*pointer-events:\s*auto/,
    );
  });

  it("keeps the scan overlay between the pointer and the chart", () => {
    expect(appCss).toMatch(
      /\.chart-scan-overlay\s*\{[^}]*pointer-events:\s*auto/,
    );
  });
});
