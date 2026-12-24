#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "crates", "dustbunny-gpui");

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

const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));
const { version } = readJson(join(root, "package.json"));
const homepage = readJson(join(app, "tauri.conf.json")).bundle?.homepage;

if (typeof version !== "string" || version.trim() === "") {
  throw new Error("package.json is missing a version");
}
if (typeof homepage !== "string" || homepage.trim() === "") {
  throw new Error("tauri.conf.json is missing bundle.homepage");
}

const architecture =
  normalizeArchitecture(process.env.TAURI_ENV_ARCH || "") ??
  normalizeArchitecture(process.arch) ??
  process.arch;
const epoch = process.env.SOURCE_DATE_EPOCH;
const built = epoch ? new Date(Number(epoch) * 1000) : new Date();

const render = (name, values) => {
  let rendered = readFileSync(join(app, `${name}.in`), "utf8");
  for (const [token, value] of Object.entries(values)) {
    if (!rendered.includes(token)) {
      throw new Error(`${name}.in is missing ${token}`);
    }
    rendered = rendered.replaceAll(token, value);
  }
  writeFileSync(join(app, name), rendered);
  console.log(`Wrote ${name} (${version}, ${architecture})`);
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
