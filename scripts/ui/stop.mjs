#!/usr/bin/env node
import { rmSync } from "node:fs";
import { readSession, sessionPath } from "./lib/paths.mjs";

const session = readSession();
if (!session) {
  process.stdout.write("no .ui-session.json; nothing to stop\n");
  process.exit(0);
}

async function terminate(pid) {
  try {
    process.kill(-pid, "SIGTERM");
  } catch {
    // the process group may already be gone
  }
  for (let i = 0; i < 30; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 100));
    try {
      process.kill(pid, 0);
    } catch {
      return;
    }
  }
  try {
    process.kill(-pid, "SIGKILL");
  } catch {
    // ignore
  }
}

await terminate(session.pid);
rmSync(session.socket, { force: true });
rmSync(sessionPath, { force: true });
process.stdout.write(`stopped DustBunny e2e app (pid ${session.pid})\n`);
