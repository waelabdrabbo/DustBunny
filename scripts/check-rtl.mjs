#!/usr/bin/env node
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const cssFiles = [
  join(root, "src/styles/app.css"),
  join(root, "src/styles/motion.css"),
];
const physical = [
  /(^|[^-\w])(margin|padding|border)-(left|right)\b/,
  /(^|[^-\w])(left|right)\s*:/,
  /text-align\s*:\s*(left|right)\b/,
  /\b(ml|mr|pl|pr|left|right|inset-l|inset-r)-/,
];
let failed = false;
for (const file of cssFiles) {
  const lines = readFileSync(file, "utf8").split("\n");
  lines.forEach((line, index) => {
    if (line.includes("/*") || line.trim().startsWith("*")) return;
    // Canvas pointer coordinates and tooltip placement are physical by design.
    for (const pattern of physical) {
      if (pattern.test(line)) {
        console.error(
          `${relative(root, file)}:${index + 1}: physical direction property ${line.trim()}`,
        );
        failed = true;
      }
    }
  });
}
if (failed) process.exit(1);
console.log("RTL stylesheet check OK.");
