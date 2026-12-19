#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const configPath = join(root, "src-tauri", "tauri.conf.json");
const templatePath = join(root, "src-tauri", "linux.desktop.in");
const outputPath = join(root, "src-tauri", "linux.desktop");

const architectures = {
  x64: "x86_64",
  arm64: "aarch64",
  ia32: "i386",
  arm: "armhf",
};

const normalizeArchitecture = (architecture) => {
  const value = architecture.toLowerCase();
  if (value === "amd64" || value === "x86_64") return "x86_64";
  if (value === "arm64" || value === "aarch64") return "aarch64";
  if (
    value === "x86" ||
    value === "i386" ||
    value === "i586" ||
    value === "i686"
  )
    return "i386";
  if (value === "armhf" || value.startsWith("armv7")) return "armhf";
  return architectures[architecture];
};

const config = JSON.parse(readFileSync(configPath, "utf8"));
const version = config.version;
const homepage = config.bundle?.homepage;

if (typeof version !== "string" || version.trim() === "") {
  throw new Error("src-tauri/tauri.conf.json is missing a version");
}
if (typeof homepage !== "string" || homepage.trim() === "") {
  throw new Error("src-tauri/tauri.conf.json is missing bundle.homepage");
}

const architecture =
  normalizeArchitecture(process.env.TAURI_ENV_ARCH || "") ??
  normalizeArchitecture(process.arch) ??
  process.arch;
const template = readFileSync(templatePath, "utf8");

for (const token of ["@VERSION@", "@ARCH@", "@HOMEPAGE@"]) {
  if (!template.includes(token)) {
    throw new Error(`src-tauri/linux.desktop.in is missing ${token}`);
  }
}

const rendered = template
  .replaceAll("@VERSION@", version)
  .replaceAll("@ARCH@", architecture)
  .replaceAll("@HOMEPAGE@", homepage);

writeFileSync(outputPath, rendered);
console.log(`Wrote src-tauri/linux.desktop (${version}, ${architecture})`);
