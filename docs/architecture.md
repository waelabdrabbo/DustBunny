# Architecture

```text
dustbunny-gpui views
  │ store::call / store::load, off the main thread; events back
  ▼
dustbunny-gpui services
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

Arena nodes have stable IDs for a session. Directories keep child vectors separately so live insert/remove never renumbers live references. Aggregate size/allocated/counts are maintained incrementally. Paths are stored as platform bytes; the interface receives display strings plus opaque node IDs.

On Windows the walk lists each folder with `FileIdBothDirectoryInfo`, which returns sizes, allocations, and file IDs without opening the files. It does not return link counts, so a file ID seen twice marks a hard link. A file is opened only when the listing reports no allocation or no usable ID, or when it lies on a network share or a WSL distribution, which can span file systems that reuse IDs. Files another program is writing can lag behind their real size until it closes them.

An elevated scan of a whole NTFS drive reads the `$MFT` instead (`dir_win.rs`): it follows the table's pieces, folds extension records into their files, and falls back to the walk when a piece cannot be located or any record is unreadable, since that record may be a folder. The app runs it as an elevated child and takes over the child's tree (`elevated::adopt`), with the hard-link groups in a side file because a stored tree leaves them out. Changes Windows has not written to the disk yet can be missing. The child reports nothing until it is done, so once the prompt is accepted the app walks the drive itself on two workers to fill the page, and `Tree::keep_ids_of` keeps the ids the page already holds when the child's tree takes over.

## Snapshots

`scans/<uuidv7>/` contains:

- `meta.json` — versioned metadata, status, scope, totals, coverage summary, live state.
- `tree.bin` — magic, format version, CRC, zstd-compressed postcard tree.
- `coverage.json` — full coverage report and issues.
- Writes use temp files and atomic rename.

Live changes are applied in memory and record their counters in `meta.json` on a debounce. The totals and the file-type catalog that history comparisons use stay as the scan measured them, so a later run is still compared against the state this one found. Snapshots that keep a tree (CLI) also persist `tree.bin`, and the CLI's clean rewrites those full snapshots. Cleanup removes nodes from the tree and reports the removal through the same live counters.

## Live tree

A completed scan starts a `notify` recursive watcher. Events are coalesced; only affected directories are re-listed. A directory is read before the tree write lock is taken and then reconciled by name in one pass, so a multi-thousand-entry cache folder neither holds the lock during filesystem I/O nor scans its siblings quadratically. Added subtrees are ingested, removed subtrees are detached, modified file metadata is updated, and one event per batch triggers layout and list refreshes. An out-of-sync state is surfaced; rescan/refresh recovers. A loaded snapshot that has a tree starts paused and can be resumed from the Live chip.

## Remote sources

`ScanOrigin` describes a local, SSH, or cloud run. The SSH walker connects with `russh`, verifies the captured host key against `known_hosts` before authenticating, and pipelines `read_dir` requests over one SFTP session into the same tree. The cloud walker spawns `rclone lsjson --recursive`, parses its line-streamed JSON, and inserts batches into the tree. Remote prepares force `live_updates = false` and mark every root `read_only`; cleanup, live toggles, reveal/open, and remote index builds are refused. Remote paths are rendered with `/` on every platform, while local paths keep their native separator.

## Mounted volumes

`volumes::list_volumes` reads the platform mount table; `list_volumes_with_disks` adds the physical disk identity the home screen groups by. A desktop watcher polls the cheap listing, waits for a burst of container mounts to settle, and emits `volumes-changed` with the mounts that appeared or left. The interface refreshes its volume list and announces the change, so attaching or ejecting a disk needs no reload.

## Dust Index

A persistent tree under `search/index/`, built with the same scanner over configured roots. Search iterates names/metadata with the ASCII mask prefilter and query parser. Content search is not implemented. Index builds run in a background thread with progress events. When `index_auto_sync` is enabled, a recursive filesystem watcher reconciles changed directories into the in-memory tree, flushes dirty changes on a conservative debounce and on exit, applies Cleanup removals directly, and runs a non-disruptive catch-up sync after launch if the index is older than 24 hours.

## Quick Search

The global search shortcut summons a floating panel rather than the main window. `features/search/panel.rs` opens it without bringing the main window forward and searches the Dust Index only. Actions that need the app are handed to the main window. `dustbunny --quick-search` toggles the panel; on Wayland that command is what the user binds, since no app can grab a global key there.

## Applications

`apps.rs` inventories installed applications through a platform profile (`AppEnvironment`), so macOS bundles, Windows installs, and Linux desktop entries are exercised with synthetic tables in tests. Companion paths match a bundle id on component boundaries, a package id, or an installer-derived folder name and are selected by default; looser matches are listed unselected for review. Uninstall and reset plans go through the same cleanup validation and Trash-first execution as the Cleanup page.

## System status

`system_status/` reads the computer for the System status page. The page pulls (`system_status_live` every 2 s, `system_status_storage` every 30 s), so nothing samples once it unmounts, and both calls return nothing without sampling while the window is hidden or minimised. One `LiveSampler` lives in the service state because rates need the previous sample; a new page visit (a new `session` id) or a pause over 10 s discards that baseline, and the rates read `measuring` until the next sample. Disk and battery are a separate request because a dead network mount can block the volume list. Disk activity is a live rate for the whole physical disk that holds the home folder, over all its partitions (`home_disk.rs`); finding that disk gives up after 500 ms for the same reason. The page puts the free space, its details and the cleanup button on the Disk activity card, and shows a Disk space card only without an activity reading; the tray panel shows both. A computer without a battery also gets a Drive health card for the home drive, from the readings Home already keeps (`disk_health.rs`, five-minute cache); it stays away when the drive reports nothing or the drive health setting is off. Leaving or hiding the page calls `system_status_release`, which closes the sensors. On Linux a graphics card that is idle and may power down is read at most every 30 s, and NVML closes meanwhile. Low-disk problems are reported once per pool of shared free space (`storage_pool.rs`).

Each reading is `measuring`, `ready`, or `unavailable`. Core cards always show; a hardware card is absent, and hidden, when its sensor was missing at the start of the visit, and a later failure reads `unavailable` in place. Low disk space uses the alert threshold in `low_disk.rs`; a busy processor or low memory must last 30 s before it is reported.

Windows keeps the fans on the main board behind a kernel driver and administrator rights, so `sensors/hardware_monitor.rs` asks LibreHardwareMonitor instead: a `GET` of `/data.json` at `127.0.0.1:8085`, that app's default address, with each sample. It answers only while the app runs with its web server on and without a password. No answer is asked for again after 10 s. Connectors that never saw a fan turn are left out, and graphics card fans still come from the card's own driver.

On Windows `disk_health.rs` reads an NVMe drive's own health log through `IOCTL_STORAGE_QUERY_PROPERTY`, on a handle opened for no access, which a standard user may do. `Get-PhysicalDisk` still gives its verdict, and the worse of the two counts. Its reliability counters need administrator rights, so other drives only report that verdict.

| Reading               | macOS                                         | Windows                             | Linux                     |
| --------------------- | --------------------------------------------- | ----------------------------------- | ------------------------- |
| Battery               | IOKit power sources                           | `GetSystemPowerStatus`              | `/sys/class/power_supply` |
| Disk activity         | IOKit block storage statistics                | `IOCTL_DISK_PERFORMANCE`, whole disk | `/proc/diskstats`         |
| Graphics use          | `IOAccelerator` statistics (undocumented)     | PDH `GPU Engine` counters           | `gpu_busy_percent`, NVML  |
| Processor temperature | HID sensors through `sysinfo` (undocumented)  | None without a kernel driver        | `hwmon`                   |
| Graphics temperature  | HID sensors where the chip names them         | `D3DKMT_ADAPTER_PERFDATA`           | `hwmon`, NVML             |
| Fans                  | `AppleSMC`, read commands only (undocumented) | NVML or `D3DKMT_ADAPTER_PERFDATA` (GPU), LibreHardwareMonitor (the rest) | `hwmon`                   |
| Graphics use of an app | Not read, column hidden | PDH `GPU Engine` counters | Not read, column hidden |
| Network use of an app | Not read, column hidden | `ProcessEnergyValues` (undocumented), not for services | Not read, column hidden |

## Dev & AI runtimes

`runtimes/` probes local AI model stores, container engines, Xcode, and package-manager caches concurrently and skips any tool that is not installed. A probe answers from `runtimes/size-cache.json` first; a background pass measures unknown stores and emits `runtimes-updated`, and a plan waits for a fully sized probe. Each item is bound server-side to a typed operation, so a plan names items by id only: file removals are validated against the item's own store root and land in the Trash, and tool-owned state is released through the tool's own allowlisted command. The project artifact sweeper is a manual scan with live progress.

## OS debloating

The System Optimization page shares one pipeline between macOS, Windows, and systemd-based Linux while keeping the system calls separate. `debloat::detect` classifies the host and refuses unsupported versions; the platform catalog is chosen from that result, so one platform's entries never appear on another. Each catalog is a closed list of typed operations (launchd, defaults, Spotlight, registry, Appx, service, scheduled task, startup entry) validated against a protected-subsystem deny list before it can be planned.

A plan captures the current state, rejects unavailable or unverified entries, and returns a short-lived token. Applying re-probes the system, refuses high-risk or app-removal selections without explicit consent, writes the first-seen original state to `debloat/baseline.json`, and only then runs the platform executor. Executors translate the allowlisted operations into launchctl/defaults/mdutil calls (through one administrator prompt), generated PowerShell run from the app data directory, or systemctl/gsettings/flatpak calls elevated through `pkexec`. Every step is verified against the live state before it is reported.

`debloat/history.jsonl` records every apply and restore with the captured before/after state. Restoring uses that state rather than assuming a default, and Restore All replays the saved baselines. Only one debloat run may execute at a time; progress is streamed over `debloat-progress`.

Cleaning orphaned startup entries moves definition files to the Trash. A Windows entry is a `Run` registry value, so its exact type and bytes are first written to `startup-backups/startup-<time>.reg` in the data directory, and the value is deleted only once that file is on disk; importing the file restores it. An entry whose program is on a network share or a disconnected drive is reported and left in place.

## Cleanup safety

Category detection is a tree walk. Duplicate detection adds a bounded content pass on top of it: regular files of at least 64 KiB are grouped by size, pre-filtered with head and tail BLAKE3 samples, and confirmed with a multi-threaded full-file BLAKE3 hash. The pass stops at a file and byte budget and reports when it did, so opening the panel never becomes a full-disk read. One copy per duplicate group is kept, and a file that is redundant and also a large, old, or downloaded file moves to the duplicate category. The panel shows one expandable row per duplicate group, with local type filters and name/path search; the extra copies are left unselected until the user picks them, and the kept copy stays listed alongside them. Deleting every copy takes an explicit choice, and the review dialog warns about it. Duplicate entries merge on top of the structural item cap, so a scan that already holds 2500 structural items still surfaces its redundant copies, and a partial content pass leaves an empty duplicate category with its truncation note. A scan root named `Downloads` counts as a downloads root for the old-download category. Old files need a one-year age and a 10 MiB floor.

Detection is platform-profiled through `cleanup_env`. Each desktop supplies the root kinds that hold caches, app data, logs, models, and developer stores, plus the name tables and installed-app catalog. macOS enumerates `.app` bundles and their `Info.plist`; Linux reads `.desktop` files, Flatpak ids, and Snap desktop entries; Windows uses Start Menu shortcuts, `%LOCALAPPDATA%\Programs`, Program Files folders, and UWP package directories. Standard cache roots (macOS `~/Library/Caches`, Linux `$XDG_CACHE_HOME`) are emitted one child per app, so AI tools, system caches, and leftovers can be identified; support roots classify app-data children and descend only into cache-like AI children. Exact roots cover model directories, diagnostics, shader/error caches, and known developer stores.

App leftovers are review-only and require a readable catalog, a 30-day age, an app-shaped name, and no matching installed app; when the catalog cannot be read, no leftovers are reported. System data covers user-profile system caches and diagnostics, not OS-owned paths, restore points, or local snapshots. The structural walk, preview validation, and deletion path are unchanged: new categories still go through the same plan nonce and protected-path checks, and the duplicate pass keeps skipping cache roots because the name-only `classify_existing` still matches them.

Plans are generated in Rust, stored with a nonce, revalidated at execution, restricted to scan roots, and checked against protected system locations and the app data directory. Trash is the default; permanent deletion requires an explicit confirmation plus the nonce. Parent/child overlaps are collapsed. Executed work is appended to `cleanup/journal.jsonl` with its delete mode, so trashed bytes are never counted as reclaimed.

The Cleanup page starts its own smart scan instead of reusing a History record: an in-memory home-folder (or chosen-folder) scan with hidden entries included and live monitoring off. It is not written to History, so opening Cleanup never depends on the latest run; a new smart scan releases the previous session-only tree through `scan_release` once the new one has started. Execution resolves its scope from the saved record when one exists, otherwise from the live prepared scan, so preview and execution validate the same roots. The Cleanup tab inside a scan keeps using the scan already loaded in memory.
