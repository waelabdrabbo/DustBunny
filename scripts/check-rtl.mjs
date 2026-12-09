#!/usr/bin/env node
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const cssFiles = [
  ...readdirSync(join(root, "src/styles"))
    .filter((name) => name.endsWith(".css"))
    .map((name) => join(root, "src/styles", name)),
  ...readdirSync(join(root, "src/features"), { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .flatMap((entry) =>
      readdirSync(join(root, "src/features", entry.name))
        .filter((name) => name.endsWith(".css"))
        .map((name) => join(root, "src/features", entry.name, name)),
    ),
];
const physical = [
  /(^|[^-\w])(margin|padding|border)-(left|right)\b/,
  /(^|[^-\w])(left|right)\s*:/,
  /text-align\s*:\s*(left|right)\b/,
  /\b(ml|mr|pl|pr|left|right|inset-l|inset-r)-/,
];
let failed = false;

function report(file, line, message) {
  console.error(`${relative(root, file)}:${line}: ${message}`);
  failed = true;
}

/** Split a shorthand value on whitespace that is not inside parentheses. */
function splitValues(value) {
  const parts = [];
  let depth = 0;
  let current = "";
  for (const character of value.trim()) {
    if (character === "(") depth += 1;
    if (character === ")") depth -= 1;
    if (/\s/.test(character) && depth === 0) {
      if (current) parts.push(current);
      current = "";
    } else {
      current += character;
    }
  }
  if (current) parts.push(current);
  return parts;
}

for (const file of cssFiles) {
  const css = readFileSync(file, "utf8");
  css.split("\n").forEach((line, index) => {
    if (line.includes("/*") || line.trim().startsWith("*")) return;
    // Canvas pointer coordinates and tooltip placement are physical by design.
    for (const pattern of physical) {
      if (pattern.test(line)) {
        report(file, index + 1, `physical direction property ${line.trim()}`);
      }
    }
  });

  // A four-value margin/padding shorthand is physical: its inline pair only
  // mirrors by accident when the two values are equal.
  const cleaned = css.replace(/\/\*[\s\S]*?\*\//g, (comment) =>
    comment.replace(/[^\n]/g, " "),
  );
  const declarations = /(?:^|[;{]\s*)(margin|padding)\s*:\s*([^;{}]+);/g;
  for (const match of cleaned.matchAll(declarations)) {
    const values = splitValues(match[2]);
    if (values.length !== 4 || values[1] === values[3]) continue;
    const line = cleaned.slice(0, match.index).split("\n").length;
    report(file, line, `asymmetric ${match[1]} shorthand ${match[0].trim()}`);
  }
}

if (failed) process.exit(1);
console.log("RTL stylesheet check OK.");
