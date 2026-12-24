#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const readJson = (...path) =>
  JSON.parse(readFileSync(join(root, ...path), "utf8"));
const config = readJson("crates", "dustbunny-gpui", "tauri.conf.json");
const { version } = readJson("package.json");
const product = config.productName;
const homepage = config.bundle?.homepage;

if (!product || !version || !homepage) {
  throw new Error(
    "tauri.conf.json needs productName and bundle.homepage, package.json a version",
  );
}

const repo = /^https:\/\/github\.com\/([^/]+)\/([^/]+?)\/?$/.exec(homepage);
if (!repo) {
  throw new Error(`bundle.homepage is not a GitHub repository: ${homepage}`);
}

const appimageName = `${product}_${version}_amd64.AppImage`;
const appimagePath = join(
  root,
  "target",
  "release",
  "bundle",
  "appimage",
  appimageName,
);
if (!existsSync(appimagePath)) {
  throw new Error(`AppImage not found: ${appimagePath}`);
}

const contents = readFileSync(appimagePath);
const updateInformation = `gh-releases-zsync|${repo[1]}|${repo[2]}|latest|${product}_*_amd64.AppImage.zsync`;
if (!contents.includes(Buffer.from(updateInformation))) {
  throw new Error(
    `AppImage has no embedded update information (expected ${updateInformation})`,
  );
}

const zsyncPath = `${appimagePath}.zsync`;
if (!existsSync(zsyncPath)) {
  throw new Error(
    `AppImage zsync file not found: ${zsyncPath}\nIs zsyncmake installed?`,
  );
}

const zsync = new Map();
for (const line of readFileSync(zsyncPath, "utf8").split(/\r?\n/)) {
  const separator = line.indexOf(":");
  if (separator > 0) {
    zsync.set(
      line.slice(0, separator).trim(),
      line.slice(separator + 1).trim(),
    );
  }
}

const expectedZsyncFields = {
  Filename: appimageName,
  URL: appimageName,
  Length: String(contents.length),
  "SHA-1": createHash("sha1").update(contents).digest("hex"),
};
for (const [key, expected] of Object.entries(expectedZsyncFields)) {
  const actual = zsync.get(key);
  if ((actual ?? "").toLowerCase() !== expected.toLowerCase()) {
    throw new Error(
      `${zsyncPath}: expected ${key}: ${expected}, found ${actual ?? "nothing"}`,
    );
  }
}

const scratch = mkdtempSync(join(tmpdir(), "dustbunny-appimage-"));
try {
  const extraction = spawnSync(appimagePath, ["--appimage-extract"], {
    cwd: scratch,
    stdio: ["ignore", "ignore", "pipe"],
    encoding: "utf8",
  });
  if (extraction.error) {
    throw new Error(`failed to extract ${appimageName}: ${extraction.error}`);
  }
  if (extraction.status !== 0) {
    throw new Error(
      `failed to extract ${appimageName}: ${extraction.stderr || extraction.status}`,
    );
  }

  const desktopPath = join(
    scratch,
    "squashfs-root",
    "usr",
    "share",
    "applications",
    `${product}.desktop`,
  );
  const desktop = new Map();
  for (const line of readFileSync(desktopPath, "utf8").split(/\r?\n/)) {
    const separator = line.indexOf("=");
    if (separator > 0 && !line.startsWith("[")) {
      desktop.set(line.slice(0, separator), line.slice(separator + 1));
    }
  }

  const expectedFields = {
    Name: product,
    Exec: "dustbunny",
    Type: "Application",
    "X-AppImage-Name": product,
    "X-AppImage-Homepage": homepage,
    "X-AppImage-UpdateURL": homepage,
    "X-AppImage-Version": version,
    "X-AppImage-Arch": "x86_64",
  };
  for (const [key, expected] of Object.entries(expectedFields)) {
    if (desktop.get(key) !== expected) {
      throw new Error(
        `${desktopPath}: expected ${key}=${expected}, found ${desktop.get(key) ?? "nothing"}`,
      );
    }
  }

  const metainfoPath = join(
    scratch,
    "squashfs-root",
    "usr",
    "share",
    "metainfo",
    `${product}.metainfo.xml`,
  );
  const metainfo = readFileSync(metainfoPath, "utf8");
  for (const expected of [
    `<id>${product}.desktop</id>`,
    `<launchable type="desktop-id">${product}.desktop</launchable>`,
    `<release version="${version}"`,
  ]) {
    if (!metainfo.includes(expected)) {
      throw new Error(`${metainfoPath}: expected ${expected}`);
    }
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

console.log(`Verified ${appimageName} and its zsync metadata`);
