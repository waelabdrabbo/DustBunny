#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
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
  execFileSync(binary, args, {
    cwd: repoRoot,
    env,
    stdio: ["ignore", "inherit", "inherit"],
  });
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
  throw new Error(
    `fixture missing at ${fixtureDir}; run pnpm ui:fixture first`,
  );
}

rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });

// The last run differs from the one before it, so the scan page's history pane
// has a comparison with folders, files, and types to render.
const comparisonFile = join(fixtureDir, "media/clip.mp4");
rmSync(comparisonFile, { force: true });

// The app applies its snapshot retention on launch (25 by default), so the
// fixture keeps fifteen runs and nine subfolder locations stay under it.
const RUNS = 15;

// The History page lists one card per location, so the fixture is scanned as
// its subfolders too: the first seeded scan stays the whole fixture (the suites
// that open it need its cleanup artifacts and chart), and the extra locations
// give the History list enough cards to scroll.
run(["scan", fixtureDir, "--no-progress"]);
for (const location of [
  "media",
  "docs",
  "cache",
  "logs",
  "downloads",
  "old-downloads",
  "projects",
  "projects/web",
  "projects/rust",
]) {
  run(["scan", join(fixtureDir, location), "--no-progress"]);
}

for (let index = 1; index < RUNS; index += 1) {
  if (index === RUNS - 1) {
    writeFileSync(comparisonFile, Buffer.alloc(2 * 1024 * 1024, 101));
  }
  run(["scan", fixtureDir, "--no-progress"]);
}
run(["index", "build", fixtureDir, "--no-progress"]);

const scansDir = join(dataDir, "scans");
const scanRecords = existsSync(scansDir)
  ? readdirSync(scansDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => {
        const metaPath = join(scansDir, entry.name, "meta.json");
        if (!existsSync(metaPath)) return null;
        try {
          const meta = JSON.parse(readFileSync(metaPath, "utf8"));
          return {
            id: meta.id || entry.name,
            created_at: meta.created_at || "",
            root: meta.roots?.[0]?.display_path || "",
          };
        } catch {
          return null;
        }
      })
      .filter(Boolean)
      .sort((a, b) => String(a.created_at).localeCompare(String(b.created_at)))
  : [];
const scans = scanRecords.map((scan) => scan.id);

if (scans.length < 6) {
  throw new Error(`expected at least six seeded scans, found ${scans.length}`);
}

// A folder scan reports no hidden space, so the coverage-space suite opens a
// seeded volume-scale record that carries every category and both snapshot kinds.
const spaceScan = scanRecords.find((scan) => scan.root.endsWith("/docs"));
if (!spaceScan) {
  throw new Error("expected a seeded docs scan for the coverage-space fixture");
}
const gib = 1024 ** 3;
const coveragePath = join(scansDir, spaceScan.id, "coverage.json");
const coverageRecord = JSON.parse(readFileSync(coveragePath, "utf8"));
const spaceVolume = coverageRecord.volumes?.[0]?.mount || "/";
coverageRecord.hidden = [
  {
    kind: "system_volume",
    name: "Preboot",
    mount: "/System/Volumes/Preboot",
    bytes: 2 * gib,
  },
  {
    kind: "local_snapshots",
    name: "Local snapshots",
    mount: null,
    bytes: 3 * gib,
  },
  { kind: "purgeable", name: "Purgeable", mount: null, bytes: 4 * gib },
  {
    kind: "system_reserve",
    name: "System reserve",
    mount: null,
    bytes: 1 * gib,
  },
  { kind: "unreadable", name: "", mount: null, bytes: 5 * gib },
];
coverageRecord.space = {
  purgeable_bytes: 4 * gib,
  snapshots_bytes: 3 * gib,
  snapshots: [
    {
      id: "2026-11-23-184512",
      name: "com.apple.TimeMachine.2026-11-23-184512.local",
      volume: spaceVolume,
      created_at: "2026-11-23T18:45:12",
      bytes: null,
      deletable: true,
    },
    {
      id: "5EAEB3CC027918533FF72C50AB959F1FB19B7F17D4D1B9C09329E5C04E193F54",
      name: "com.apple.os.update-5EAEB3CC027918533FF72C50AB959F1FB19B7F17D4D1B9C09329E5C04E193F54",
      volume: spaceVolume,
      created_at: null,
      bytes: null,
      deletable: false,
    },
  ],
};
writeFileSync(coveragePath, `${JSON.stringify(coverageRecord)}\n`);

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
      coverageSpaceScanId: spaceScan.id,
    },
    null,
    2,
  )}\n`,
);

process.stdout.write(
  `seeded ${scans.length} scans: ${scans.join(", ")}\n${seedPath}\n`,
);
