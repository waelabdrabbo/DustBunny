#!/usr/bin/env node
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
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

const PLURAL_SUFFIX = /_(zero|one|two|few|many|other)$/;
const COUNT_PLACEHOLDERS = new Set(["count", "formatted"]);

const placeholderList = (value) =>
  [...value.matchAll(/\{\{\s*([^}]+?)\s*\}\}/g)]
    .map((match) => match[1].trim())
    .sort();

const placeholders = (value) => placeholderList(value).join(",");

const pluralCategories = (localeCode) =>
  new Intl.PluralRules(localeCode).resolvedOptions().pluralCategories;

const base = flatten(JSON.parse(readFileSync(join(dir, "en.json"), "utf8")));
const basePlain = new Map();
const pluralBases = new Map();
for (const [key, value] of base) {
  const match = key.match(PLURAL_SUFFIX);
  if (match) {
    const stem = key.slice(0, -match[0].length);
    if (!pluralBases.has(stem)) pluralBases.set(stem, new Map());
    pluralBases.get(stem).set(match[1], value);
  } else {
    basePlain.set(key, value);
  }
}

let failed = false;
const enCategories = pluralCategories("en");
for (const [stem, forms] of pluralBases) {
  for (const cat of enCategories) {
    if (!forms.has(cat)) {
      console.error(`en.json: missing plural form ${stem}_${cat}`);
      failed = true;
    }
  }
}

for (const file of files) {
  if (file === "en.json") continue;
  const localeCode = file.replace(/\.json$/, "");
  const locale = flatten(JSON.parse(readFileSync(join(dir, file), "utf8")));
  const expectedKeys = new Set(basePlain.keys());

  for (const [key, value] of basePlain) {
    if (!locale.has(key)) {
      console.error(`${file}: missing key ${key}`);
      failed = true;
    } else if (placeholders(value) !== placeholders(locale.get(key))) {
      console.error(`${file}: placeholder mismatch for ${key}`);
      failed = true;
    }
  }

  const categories = pluralCategories(localeCode);
  for (const [stem, enForms] of pluralBases) {
    const refPlaceholders = new Set(
      placeholderList(enForms.get("other") ?? ""),
    );
    const requiredPlaceholders = [...refPlaceholders].filter(
      (name) => !COUNT_PLACEHOLDERS.has(name),
    );
    for (const cat of categories) {
      const key = `${stem}_${cat}`;
      expectedKeys.add(key);
      if (!locale.has(key)) {
        console.error(`${file}: missing plural form ${key}`);
        failed = true;
        continue;
      }
      const actual = new Set(placeholderList(locale.get(key)));
      for (const name of actual) {
        if (!refPlaceholders.has(name)) {
          console.error(
            `${file}: unexpected placeholder {{${name}}} in ${key}`,
          );
          failed = true;
        }
      }
      for (const name of requiredPlaceholders) {
        if (!actual.has(name)) {
          console.error(`${file}: missing placeholder {{${name}}} in ${key}`);
          failed = true;
        }
      }
    }
  }

  for (const key of locale.keys()) {
    if (!expectedKeys.has(key)) {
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
  [/\bcentre\b/, 'use American spelling ("center")'],
  [/\bbackend\b/, "no developer vocabulary"],
  [/\bin this build\b/, "no developer vocabulary"],
  [/\bnetwork callers\b/, "no developer vocabulary"],
  [/\bguesswork\b/, "no freeware vocabulary"],
  [/\bsafety net\b/, "no freeware vocabulary"],
  [/^\s|\s$/, "no leading or trailing whitespace"],
  [/ {2,}/, "no doubled spaces"],
  [/^\s*$/, "no empty strings"],
];

// Arabic copy standard: MSA, one term per concept, Arabic punctuation.
const arabicIdenticalAllowed = new Set([
  "app.name",
  "runtimes.runtime.ollama",
  "runtimes.runtime.lm_studio",
  "runtimes.runtime.hugging_face",
  "runtimes.runtime.comfy_ui",
  "runtimes.runtime.docker",
  "runtimes.runtime.podman",
  "runtimes.runtime.xcode",
  "runtimes.kind.derived_data",
]);
const sharedRules = [
  [/\.\.\./, "use an ellipsis character (…) instead of three dots"],
  [/!/, "no exclamation marks"],
  [/^\s|\s$/, "no leading or trailing whitespace"],
  [/ {2,}/, "no doubled spaces"],
  [/^\s*$/, "no empty strings"],
];
const arabicRules = [
  [/,/, 'use the Arabic comma (،) instead of ","'],
  [/[٠-٩]/, "use Western digits (0-9) consistently"],
  ...sharedRules,
];
const arabicForbidden = [
  "سلة التنظيف",
  "سلة المحذوفات",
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
  "هذا الكمبيوتر",
  "المجلدات المزارة",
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

// A literal t("…") in the source must resolve, or the UI renders the raw key.
// Plural keys resolve through their suffixed forms instead of the stem.
const codeKeys = new Map();
const visitSource = (folder) => {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "locales") visitSource(path);
      continue;
    }
    if (!entry.name.endsWith(".ts") && !entry.name.endsWith(".tsx")) continue;
    if (entry.name.includes(".test.")) continue;
    const text = readFileSync(path, "utf8");
    for (const match of text.matchAll(/\bt\(\s*"([^"$`]+)"/g)) {
      codeKeys.set(match[1], path);
    }
    for (const match of text.matchAll(/\bt\(\s*'([^'$`]+)'/g)) {
      codeKeys.set(match[1], path);
    }
  }
};
visitSource(join(root, "src"));
for (const [key, path] of codeKeys) {
  if (basePlain.has(key) || pluralBases.has(key)) continue;
  console.error(`${path.replace(root, "")}: t("${key}") has no en.json entry`);
  failed = true;
}

if (failed) process.exit(1);
console.log(
  `i18n OK — ${files.length} locales, ${basePlain.size} keys + ${pluralBases.size} plural groups, ${codeKeys.size} keys used in code.`,
);
