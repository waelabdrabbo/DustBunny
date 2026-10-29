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

Live changes are applied in memory and update `meta.json` on a debounce; snapshots that keep a tree (CLI) also persist `tree.bin`. Cleanup removes nodes and updates the record's numbers.

## Live tree

A completed scan starts a `notify` recursive watcher. Events are coalesced; only affected directories are re-listed. Added subtrees are ingested, removed subtrees are detached, modified file metadata is updated, and one event per batch triggers frontend layout/list refetches. An out-of-sync state is surfaced; rescan/refresh recovers. A loaded snapshot that has a tree starts paused and can be resumed from the Live chip.

## Dust Index

A persistent tree under `search/index/`, built with the same scanner over configured roots. Search iterates names/metadata with the ASCII mask prefilter and query parser. Content search is not implemented. Index builds run in a background thread with progress events.

## Cleanup safety

Plans are generated in Rust, stored with a nonce, revalidated at execution, restricted to scan roots, and checked against protected system locations and the app data directory. Trash is the default; permanent deletion requires an explicit confirmation plus the nonce. Parent/child overlaps are collapsed. Executed work is appended to `cleanup/journal.jsonl`.
