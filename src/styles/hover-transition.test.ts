import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

type Rule = {
  file: string;
  line: number;
  selectors: string[];
  declarations: Map<string, string>;
};

const HOVER = /:hover\b/;

function stylesheets(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return stylesheets(path);
    return entry.name.endsWith(".css") ? [path] : [];
  });
}

/** Statements in a block, keeping separators that sit inside a value. */
function statements(body: string): string[] {
  const out: string[] = [];
  let current = "";
  let quoted: string | null = null;
  let parens = 0;
  for (const char of body) {
    if (quoted) {
      current += char;
      if (char === quoted) quoted = null;
      continue;
    }
    if (char === '"' || char === "'") {
      quoted = char;
      current += char;
      continue;
    }
    if (char === "(") parens += 1;
    if (char === ")") parens -= 1;
    if (char === ";" && parens === 0) {
      out.push(current);
      current = "";
      continue;
    }
    current += char;
  }
  out.push(current);
  return out;
}

function declarations(body: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const statement of statements(body)) {
    const match = statement.match(/^\s*([-\w]+)\s*:\s*([\s\S]+?)\s*$/);
    if (!match?.[1] || !match[2]) continue;
    out.set(match[1].toLowerCase(), match[2].replace(/\s+/g, " "));
  }
  return out;
}

function parse(file: string, source: string, firstLine = 1): Rule[] {
  const out: Rule[] = [];
  let index = 0;
  let line = firstLine;
  let buffer = "";
  while (index < source.length) {
    const char = source[index];
    if (char === "{") {
      const selector = buffer.trim();
      const bodyStart = index + 1;
      let depth = 1;
      let end = bodyStart;
      while (end < source.length && depth > 0) {
        if (source[end] === "{") depth += 1;
        if (source[end] === "}") depth -= 1;
        end += 1;
      }
      const body = source.slice(bodyStart, end - 1);
      if (selector.startsWith("@")) {
        out.push(...parse(file, body, line));
      } else {
        out.push({
          file,
          line,
          selectors: selector.split(",").map((part) => part.trim()),
          declarations: declarations(body),
        });
      }
      line += body.split("\n").length - 1;
      index = end;
      buffer = "";
      continue;
    }
    if (char === "\n") line += 1;
    if (char === ";" || char === "}") buffer = "";
    else buffer += char;
    index += 1;
  }
  return out;
}

const rules = stylesheets("src")
  .map((file) => {
    const source = readFileSync(file, "utf8").replace(
      /\/\*[\s\S]*?\*\//g,
      (comment) => "\n".repeat(comment.split("\n").length - 1),
    );
    return parse(file, source);
  })
  .flat();

/** The selector an element keeps while it is not hovered. */
function resting(selector: string): string {
  return selector
    .replace(/:hover\b/g, "")
    .replace(/:not\([^()]*\)/g, "")
    .replace(/\[[^\]]*\]/g, "")
    .replace(/\.is-[\w-]+/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** The element that repaints: itself, or the last one in a descendant rule. */
function painted(selector: string): string[] {
  const base = resting(selector);
  const last = base.split(/\s*[>+~]\s*|\s+/).pop() ?? base;
  const out = [base];
  let compound = "";
  for (const part of last.match(/[.#]?[\w-]+(?:\([^)]*\))?/g) ?? []) {
    compound += part;
    out.push(compound);
  }
  return out;
}

function transitionsBackground(rule: Rule): boolean {
  const raw = [
    rule.declarations.get("transition"),
    rule.declarations.get("transition-property"),
  ]
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
  return raw.includes("all") || raw.includes("background");
}

function repaintsBackground(rule: Rule): boolean {
  return (
    rule.declarations.has("background") ||
    rule.declarations.has("background-color")
  );
}

const animated = new Set(
  rules
    .filter(
      (rule) =>
        !rule.selectors.some((selector) => HOVER.test(selector)) &&
        transitionsBackground(rule),
    )
    .flatMap((rule) => rule.selectors),
);

function hoverRepaintsWithoutTransition(): string[] {
  const missing: string[] = [];
  for (const rule of rules) {
    if (!repaintsBackground(rule)) continue;
    for (const selector of rule.selectors) {
      if (!HOVER.test(selector)) continue;
      const base = resting(selector);
      const alsoAppliesAtRest = rule.selectors.some(
        (other) => !HOVER.test(other) && resting(other) === base,
      );
      if (alsoAppliesAtRest) continue;
      if (painted(selector).some((candidate) => animated.has(candidate))) {
        continue;
      }
      missing.push(`${rule.file}:${rule.line}  ${selector}`);
    }
  }
  return missing;
}

describe("hover background motion", () => {
  it("gives every hover that repaints a background the fast transition", () => {
    expect(hoverRepaintsWithoutTransition()).toEqual([]);
  });

  it("animates the rows whose highlight follows the pointer", () => {
    for (const selector of [".search-result", ".select-item", ".menu-item"]) {
      expect(animated.has(selector), selector).toBe(true);
    }
  });
});
