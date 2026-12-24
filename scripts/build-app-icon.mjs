#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const document = join(root, "crates/dustbunny-gpui/icons/AppIcon.icon");
const output = join(root, "crates/dustbunny-gpui/icons/Assets.car");
const work = mkdtempSync(join(tmpdir(), "dustbunny-icon-"));

try {
  const icon = join(work, "Icon.icon");
  const compiled = join(work, "out");
  cpSync(document, icon, { recursive: true });
  mkdirSync(compiled);
  execFileSync(
    "actool",
    [
      icon,
      "--compile",
      compiled,
      "--output-format",
      "human-readable-text",
      "--notices",
      "--warnings",
      "--output-partial-info-plist",
      join(compiled, "assetcatalog_generated_info.plist"),
      "--app-icon",
      "Icon",
      "--include-all-app-icons",
      "--accent-color",
      "AccentColor",
      "--enable-on-demand-resources",
      "NO",
      "--development-region",
      "en",
      "--target-device",
      "mac",
      "--minimum-deployment-target",
      "26.0",
      "--platform",
      "macosx",
    ],
    { stdio: "inherit" },
  );
  const assets = join(compiled, "Assets.car");
  if (!existsSync(assets)) throw new Error("actool did not produce Assets.car");
  cpSync(assets, output);
  console.log(`Wrote ${output}`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
