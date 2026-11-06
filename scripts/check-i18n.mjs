#!/usr/bin/env node
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const dir = join(root, "src/i18n/locales");
const files = readdirSync(dir)
  .filter((file) => file.endsWith(".json"))
  .sort();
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
  [...value.matchAll(/\{\{\s*([^}]+?)\s*\}\}/g)]
    .map((match) => match[1].trim())
    .sort()
    .join(",");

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

// Product voice and terminology, so the standard survives the next edit.
// English is the source of truth: no freeware metaphors and no platform leaks
// in copy that every platform renders.
const englishRules = [
  [/\.\.\./, "use an ellipsis character (…) instead of three dots"],
  [/!/, "no exclamation marks"],
  [
    /\bthis Mac\b/,
    'say "this computer" — only macOS-specific advice may name macOS',
  ],
  [/\bbackend\b/, "no developer vocabulary"],
  [/\bin this build\b/, "no developer vocabulary"],
  [/\bguesswork\b/, "no freeware vocabulary"],
  [/\bsafety net\b/, "no freeware vocabulary"],
  [/^\s|\s$/, "no leading or trailing whitespace"],
  [/ {2,}/, "no doubled spaces"],
  [/^\s*$/, "no empty strings"],
];

// Arabic copy standard: MSA, one term per concept, Arabic punctuation.
const arabicIdenticalAllowed = new Set(["app.name", "cleanup.confirmWord"]);
const sharedRules = [
  [/\.\.\./, "use an ellipsis character (…) instead of three dots"],
  [/!/, "no exclamation marks"],
  [/^\s|\s$/, "no leading or trailing whitespace"],
  [/ {2,}/, "no doubled spaces"],
  [/^\s*$/, "no empty strings"],
];
const arabicRules = [
  [/,/, 'use the Arabic comma (،) instead of ","'],
  ...sharedRules,
];
const arabicForbidden = [
  "سلة التنظيف",
  "وحدات تحميل متجاوزة",
  "صلاحية مرفوضة",
  "قياسات استخدام",
  "Dust Index",
  "ذاكرات التطبيقات المؤقتة",
  "ذاكرات التخزين المؤقت",
  "قابلة للاستعادة",
  "آخر مسح",
  "عمليات مسح",
  "قبل مسحك",
  "استرجعت",
  "لا يغادر شيء",
];

const runRules = (file, values, rules, forbidden = []) => {
  for (const [key, value] of values) {
    for (const [pattern, message] of rules) {
      if (pattern.test(value)) {
        console.error(`${file}: ${key}: ${message}`);
        failed = true;
      }
    }
    for (const phrase of forbidden) {
      if (value.includes(phrase)) {
        console.error(
          `${file}: ${key}: "${phrase}" is reserved for another concept`,
        );
        failed = true;
      }
    }
  }
};

runRules(
  "en.json",
  flatten(JSON.parse(readFileSync(join(dir, "en.json"), "utf8"))),
  englishRules,
);

for (const file of files) {
  if (file === "en.json") continue;
  const values = flatten(JSON.parse(readFileSync(join(dir, file), "utf8")));
  const isArabic = file === "ar.json";
  runRules(
    file,
    values,
    isArabic ? arabicRules : sharedRules,
    isArabic ? arabicForbidden : [],
  );
  if (isArabic) {
    for (const [key, value] of values) {
      if (value === base.get(key) && !arabicIdenticalAllowed.has(key)) {
        console.error(`${file}: ${key}: untranslated value`);
        failed = true;
      }
    }
  }
}

if (failed) process.exit(1);
console.log(`i18n OK — ${files.length} locales, ${base.size} keys each.`);
