#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { readSession, repoRoot, socketPath } from "./lib/paths.mjs";

const native = process.argv.includes("--native");
const phaseArg = process.argv.find((arg) => arg.startsWith("--phase="));
const phase = phaseArg ? phaseArg.split("=")[1] : "99";
const suites = native
  ? "shell,interactions,a11y,density,native,rtl"
  : "shell,interactions,a11y,density,rtl";

function run(script, args) {
  const result = spawnSync(process.execPath, [script, ...args], {
    cwd: repoRoot,
    stdio: "inherit",
    env: process.env,
  });
  if (result.status !== 0) process.exitCode = result.status ?? 1;
  return result.status ?? 1;
}

const session = readSession();
if (!session) {
  const boot = spawnSync(process.execPath, ["scripts/ui/boot.mjs"], {
    cwd: repoRoot,
    stdio: "inherit",
    env: process.env,
  });
  if (boot.status !== 0) process.exit(boot.status ?? 1);
}

if (process.env.DUSTBUNNY_E2E_SOCKET == null && session) {
  process.env.DUSTBUNNY_E2E_SOCKET = session.socket;
} else if (process.env.DUSTBUNNY_E2E_SOCKET == null) {
  process.env.DUSTBUNNY_E2E_SOCKET = socketPath();
}

run("scripts/ui/probe/cli.mjs", ["probe", "--suite", suites, "--phase", phase]);
run("scripts/ui/probe/cli.mjs", ["report", "--phase", phase]);
