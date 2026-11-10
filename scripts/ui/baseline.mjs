#!/usr/bin/env node
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import {
  baselineRoot,
  latestRoot,
  repoRoot,
  resultsRoot,
} from "./lib/paths.mjs";

function run(script, args = []) {
  const result = spawnSync(process.execPath, [script, ...args], {
    cwd: repoRoot,
    stdio: "inherit",
    env: process.env,
  });
  if (result.status !== 0) process.exitCode = result.status ?? 1;
}

run("scripts/ui/fixture.mjs");
run("scripts/ui/seed.mjs");
run("scripts/ui/boot.mjs");
run("scripts/ui/probe/cli.mjs", [
  "probe",
  "--suite",
  "shell,interactions,a11y,density",
  "--soft",
]);
run("scripts/ui/probe/cli.mjs", ["report", "--soft"]);

rmSync(baselineRoot, { recursive: true, force: true });
mkdirSync(baselineRoot, { recursive: true });
cpSync(latestRoot, join(baselineRoot, "latest"), { recursive: true });
cpSync(join(resultsRoot, "report.md"), join(baselineRoot, "report.md"));
cpSync(join(resultsRoot, "report.json"), join(baselineRoot, "report.json"));

process.stdout.write(
  `\nbaseline captured in ${baselineRoot}\nreview: ${join(baselineRoot, "report.md")}\n`,
);
