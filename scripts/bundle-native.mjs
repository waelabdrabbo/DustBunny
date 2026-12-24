#!/usr/bin/env node
// Builds the native app and packages it with the Tauri bundler, whose
// installers and updater files are the ones installed copies already expect.
// Takes the arguments of `tauri build`.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "crates", "dustbunny-gpui");
const config = JSON.parse(readFileSync(join(app, "tauri.conf.json"), "utf8"));
const args = process.argv.slice(2);
if (args[0] === "build") args.shift();

const env = { ...process.env, TAURI_APP_PATH: app };
if (process.platform === "darwin") {
  env.MACOSX_DEPLOYMENT_TARGET = config.bundle.macOS.minimumSystemVersion;
}

const run = (command, params) => {
  const { status, error } = spawnSync(command, params, {
    cwd: root,
    env,
    stdio: "inherit",
  });
  if (error) throw error;
  if (status !== 0) process.exit(status ?? 1);
};

const at = args.findIndex((arg) => arg === "--target" || arg === "-t");
const target = at < 0 ? null : args[at + 1];
const universal = target === "universal-apple-darwin";
const targets = universal
  ? ["aarch64-apple-darwin", "x86_64-apple-darwin"]
  : [target];
const extension = process.platform === "win32" ? ".exe" : "";
const release = (triple) => join(root, "target", triple ?? "", "release");

run("cargo", [
  "build",
  "--release",
  "--locked",
  "-p",
  "dustbunny-gpui",
  ...targets.flatMap((triple) => (triple ? ["--target", triple] : [])),
]);

const built = targets.map((triple) =>
  join(release(triple), `dustbunny-gpui${extension}`),
);
mkdirSync(release(target), { recursive: true });
const binary = join(release(target), `${config.mainBinaryName}${extension}`);
if (universal) run("lipo", ["-create", ...built, "-output", binary]);
else copyFileSync(built[0], binary);

run(process.execPath, [
  join(root, "node_modules", "@tauri-apps", "cli", "tauri.js"),
  "bundle",
  ...args,
]);
