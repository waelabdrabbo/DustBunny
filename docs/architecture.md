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

Live changes are applied in memory and record their counters in `meta.json` on a debounce. The totals and the file-type catalog that history comparisons use stay as the scan measured them, so a later run is still compared against the state this one found. Snapshots that keep a tree (CLI) also persist `tree.bin`, and the CLI's clean rewrites those full snapshots. Cleanup removes nodes from the tree and reports the removal through the same live counters.

## Live tree

A completed scan starts a `notify` recursive watcher. Events are coalesced; only affected directories are re-listed. A directory is read before the tree write lock is taken and then reconciled by name in one pass, so a multi-thousand-entry cache folder neither holds the lock during filesystem I/O nor scans its siblings quadratically. Added subtrees are ingested, removed subtrees are detached, modified file metadata is updated, and one event per batch triggers frontend layout/list refetches. An out-of-sync state is surfaced; rescan/refresh recovers. A loaded snapshot that has a tree starts paused and can be resumed from the Live chip.

## Remote sources

`ScanOrigin` describes a local, SSH, or cloud run. The SSH walker connects with `russh`, verifies the captured host key against `known_hosts` before authenticating, and pipelines `read_dir` requests over one SFTP session into the same tree. The cloud walker spawns `rclone lsjson --recursive`, parses its line-streamed JSON, and inserts batches into the tree. Remote prepares force `live_updates = false` and mark every root `read_only`; cleanup, live toggles, reveal/open, and remote index builds are refused. Remote paths are rendered with `/` on every platform, while local paths keep their native separator.

## Mounted volumes

`volumes::list_volumes` reads the platform mount table; `list_volumes_with_disks` adds the physical disk identity the home screen groups by. A desktop watcher polls the cheap listing, waits for a burst of container mounts to settle, and emits `volumes-changed` with the mounts that appeared or left. The frontend refreshes the `volumes` query and announces the change, so attaching or ejecting a disk needs no reload.

## Dust Index

A persistent tree under `search/index/`, built with the same scanner over configured roots. Search iterates names/metadata with the ASCII mask prefilter and query parser. Content search is not implemented. Index builds run in a background thread with progress events. When `index_auto_sync` is enabled, a recursive filesystem watcher reconciles changed directories into the in-memory tree, flushes dirty changes on a conservative debounce and on exit, applies Cleanup removals directly, and runs a non-disruptive catch-up sync after launch if the index is older than 24 hours.

## OS debloating

The Debloat page shares one pipeline between macOS and Windows while keeping the system calls separate. `debloat::detect` classifies the host and refuses unsupported versions; the platform catalog is chosen from that result, so Windows entries never appear on macOS and the reverse never happens. Each catalog is a closed list of typed operations (launchd, defaults, Spotlight, registry, Appx, service, scheduled task, startup entry) validated against a protected-subsystem deny list before it can be planned.

A plan captures the current state, rejects unavailable or unverified entries, and returns a short-lived token. Applying re-probes the system, refuses high-risk or app-removal selections without explicit consent, writes the first-seen original state to `debloat/baseline.json`, and only then runs the platform executor. Executors translate the allowlisted operations into launchctl/defaults/mdutil calls (through one administrator prompt) or generated PowerShell run from the app data directory. Every step is verified against the live state before it is reported.

`debloat/history.jsonl` records every apply and restore with the captured before/after state. Restoring uses that state rather than assuming a default, and Restore All replays the saved baselines. Only one debloat run may execute at a time; progress is streamed over `debloat-progress`.

## Cleanup safety

Category detection is a tree walk. Duplicate detection adds a bounded content pass on top of it: regular files of at least 64 KiB are grouped by size, compared with a CRC-32 of their contents, and each reported pair is confirmed byte for byte. The pass stops at a file and byte budget and reports when it did, so opening the panel never becomes a full-disk read. One copy per duplicate group is kept, and a file that is redundant and also a large, old, or downloaded file moves to the duplicate category. The panel shows one expandable row per duplicate group, with local type filters and name/path search; the extra copies are left unselected until the user picks them, and the kept copy stays listed alongside them. Deleting every copy takes an explicit choice, and the review dialog warns about it. Duplicate entries merge on top of the structural item cap, so a scan that already holds 2500 structural items still surfaces its redundant copies, and a partial content pass leaves an empty duplicate category with its truncation note. A scan root named `Downloads` counts as a downloads root for the old-download category. Old files need a one-year age and a 10 MiB floor.

Detection is platform-profiled through `cleanup_env`. Each desktop supplies the root kinds that hold caches, app data, logs, models, and developer stores, plus the name tables and installed-app catalog. macOS enumerates `.app` bundles and their `Info.plist`; Linux reads `.desktop` files, Flatpak ids, and Snap desktop entries; Windows uses Start Menu shortcuts, `%LOCALAPPDATA%\Programs`, Program Files folders, and UWP package directories. Standard cache roots (macOS `~/Library/Caches`, Linux `$XDG_CACHE_HOME`) are emitted one child per app, so AI tools, system caches, and leftovers can be identified; support roots classify app-data children and descend only into cache-like AI children. Exact roots cover model directories, diagnostics, shader/error caches, and known developer stores.

App leftovers are review-only and require a readable catalog, a 30-day age, an app-shaped name, and no matching installed app; when the catalog cannot be read, no leftovers are reported. System data covers user-profile system caches and diagnostics, not OS-owned paths, restore points, or local snapshots. The structural walk, preview validation, and deletion path are unchanged: new categories still go through the same plan nonce and protected-path checks, and the duplicate pass keeps skipping cache roots because the name-only `classify_existing` still matches them.

Plans are generated in Rust, stored with a nonce, revalidated at execution, restricted to scan roots, and checked against protected system locations and the app data directory. Trash is the default; permanent deletion requires an explicit confirmation plus the nonce. Parent/child overlaps are collapsed. Executed work is appended to `cleanup/journal.jsonl` with its delete mode, so trashed bytes are never counted as reclaimed.

The Cleanup page starts its own smart scan instead of reusing a History record: an in-memory home-folder (or chosen-folder) scan with hidden entries included and live monitoring off. It is not written to History, so opening Cleanup never depends on the latest run; a new smart scan releases the previous session-only tree through `scan_release` once the new one has started. Execution resolves its scope from the saved record when one exists, otherwise from the live prepared scan, so preview and execution validate the same roots. The Cleanup tab inside a scan keeps using the scan already loaded in memory.
