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
  The growth report counts only the part above that entry and marks the figure
  as a minimum. It skips runs whose options or readable folders differ.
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

Snapshot format 3 adds the `local_snapshots`, `purgeable`, and `system_reserve` hidden kinds, the coverage `space` block (`purgeable_bytes`, `snapshots_bytes`, `snapshots`), and `purgeable_bytes` on each volume. Older records load unchanged because the additions default; older builds cannot read the new hidden kinds, so they reject format 3 records rather than mis-bucket that space. The tree encoding stays at format 1.

## Settings

`data/settings.json` with a format version and defaults for missing fields.

## Space history

`data/space/history.json` with a format version and one sample per volume per
hour: timestamp, volume id, mount, name, total bytes, and free bytes. Samples
older than 90 days are dropped on the next write, and each volume keeps at most
2400 samples. A linear fit over the last 14 days gives the daily growth rate and,
when free space is shrinking, the projected fill day. Volumes need readings
spanning at least a day before a forecast names a date; a change smaller than
0.5% of the volume or 32 MiB reads as stable.

## Alerts state

`data/alerts-state.json` with a format version, the last notification time and
free-space reading per volume, the last maintenance reminder, and the daily
cooldown records for growth and forecast alerts. It keeps the
low-disk alerts to one per volume per day and resets a volume only after its
free space recovers above the threshold plus hysteresis, so a drive hovering at
the line does not notify repeatedly. A corrupt or newer file is replaced with
the default state; the file is rewritten atomically like the settings.

## Cleanup journal

`data/cleanup/journal.jsonl` — append-only JSON lines containing timestamp, scan ID, plan token, selected items, delete mode (`trash` or `permanent`), removed/failed counts, affected bytes, and failures. No file contents are stored. Bytes are summed per mode so a Trash-mode run never reads as reclaimed space; lines written before the field existed stay in a separate unknown bucket. Dev & AI runtime cleanups append with `category: "runtime_cleanup"`, one line per mode: steps that moved files to the Trash write `mode: "trash"`, and steps run by the owning tool (`docker … prune`, `xcrun simctl …`, `ollama rm`, `pnpm store prune`) write `mode: "permanent"` because those tools free the space directly. Each item’s `path` is the trashed path or the command that ran, and `allocated` is the bytes that step reclaimed.

An application uninstall or reset writes one entry here with a top-level `category` of `app_uninstall` or `app_reset`; entries without the field are ordinary cleanup sessions, so the activity and history views keep counting both. Older entries carry no `mode`, and pro cleanups without an item list store their label in `scan_id` (for example `apps_leftovers`, `project_artifacts`, `reclaim_archive`, or `rule:<id>`).

Impact receipts are derived from the journal on demand and are not persisted. Items are attributed to their own category, falling back to the entry category, the known `scan_id` labels, or `other`. A path cleaned more than once is listed as a refill with the median days between cleanups, and paths are checked for presence when the receipts are read.

## Live updates

History records rewrite `meta.json` on a debounce to keep the live counters and their timestamp current; the recorded totals and catalog do not change. Snapshots that keep a tree (CLI) also rewrite `tree.bin`, and the CLI's clean rewrites their rolled-up numbers with it. Future versions can add an append-only live journal for crash replay without changing the public command surface.

## Application inventory

The Applications view derives the installed-app inventory and its companion paths on demand; it persists none of it.

- macOS: `.app` bundles at depth 1–2 under `/Applications` and `~/Applications` (`/System/Applications` is excluded), with `Contents/Info.plist` supplying the bundle id, display name, and short version. Companion paths are exact matches under `~/Library`: `Application Support/<bundle id>`, `Caches/<bundle id>`, `Containers/<bundle id>`, `Group Containers/<name>`, `Preferences/<bundle id>.plist`, `Saved Application State/<bundle id>.savedState`, `Logs/<bundle name>`, `LaunchAgents/<bundle id>.plist` (plus plist stems that start with the id), `HTTPStorages/<bundle id>`, and `WebKit/<bundle id>`. A group container named for two installed bundle ids is marked risky, unchecked, and lists the other apps. Last-used comes from `mdls kMDItemLastUsedDate`; a missing or unreadable stamp stays empty.
- Windows: the inventory is read-only `reg.exe query` output for the HKLM and HKCU uninstall keys (including `WOW6432Node`) plus MSIX package directories under `%LOCALAPPDATA%\Packages`. Companion folders in `%APPDATA%`, `%LOCALAPPDATA%`, and `%PROGRAMDATA%` only match exact installer-derived names; Start Menu `.lnk` files are not treated as leftovers. This version deliberately does not launch vendor uninstallers or request elevation: an executed uninstall trashes the recorded install directory and the matched data through the same validated, Trash-first cleanup path, so a system-wide install that the cleanup safety rules protect is refused rather than elevated.
- Linux: `.desktop` entries from the standard and Flatpak export application directories, Flatpak app ids under the Flatpak app roots and `~/.var/app`, and snap directories under `~/snap`. The XDG cache, config, data, and state roots are matched by exact app id or name.

A plan token is kept in memory only and is single use. Execution re-loads the app record, refuses a protected or running application, and validates every selected path through `cleanup::validate_path_for_cleanup` against the platform's data roots plus the bundle's parent directory before anything moves to the Trash.
