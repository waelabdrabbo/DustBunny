#!/usr/bin/env node
import { spawn } from "node:child_process";
import {
  existsSync,
  openSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { PluginClient, TauriPage } from "@srsholmes/tauri-playwright";
import {
  dataDir,
  fixtureDir,
  readSession,
  repoRoot,
  sessionPath,
  socketPath,
} from "./lib/paths.mjs";

const socket = socketPath();
const logPath = join(repoRoot, "test-results", "ui", "tauri-dev.log");

async function reachable() {
  const client = new PluginClient(socket);
  try {
    await client.connect();
    const page = new TauriPage(client);
    const state = await page.evaluate(`(async function(){
      var ready = document.readyState === 'complete' && !!document.querySelector('.app-shell');
      var info = null;
      try {
        info = await window.__TAURI_INTERNALS__.invoke('dev_window_info');
      } catch (error) {
        info = null;
      }
      return { ready: ready, visible: info ? info.visible === true : true };
    })()`);
    client.disconnect();
    return Boolean(state && state.ready && state.visible);
  } catch {
    try {
      client.disconnect();
    } catch {
      // ignore
    }
    return false;
  }
}

function tailLog(lines = 50) {
  if (!existsSync(logPath)) return "";
  const content = readFileSync(logPath, "utf8").trimEnd().split("\n");
  return content.slice(-lines).join("\n");
}

const existing = readSession();
if (existing && (await reachable())) {
  process.stdout.write(
    `DustBunny e2e app already running (pid ${existing.pid}, socket ${existing.socket})\n`,
  );
  process.exit(0);
}

if (existing) {
  try {
    process.kill(-existing.pid, "SIGTERM");
  } catch {
    // already gone
  }
  rmSync(sessionPath, { force: true });
}

if (!existsSync(fixtureDir)) {
  process.stderr.write("fixture missing; run `pnpm ui:fixture` first\n");
  process.exit(1);
}

if (!existsSync(dataDir)) {
  process.stderr.write("data dir missing; run `pnpm ui:seed` first\n");
  process.exit(1);
}

rmSync(socket, { force: true });
process.umask(0o077);

const logFd = openSync(logPath, "a");
const child = spawn(
  "pnpm",
  [
    "tauri",
    "dev",
    "--features",
    "e2e-testing",
    "--config",
    "src-tauri/tauri.e2e.conf.json",
  ],
  {
    cwd: repoRoot,
    env: {
      ...process.env,
      CARGO_HOME: process.env.CARGO_HOME || join(repoRoot, ".cargo-home"),
      PATH: `${join(process.env.HOME || "", ".cargo", "bin")}:${process.env.PATH || ""}`,
      DUSTBUNNY_DATA_DIR: dataDir,
      DUSTBUNNY_E2E_SOCKET: socket,
      // Seeded CLI snapshots keep their trees so scan-page scenarios can open
      // them; the shipping app migrates history records instead.
      DUSTBUNNY_KEEP_TREES: "1",
    },
    detached: true,
    stdio: ["ignore", logFd, logFd],
  },
);

child.unref();

const session = {
  pid: child.pid,
  socket,
  dataDir,
  fixtureDir,
  logPath,
  startedAt: new Date().toISOString(),
  command: `pnpm tauri dev --features e2e-testing --config src-tauri/tauri.e2e.conf.json`,
};
writeFileSync(sessionPath, `${JSON.stringify(session, null, 2)}\n`);

const deadline = Date.now() + 240_000;
let lastError = "";
while (Date.now() < deadline) {
  if (await reachable()) {
    process.stdout.write(
      [
        "DustBunny e2e app ready",
        `  pid:     ${session.pid}`,
        `  socket:  ${socket}`,
        `  data:    ${dataDir}`,
        `  fixture: ${fixtureDir}`,
        `  log:     ${logPath}`,
        "",
        "Next: pnpm ui:probe connect",
        "",
      ].join("\n"),
    );
    process.exit(0);
  }
  await new Promise((resolve) => setTimeout(resolve, 500));
}

lastError = tailLog();
process.stderr.write(
  `app did not become reachable within 240s\n\n${lastError}\n`,
);
try {
  process.kill(-child.pid, "SIGTERM");
} catch {
  // ignore
}
process.exit(1);
