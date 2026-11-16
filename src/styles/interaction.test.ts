import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync("src/styles/app.css", "utf8");

describe("button skin", () => {
  it("guards every variant hover against disabled controls", () => {
    const rules = [...css.matchAll(/\.button\.[a-z-]+:hover([^{]*)\{/g)];

    expect(rules.length).toBeGreaterThanOrEqual(5);
    for (const [rule, tail] of rules) {
      expect(tail, rule).toContain(":not(:disabled)");
    }
  });
});
