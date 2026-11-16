# Data formats

All formats carry an explicit version and are written atomically.

## Snapshot

`data/scans/<uuidv7>/meta.json`:

- `format`, `tree_format`, `id`, `app_version`
- `created_at`, `finished_at`, `updated_at`
- `status` (`scanning|complete|canceled|failed`)
- roots and full scan scope/options
- totals (logical, allocated, files, dirs) as the scan measured them
- coverage summary and confidence
- origin: `local`, `ssh` (host, port, user, root, auth kind, optional key path), or `cloud` (rclone remote, path, optional provider). Passwords, passphrases, and cloud tokens are never stored here.
- pinned flag and the live block: watcher state plus the added, removed,
  modified, and net-allocated counters for changes applied after the scan,
  with their timestamp. Those counters never rewrite the totals or the
  catalog, so comparing two runs compares what each of them measured.
- `catalog`: the largest 40 folders and 40 files by allocated bytes (scan roots
  excluded, since they only restate the totals), plus bytes and file count per
  file type. A comparison uses it to name what changed without the tree; records
  written before it existed have no catalog, and their comparisons say so. A
  path only one run recorded only counts as a change above the other run's
  smallest recorded entry, since a full list drops everything below that line.
  `meta.json` stays a few kilobytes, so listing a long history stays cheap.

`tree.bin`:

```
8 bytes   magic "DUSTTREE"
u32       tree format
u32       CRC-32 of compressed bytes
u64       uncompressed length
...       zstd(postcard(Tree))
```

`coverage.json`: full report with counts, scope/volume coverage, confidence, issues, and live delta. Each root also carries `source` (`local|ssh|cloud`) and `read_only`; older records default to local and writable. Paths are stored both as display strings and base64 raw platform bytes (`path_b64`).

Desktop scans are history records: `meta.json` + `coverage.json` with no `tree.bin`. The scan itself stays in memory for the session, and opening a record later starts a fresh scan. `tree.bin` is written by `dustbunny scan` (CLI) and by older builds; the desktop app deletes persisted trees on launch, keeping the records, unless `DUSTBUNNY_KEEP_TREES` is set for the UI audit.

## Dust Index

`data/search/index/meta.json` + `tree.bin` (same tree encoding). Index format is separate from snapshot format; incompatible versions trigger a rebuild.

Snapshot format 2 adds `origin` and the root source fields. Version 1 records load unchanged and are treated as local scans; there is no rewrite. The tree encoding stays at format 1.

## Settings

`data/settings.json` with a format version and defaults for missing fields.

## Cleanup journal

`data/cleanup/journal.jsonl` — append-only JSON lines containing timestamp, scan ID, plan token, selected items, delete mode (`trash` or `permanent`), removed/failed counts, affected bytes, and failures. No file contents are stored. Bytes are summed per mode so a Trash-mode run never reads as reclaimed space; lines written before the field existed stay in a separate unknown bucket.

## Live updates

History records rewrite `meta.json` on a debounce to keep the live counters and their timestamp current; the recorded totals and catalog do not change. Snapshots that keep a tree (CLI) also rewrite `tree.bin`, and the CLI's clean rewrites their rolled-up numbers with it. Future versions can add an append-only live journal for crash replay without changing the public command surface.
