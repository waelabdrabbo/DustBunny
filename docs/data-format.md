# Data formats

All formats carry an explicit version and are written atomically.

## Snapshot

`data/scans/<uuidv7>/meta.json`:

- `format`, `tree_format`, `id`, `app_version`
- `created_at`, `finished_at`, `updated_at`
- `status` (`scanning|complete|canceled|failed`)
- roots and full scan scope/options
- totals (logical, allocated, files, dirs)
- coverage summary and confidence
- pinned flag and live state
- `catalog`: the largest 40 folders and 40 files by allocated bytes (scan roots
  excluded, since they only restate the totals), plus bytes and file count per
  file type. A comparison uses it to name what changed without the tree; records
  written before it existed have no catalog, and their comparisons say so.
  `meta.json` stays a few kilobytes, so listing a long history stays cheap.

`tree.bin`:

```
8 bytes   magic "DUSTTREE"
u32       tree format
u32       CRC-32 of compressed bytes
u64       uncompressed length
...       zstd(postcard(Tree))
```

`coverage.json`: full report with counts, scope/volume coverage, confidence, issues, and live delta. Paths are stored both as display strings and base64 raw platform bytes (`path_b64`).

Desktop scans are history records: `meta.json` + `coverage.json` with no `tree.bin`. The scan itself stays in memory for the session, and opening a record later starts a fresh scan. `tree.bin` is written by `dustbunny scan` (CLI) and by older builds; the desktop app deletes persisted trees on launch, keeping the records, unless `DUSTBUNNY_KEEP_TREES` is set for the UI audit.

## Dust Index

`data/search/index/meta.json` + `tree.bin` (same tree encoding). Index format is separate from snapshot format; incompatible versions trigger a rebuild.

## Settings

`data/settings.json` with a format version and defaults for missing fields.

## Cleanup journal

`data/cleanup/journal.jsonl` — append-only JSON lines containing timestamp, scan ID, plan token, selected items, removed/failed counts, reclaimed bytes, and failures. No file contents are stored.

## Live updates

History records update `meta.json` on a debounce; snapshots that keep a tree (CLI) also rewrite `tree.bin`. Future versions can add an append-only live journal for crash replay without changing the public command surface.
