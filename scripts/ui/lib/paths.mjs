import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { existsSync, readFileSync } from "node:fs";

export const repoRoot = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../..",
);
export const sessionPath = join(repoRoot, ".ui-session.json");
export const resultsRoot = join(repoRoot, "test-results", "ui");
export const latestRoot = join(resultsRoot, "latest");
export const baselineRoot = join(resultsRoot, "baseline");
export const fixtureDir = "/tmp/dustbunny-ui/fixture";
export const dataDir = "/tmp/dustbunny-ui/data";

export function defaultSocket() {
  const uid = typeof process.getuid === "function" ? process.getuid() : "user";
  return `/tmp/dustbunny-pw-${uid}.sock`;
}

export function socketPath() {
  return process.env.DUSTBUNNY_E2E_SOCKET || defaultSocket();
}

export function readSession() {
  if (!existsSync(sessionPath)) return null;
  try {
    return JSON.parse(readFileSync(sessionPath, "utf8"));
  } catch {
    return null;
  }
}

export function readSeed() {
  const path = join(resultsRoot, "seed.json");
  if (!existsSync(path)) return null;
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return null;
  }
}
