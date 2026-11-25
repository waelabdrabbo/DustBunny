#!/usr/bin/env node
import {
  chmodSync,
  mkdirSync,
  rmSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fixtureDir } from "./lib/paths.mjs";

function write(relative, size, seed = 1) {
  const path = join(fixtureDir, relative);
  mkdirSync(join(path, ".."), { recursive: true });
  const buffer = Buffer.alloc(size, seed % 251);
  writeFileSync(path, buffer);
  return path;
}

rmSync(fixtureDir, { recursive: true, force: true });
mkdirSync(fixtureDir, { recursive: true });

write("media/photo-01.jpg", 2 * 1024 * 1024, 11);
write("media/photo-02.jpg", 540 * 1024, 17);
write("media/photo-03.jpg", 120 * 1024, 23);
write("docs/report.pdf", 1 * 1024 * 1024, 31);
write("docs/notes.txt", 8 * 1024, 37);
write("cache/blob.bin", 5 * 1024 * 1024, 41);
write("cache/small.cache", 64 * 1024, 43);
write("logs/today.log", 256 * 1024, 47);
write("logs/old.log", 512 * 1024, 53);
write("downloads/installer.dmg", 3 * 1024 * 1024, 59);
write("old-downloads/archive.zip", 900 * 1024, 61);
const duplicateOne = write("dupes/archive-copy-a.mov", 12 * 1024 * 1024, 61);
const duplicateTwo = write("dupes/archive-copy-b.mov", 12 * 1024 * 1024, 61);
const stale = new Date(Date.now() - 400 * 24 * 60 * 60 * 1000);
utimesSync(duplicateOne, stale, stale);
utimesSync(duplicateTwo, stale, stale);
const duplicateSets = [
  { name: "invoice", copies: 2, size: 320 * 1024, seed: 101 },
  { name: "slides", copies: 3, size: 640 * 1024, seed: 103 },
  { name: "dataset", copies: 2, size: 900 * 1024, seed: 107 },
  { name: "backup", copies: 3, size: 256 * 1024, seed: 109 },
  { name: "export", copies: 2, size: 480 * 1024, seed: 113 },
];
for (const set of duplicateSets) {
  for (let copy = 1; copy <= set.copies; copy += 1) {
    write(`dupes/sets/${set.name}-${copy}.bin`, set.size, set.seed);
  }
}
write("projects/web/node_modules/left-pad/index.js", 4 * 1024, 67);
write("projects/web/node_modules/left-pad/package.json", 512, 71);
write("projects/web/src/app.ts", 3 * 1024, 73);
write("projects/rust/target/debug/app", 1.5 * 1024 * 1024, 79);
write("projects/rust/src/main.rs", 2 * 1024, 83);
write(".hidden/secret.txt", 1 * 1024, 89);

const unreadable = write("coverage/unreadable.bin", 64 * 1024, 97);
chmodSync(unreadable, 0o000);

try {
  symlinkSync(
    join(fixtureDir, "media/photo-01.jpg"),
    join(fixtureDir, "media/linked-photo.jpg"),
  );
} catch {
  // symlinks are optional
}

writeFileSync(
  join("/tmp/dustbunny-ui", "fixture.json"),
  `${JSON.stringify({ fixtureDir, generatedAt: new Date().toISOString() }, null, 2)}\n`,
);

process.stdout.write(`fixture ready: ${fixtureDir}\n`);
