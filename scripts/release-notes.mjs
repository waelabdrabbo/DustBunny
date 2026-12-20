#!/usr/bin/env node
import { readFileSync } from "node:fs";

const items = [];
for (const raw of readFileSync(0, "utf8").split(/\r?\n/)) {
  const line = raw.trim();
  if (/^## New Contributors/.test(line)) break;
  if (/^\*\*Full Changelog\*\*/.test(line)) break;
  const item = line.match(/^[*-]\s+(.*)$/);
  if (!item) continue;
  const text = item[1]
    .replace(/\s+by @\S+ in https?:\/\/\S+$/, "")
    .replace(/^fix(\([^)]*\))?!?:\s+(?!fix)/i, "fix ")
    .replace(/^[a-z]+(\([^)]*\))?!?:\s+/, "")
    .trim();
  if (text) items.push(`• ${text[0].toUpperCase()}${text.slice(1)}`);
}
process.stdout.write(items.join("\n"));
