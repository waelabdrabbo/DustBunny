#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { dataDir, fixtureDir, repoRoot, resultsRoot } from "./lib/paths.mjs";

const env = {
  ...process.env,
  CARGO_HOME: process.env.CARGO_HOME || join(repoRoot, ".cargo-home"),
  PATH: `${join(homedir(), ".cargo", "bin")}:${process.env.PATH || ""}`,
  DUSTBUNNY_DATA_DIR: dataDir,
};

const binary = join(repoRoot, "target/debug/dustbunny-cli");

function run(args) {
  process.stderr.write(`$ dustbunny-cli ${args.join(" ")}\n`);
  execFileSync(binary, args, { cwd: repoRoot, env, stdio: ["ignore", "inherit", "inherit"] });
}

if (!existsSync(binary)) {
  process.stderr.write("building dustbunny-cli...\n");
  execFileSync("cargo", ["build", "-p", "dustbunny-cli"], {
    cwd: repoRoot,
    env,
    stdio: ["ignore", "inherit", "inherit"],
  });
}

if (!existsSync(fixtureDir)) {
  throw new Error(`fixture missing at ${fixtureDir}; run pnpm ui:fixture first`);
}

rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });

// The last run differs from the one before it, so the scan page's history pane
// has a comparison with folders, files, and types to render.
const comparisonFile = join(fixtureDir, "media/clip.mp4");
rmSync(comparisonFile, { force: true });

for (let index = 0; index < 20; index += 1) {
  if (index === 19) {
    writeFileSync(comparisonFile, Buffer.alloc(2 * 1024 * 1024, 101));
  }
  run(["scan", fixtureDir, "--no-progress"]);
}
run(["index", "build", fixtureDir, "--no-progress"]);

const scansDir = join(dataDir, "scans");
const scans = existsSync(scansDir)
  ? readdirSync(scansDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => {
        const metaPath = join(scansDir, entry.name, "meta.json");
        if (!existsSync(metaPath)) return null;
        try {
          const meta = JSON.parse(readFileSync(metaPath, "utf8"));
          return { id: meta.id || entry.name, created_at: meta.created_at || "" };
        } catch {
          return null;
        }
      })
      .filter(Boolean)
      .sort((a, b) => String(a.created_at).localeCompare(String(b.created_at)))
      .map((scan) => scan.id)
  : [];

if (scans.length < 6) {
  throw new Error(`expected at least six seeded scans, found ${scans.length}`);
}

mkdirSync(resultsRoot, { recursive: true });
const seedPath = join(resultsRoot, "seed.json");
writeFileSync(
  seedPath,
  `${JSON.stringify(
    {
      generatedAt: new Date().toISOString(),
      dataDir,
      fixtureDir,
      scanIds: scans,
      scanId: scans[scans.length - 1],
      paneScanId: scans[scans.length - 1],
      compareBaseId: scans[0],
      compareTargetId: scans[scans.length - 1],
    },
    null,
    2,
  )}\n`,
);

process.stdout.write(`seeded ${scans.length} scans: ${scans.join(", ")}\n${seedPath}\n`);
