#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const configPath = join(root, "src-tauri", "tauri.conf.json");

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
const epoch = process.env.SOURCE_DATE_EPOCH;
const built = epoch ? new Date(Number(epoch) * 1000) : new Date();

const render = (name, values) => {
  let rendered = readFileSync(join(root, "src-tauri", `${name}.in`), "utf8");
  for (const [token, value] of Object.entries(values)) {
    if (!rendered.includes(token)) {
      throw new Error(`src-tauri/${name}.in is missing ${token}`);
    }
    rendered = rendered.replaceAll(token, value);
  }
  writeFileSync(join(root, "src-tauri", name), rendered);
  console.log(`Wrote src-tauri/${name} (${version}, ${architecture})`);
};

render("linux.desktop", {
  "@VERSION@": version,
  "@ARCH@": architecture,
  "@HOMEPAGE@": homepage,
});
render("linux.metainfo.xml", {
  "@VERSION@": version,
  "@HOMEPAGE@": homepage.replace(/\/$/, ""),
  "@DATE@": built.toISOString().slice(0, 10),
});
