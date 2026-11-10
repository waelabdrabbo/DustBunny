#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { PluginClient, TauriPage } from "@srsholmes/tauri-playwright";
import {
  dataDir,
  fixtureDir,
  readSeed,
  readSession,
  repoRoot,
  socketPath,
} from "./lib/paths.mjs";

const checks = [];

function add(id, ok, detail) {
  checks.push({ id, ok, detail });
}

function macPermission(source) {
  try {
    return execFileSync("swift", ["-e", source], {
      encoding: "utf8",
      timeout: 60_000,
    }).trim();
  } catch (error) {
    return `error: ${String(error?.message || error).split("\n")[0]}`;
  }
}

const session = readSession();
const socket = session?.socket || socketPath();
add(
  "session",
  Boolean(session),
  session ? session : "no .ui-session.json; run pnpm ui:boot",
);
add("socket", existsSync(socket), socket);
add("fixture", existsSync(fixtureDir), fixtureDir);
add("data", existsSync(dataDir), dataDir);
add("seed", Boolean(readSeed()), "test-results/ui/seed.json");
add(
  "screen-recording",
  macPermission(
    "import CoreGraphics; print(CGPreflightScreenCaptureAccess())",
  ) === "true",
  "required for native screenshots (System Settings → Privacy & Security → Screen Recording)",
);
add(
  "accessibility",
  macPermission("import ApplicationServices; print(AXIsProcessTrusted())") ===
    "true",
  "optional; needed for AX menu dumps and System Events key presses",
);
add(
  "macos",
  process.platform === "darwin",
  process.platform === "darwin"
    ? execFileSync("sw_vers", ["-productVersion"], { encoding: "utf8" }).trim()
    : process.platform,
);

if (existsSync(socket)) {
  const client = new PluginClient(socket);
  try {
    await client.connect();
    const page = new TauriPage(client);
    const info = await page.evaluate(
      "window.__TAURI_INTERNALS__.invoke('app_info')",
    );
    add(
      "app",
      true,
      `${info.name} ${info.version} (${info.platform}/${info.arch})`,
    );
    add(
      "data-dir-match",
      info.data_dir === dataDir,
      `${info.data_dir} (expected ${dataDir})`,
    );
    try {
      const window = await page.evaluate(
        "window.__TAURI_INTERNALS__.invoke('dev_window_info')",
      );
      add("e2e-feature", true, window);
    } catch (error) {
      add("e2e-feature", false, String(error));
    }
    const ready = await page.evaluate(
      `document.readyState === 'complete' && !!document.querySelector('.app-shell')`,
    );
    add(
      "dom-ready",
      Boolean(ready),
      "document.readyState complete + .app-shell present",
    );
    client.disconnect();
  } catch (error) {
    client.disconnect?.();
    add("app", false, String(error));
  }
}

const failed = checks.filter((item) => !item.ok);
process.stdout.write(
  `${JSON.stringify({ checks, failed: failed.length }, null, 2)}\n`,
);
if (failed.length) {
  process.stderr.write(
    `\n${failed.length} check(s) need attention. See docs/agent-ui-playbook.md.\n`,
  );
  process.exitCode = 1;
}
