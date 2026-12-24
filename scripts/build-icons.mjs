#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const document = join(root, "crates/dustbunny-gpui/icons/AppIcon.icon");
const master = join(root, "assets/icon-source.png");
const icons = join(root, "crates/dustbunny-gpui/icons");
const tauri = join(root, "node_modules/.bin/tauri");

const canvas = 1024;
// Apple's Big Sur icon grid: the artwork shape spans 824 of the 1024 canvas.
const macosArtwork = 824;

// /usr/bin/ictool is a stub that only understands actool's arguments.
const iconComposer = () => {
  const candidates = [
    "/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool",
  ];
  try {
    const developer = execFileSync("xcode-select", ["-p"], {
      encoding: "utf8",
    }).trim();
    candidates.push(
      resolve(
        developer,
        "../Applications/Icon Composer.app/Contents/Executables/ictool",
      ),
    );
  } catch {}
  return candidates.find(existsSync);
};

const generate = (input, output) =>
  execFileSync(tauri, ["icon", input, "-o", output], {
    cwd: root,
    stdio: "inherit",
  });

const work = mkdtempSync(join(tmpdir(), "dustbunny-icons-"));

try {
  const exporter = iconComposer();
  if (exporter && existsSync(document)) {
    execFileSync(
      exporter,
      [
        document,
        "--export-image",
        "--output-file",
        master,
        "--platform",
        "macOS",
        "--rendition",
        "Default",
        "--width",
        String(canvas),
        "--height",
        String(canvas),
        "--scale",
        "1",
      ],
      { stdio: "inherit" },
    );
  } else if (!existsSync(master)) {
    throw new Error(
      "no Icon Composer document and no assets/icon-source.png to fall back to",
    );
  } else {
    console.log(
      "Icon Composer export unavailable; using the committed assets/icon-source.png",
    );
  }

  const generated = join(work, "icons");
  generate(master, generated);
  for (const name of [
    "32x32.png",
    "64x64.png",
    "128x128.png",
    "128x128@2x.png",
    "icon.png",
    "icon.icns",
    "icon.ico",
  ]) {
    copyFileSync(join(generated, name), join(icons, name));
  }

  if (process.platform !== "darwin") {
    console.warn(
      "Left icon.icns full bleed: the macOS icon grid is applied with AppKit on macOS.",
    );
  } else {
    const padded = join(work, "icon-icns-source.png");
    execFileSync(
      "swift",
      [
        join(root, "scripts/pad-icon.swift"),
        master,
        padded,
        String(macosArtwork),
        String(canvas),
      ],
      { stdio: "inherit" },
    );
    const fromPadded = join(work, "icns");
    generate(padded, fromPadded);
    copyFileSync(join(fromPadded, "icon.icns"), join(icons, "icon.icns"));
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
