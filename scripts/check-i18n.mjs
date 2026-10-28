#!/usr/bin/env node
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const dir = join(root, "src/i18n/locales");
const files = readdirSync(dir).filter((file) => file.endsWith(".json")).sort();
if (files.length < 2) {
  console.error("Need at least two locale files.");
  process.exit(1);
}

const flatten = (value, prefix = "", out = new Map()) => {
  if (value && typeof value === "object" && !Array.isArray(value)) {
    for (const [key, child] of Object.entries(value)) {
      flatten(child, prefix ? `${prefix}.${key}` : key, out);
    }
  } else {
    out.set(prefix, String(value));
  }
  return out;
};

const placeholders = (value) =>
  [...value.matchAll(/\{\{\s*([^}]+?)\s*\}\}/g)].map((match) => match[1].trim()).sort().join(",");

const base = flatten(JSON.parse(readFileSync(join(dir, "en.json"), "utf8")));
let failed = false;
for (const file of files) {
  if (file === "en.json") continue;
  const locale = flatten(JSON.parse(readFileSync(join(dir, file), "utf8")));
  for (const [key, value] of base) {
    if (!locale.has(key)) {
      console.error(`${file}: missing key ${key}`);
      failed = true;
    } else if (placeholders(value) !== placeholders(locale.get(key))) {
      console.error(`${file}: placeholder mismatch for ${key}`);
      failed = true;
    }
  }
  for (const key of locale.keys()) {
    if (!base.has(key)) {
      console.error(`${file}: extra key ${key}`);
      failed = true;
    }
  }
}
if (failed) process.exit(1);
console.log(`i18n OK — ${files.length} locales, ${base.size} keys each.`);
