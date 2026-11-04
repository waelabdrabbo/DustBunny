# Architecture

```text
React UI
  │ Tauri invoke / events
  ▼
src-tauri commands
  ├─ scan service (PreparedScan + background thread, events)
  ├─ live watcher (notify + directory diff → mutable tree/journal)
  ├─ snapshot/index service
  ├─ cleanup plans (nonce → revalidate → trash/permanent → journal)
  └─ updater
  ▼
dustbunny-core
  ├─ scan: worker pool → arena tree + coverage
  ├─ tree: stable u32 IDs, per-directory child lists, roll-up aggregates
  ├─ store: app history records, CLI zstd + postcard snapshots, atomic writes, retention
  ├─ diff, search, index, cleanup
  └─ platform/paths: lossless OsStr bytes, allocation sizes, hardlinks
```

## Scan tree

Arena nodes have stable IDs for a session. Directories keep child vectors separately so live insert/remove never renumbers live references. Aggregate size/allocated/counts are maintained incrementally. Paths are stored as platform bytes; the frontend receives display strings plus opaque node IDs.

## Snapshots

`scans/<uuidv7>/` contains:

- `meta.json` — versioned metadata, status, scope, totals, coverage summary, live state.
- `tree.bin` — magic, format version, CRC, zstd-compressed postcard tree.
- `coverage.json` — full coverage report and issues.
- Writes use temp files and atomic rename.

Live changes are applied in memory and update `meta.json` on a debounce; the file-type catalog that history comparisons use is rebuilt on a slower cadence than the totals. Snapshots that keep a tree (CLI) also persist `tree.bin`. Cleanup removes nodes and updates the record's numbers.

## Live tree

A completed scan starts a `notify` recursive watcher. Events are coalesced; only affected directories are re-listed. A directory is read before the tree write lock is taken and then reconciled by name in one pass, so a multi-thousand-entry cache folder neither holds the lock during filesystem I/O nor scans its siblings quadratically. Added subtrees are ingested, removed subtrees are detached, modified file metadata is updated, and one event per batch triggers frontend layout/list refetches. An out-of-sync state is surfaced; rescan/refresh recovers. A loaded snapshot that has a tree starts paused and can be resumed from the Live chip.

## Mounted volumes

`volumes::list_volumes` reads the platform mount table; `list_volumes_with_disks` adds the physical disk identity the home screen groups by. A desktop watcher polls the cheap listing, waits for a burst of container mounts to settle, and emits `volumes-changed` with the mounts that appeared or left. The frontend refreshes the `volumes` query and announces the change, so attaching or ejecting a disk needs no reload.

## Dust Index

A persistent tree under `search/index/`, built with the same scanner over configured roots. Search iterates names/metadata with the ASCII mask prefilter and query parser. Content search is not implemented. Index builds run in a background thread with progress events.

## Cleanup safety

Category detection is a tree walk. Duplicate detection adds a bounded content pass on top of it: regular files of at least 64 KiB are grouped by size, compared with a CRC-32 of their contents, and each reported pair is confirmed byte for byte. The pass stops at a file and byte budget and reports when it did, so opening the panel never becomes a full-disk read. One copy per duplicate group is kept, and a file that is redundant and also a large, old, or downloaded file moves to the duplicate category. The panel shows one expandable row per duplicate group, with local type filters and name/path search; the extra copies are left unselected until the user picks them, and the kept copy stays listed alongside them. Deleting every copy takes an explicit choice, and the review dialog warns about it. Duplicate entries merge on top of the structural item cap, so a scan that already holds 2500 structural items still surfaces its redundant copies, and a partial content pass leaves an empty duplicate category with its truncation note. A scan root named `Downloads` counts as a downloads root for the old-download category. Old files need a one-year age and a 10 MiB floor.

Plans are generated in Rust, stored with a nonce, revalidated at execution, restricted to scan roots, and checked against protected system locations and the app data directory. Trash is the default; permanent deletion requires an explicit confirmation plus the nonce. Parent/child overlaps are collapsed. Executed work is appended to `cleanup/journal.jsonl`.

The Cleanup page starts its own smart scan instead of reusing a History record: an in-memory home-folder (or chosen-folder) scan with hidden entries included and live monitoring off. It is not written to History, so opening Cleanup never depends on the latest run; a new smart scan releases the previous session-only tree through `scan_release` once the new one has started. Execution resolves its scope from the saved record when one exists, otherwise from the live prepared scan, so preview and execution validate the same roots. The Cleanup tab inside a scan keeps using the scan already loaded in memory.
