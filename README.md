<div align="center">

<img src="crates/dustbunny-gpui/icons/128x128@2x.png" alt="DustBunny app icon" width="128" height="128">

# DustBunny

[![Latest release](https://img.shields.io/github/v/release/waelabdrabbo/DustBunny?label=release)](https://github.com/waelabdrabbo/DustBunny/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/waelabdrabbo/DustBunny/total)](https://github.com/waelabdrabbo/DustBunny/releases)
[![macOS](https://img.shields.io/badge/macOS-Download%20.dmg-000000?logo=apple&logoColor=white)](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-macos-universal.dmg)
[![Windows](https://img.shields.io/badge/Windows-Download%20.exe-0078D4?logo=windows&logoColor=white)](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-windows-x64-setup.exe)
[![Linux AppImage](https://img.shields.io/badge/Linux-AppImage-FCC624?logo=linux&logoColor=black)](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-x86_64.AppImage)
[![Linux .deb](https://img.shields.io/badge/Linux-.deb-FCC624?logo=debian&logoColor=black)](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-linux-amd64.deb)
[![Sponsor](https://img.shields.io/badge/Sponsor-GitHub-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/waelabdrabbo)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-FF5E5B?logo=kofi&logoColor=white)](https://ko-fi.com/waelabdrabbo)

</div>

A local-first desktop toolkit for your disk and system on macOS, Windows, and Linux: explore storage, search every file, track changes over time, manage apps and developer runtimes, and tune the OS with undo. Built natively in **Rust** with **[GPUI](https://www.gpui.rs)**.

DustBunny brings these jobs into one app:

- **Explore** any disk, folder, SSH server, or cloud drive as a sunburst, treemap, table, or columns, kept live on local disks as files change.
- **Search** file names and metadata across the whole computer from a global shortcut.
- **Compare** scans over time, with coverage that explains what could not be measured.
- **Manage** applications, startup items, AI models, containers, Xcode data, and package caches.
- **Optimize** macOS, Windows, and Linux with tweaks that record the original state and can be restored.
- **Clean up** through a reviewed, Trash-first workflow.

![DustBunny scan view](docs/screenshots/scan-sunburst.png)

## Features

### Scanning and exploring

- **Fast, cancellable scans** with a compact mutable tree, on-disk allocation sizes, hardlink dedupe, symlink and mount safety, and coverage tracking.
- **Administrator scans** — scan with administrator rights, from a drive on the home screen or from a finished scan, to measure folders a normal scan cannot read. A whole NTFS drive is read straight from its file table, which takes seconds.
- **Home disk cards** group partitions by physical disk, follow attached and ejected volumes without a reload, show a disk-full forecast when free space is shrinking, and open read-only S.M.A.R.T. health on macOS NVMe drives.
- **Sunburst and treemap** exploration on a canvas renderer, with drill-down, breadcrumbs, top-N grouping, animated transitions, keyboard controls, and an accessible ledger. **Table**, **columns**, and **extension** views share the same inspector and filter.
- **Live scan tree** — add, remove, rename, or resize files while the app is open and the chart, totals, ledgers, search results, and coverage update without a rescan. A Live updates switch pauses and resumes the watcher.
- **Results / Coverage / History / Cleanup** on every scan. Coverage distinguishes scope completeness from volume coverage and explains denied folders, skipped mounts, exclusions, snapshots and purgeable space, and confidence.
- **History comparison** with added/removed/changed counts, scope and coverage warnings, trend sparklines, a per-location "What grew?" digest that names the most specific folders that explain the growth, and a bounded list of the biggest changes. Whole locations or single runs can be deleted from History.
- **Exports** of a scan to CSV, JSON, or Markdown, and non-destructive reclaim (verified move, `.zip`/`.tar.zst` archive, cloud local-copy eviction).
- **Remote scans** — connect to an SSH server over SFTP, or to Google Drive, OneDrive, Dropbox, S3, WebDAV, and other providers through rclone. Remote runs are read-only, point-in-time, and appear in History with a source badge; passwords and cloud tokens are never stored by DustBunny.

### Search

- **Dust Index** — a persistent local name/metadata index for whole-computer search, with optional live sync. Build it for any set of roots and reopen it without rebuilding.
- **Quick Search** — the global shortcut summons a floating search panel over the Dust Index without bringing the main window forward (a non-activating panel on macOS).

### Cleaning up

- **Standalone smart cleanup** that scans the home folder (or a chosen folder) for developer and AI tool caches, app caches and logs, uninstalled-app leftovers, system data, temporary and log files, installers, old downloads, duplicates, and large files. Duplicates are confirmed with full-file BLAKE3 hashes and grouped with a keep rule. Browser, mail and messages, and iOS backup cleaners, a Trash browser, and Trash-first folder hygiene rules sit beside it. Review and preflight come first, OS Trash is the default, permanent deletion sits behind a typed confirmation, and every execution lands in a local journal. **Impact receipts** fold that journal into lifetime space freed by category and flag paths that keep refilling, with one-click ignore. History and receipts scope themselves to the scanned folder they were opened from.
- **Applications** — an installed-app inventory with native icons and footprint sizes, reviewed uninstall and reset plans that find each app's companion files, orphaned leftovers, and Login Items, LaunchAgents, and app extensions.
- **Dev & AI runtimes** — local AI model stores, container engines, Xcode data, and package-manager caches, grouped by tool with cached sizes measured in the background, plus a project artifact sweeper for `node_modules`, `target/`, `.venv`, and other build output. Tool-owned state is released through the tool's own command.
- **System status** — processor, memory, disk space, and network activity at a glance, with battery, graphics, disk activity, temperature, and fans where the computer reports them without administrator rights (processor and case fans on Windows come from LibreHardwareMonitor while its web server runs), one plain sentence naming a current problem, and the top processes. Read-only, and sampled only while the page or the tray overview is on screen.
- **System Optimization** for macOS 13+, Windows 10/11, and systemd-based Linux. The page detects the host version and architecture, loads only that platform's catalog, verifies every tweak against the live system, and refuses protected security, update, and networking services. Essential, Balanced, and Aggressive presets are cumulative and opt-in; high-risk and app-removal changes need explicit consent. Every change captures its original state first, is written to a local history, and can be restored individually or all at once. Startup items are managed on the same page.

### App

- **CLI** for scanning, history, coverage, diff, export, search (scan and index), cleanup, apps, runtimes, debloat, snapshots, index management, completions, and info.
- **Full RTL UI** with Arabic (including bidi path isolation, mirrored chrome, and RTL-aware charts) and English. Locale files are ready for additional languages.
- **Native desktop chrome** — light and dark themes, native menus, a tray icon that opens a live system overview, with free-space readout, fill forecast and disk-space alerts, Quick Look previews, and keyboard shortcuts.
- **Offline Help** with contextual troubleshooting, and **signed self-update** from the release feed.
- **Local-first by default**: no telemetry, analytics, or remote content. Update checks, an SSH server you choose, and the `rclone` process you configure are the only network callers. See [remote scanning](docs/remote-scanning.md) for setup and limits.

## Screens

|                                                      |                                                         |
| ---------------------------------------------------- | ------------------------------------------------------- |
| ![Home](docs/screenshots/home.png)                   | ![Search](docs/screenshots/search.png)                  |
| ![Cleanup](docs/screenshots/cleanup.png)             | ![Compare](docs/screenshots/compare.png)                |
| ![Applications](docs/screenshots/apps.png)           | ![Dev & AI runtimes](docs/screenshots/runtimes.png)     |
| ![System Optimization](docs/screenshots/debloat.png) | ![Coverage](docs/screenshots/coverage.png)              |
| ![Scan table view](docs/screenshots/scan-table.png)  | ![Arabic RTL treemap](docs/screenshots/rtl-treemap.png) |

## Download

Get the latest build from the [Releases page](https://github.com/waelabdrabbo/DustBunny/releases/latest):

| Platform                      | Download                                                                                                                                                                                                        |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS (Apple silicon & Intel) | [DustBunny-macos-universal.dmg](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-macos-universal.dmg)                                                                               |
| Windows 10/11 (x64)           | [DustBunny-windows-x64-setup.exe](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-windows-x64-setup.exe)                                                                           |
| Linux (x64)                   | [AppImage](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-x86_64.AppImage) · [.deb](https://github.com/waelabdrabbo/DustBunny/releases/latest/download/DustBunny-linux-amd64.deb) |

Installed copies update themselves through the signed updater.

## Build and run

Prerequisites: Rust stable (edition 2024) and your platform's native build tools: Xcode command-line tools, Visual Studio Build Tools with a Windows 11 SDK, or on Linux `libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`. Cloud-drive scans additionally use the external `rclone` binary; SSH scans have no external dependency.

```bash
cargo run -p dustbunny-gpui       # desktop app
```

To see interface edits in the running app, install the Dioxus CLI in the version `gpui` pins (`dioxus-cli` 0.7.10) and serve the launcher package:

```bash
dx serve --hot-patch --desktop -p dustbunny-dev --features hot-reload
```

On Windows, run the script below instead. The released CLI crashes the app on the first edit there, so the first run builds a patched copy into `~/.dustbunny/dx-hot-reload` and leaves an installed `dx` alone. Quit DustBunny first, or set `DUSTBUNNY_DATA_DIR` to another folder: a second copy on the same data hands over to the running one and closes.

```powershell
.\scripts\hot-reload.ps1
```

CLI:

```bash
cargo run -p dustbunny-cli --bin dustbunny-cli -- scan ~/Projects --depth 2 --top 5
# or, once the app binary is built:
./target/debug/dustbunny-gpui scan ~/Projects
```

The app and CLI share `DUSTBUNNY_DATA_DIR` (defaults to the platform application-support directory). Scans are stored under `scans/`, the index under `search/index/`, and cleanup journals under `cleanup/`.

Useful checks:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

> In this environment Cargo's home is redirected to the workspace-local `.cargo-home` so the sandboxed build can write its registry cache. That directory is ignored by Git. On a normal developer machine use the default Cargo home.

## CLI examples

```bash
dustbunny scan ~/Downloads --depth 2 --top 8
dustbunny scan / --json --no-save
dustbunny history --limit 10
dustbunny coverage latest --issues 20
dustbunny diff <base-scan> <target-scan> --top 20
dustbunny search "report ext:pdf size:>1mb" --source scan
dustbunny index build ~/Projects
dustbunny search "node_modules" --source index
dustbunny clean --category developer_artifacts --dry-run
dustbunny clean --category developer_artifacts --delete --yes
dustbunny export latest --format md -o report.md
dustbunny apps list --sort unused
dustbunny runtimes list
dustbunny debloat apply --preset essential --dry-run
dustbunny snapshots list
dustbunny completions zsh
```

Search syntax supports fuzzy name terms, quoted phrases, `ext:`, `type:`, `size:`, `mtime:`, `in:`, `path:`, `name:`, `case:exact`, and `!` exclusions. Unknown terms are treated as names.

## Self-update

The updater public key is committed in `crates/dustbunny-gpui/src/services/updater.rs`. The endpoint, set in the same file, points at this repository's GitHub Releases `latest.json`. The private key was generated outside the repository at `~/.dustbunny/updater.key` for this workspace and must be stored in `UPDATE_SIGNING_KEY` (and its password if used) in CI. See [docs/updates.md](docs/updates.md).

macOS production updates require a signed/notarized app; unsigned local builds can be blocked by Gatekeeper. Linux AppImage updates in place; deb/rpm installs may require elevation. Windows per-user NSIS installs are the smoothest update path.

## Data and privacy

- Scan history: `meta.json` + `coverage.json` per finished run. App scans stay in memory and keep no tree; CLI scans may add `tree.bin`. Live updates record their own counters and leave the measurement the scan took alone.
- Dust Index: `search/index/meta.json` + `tree.bin`.
- Cleanup plans are short-lived in memory; executed operations are appended to `cleanup/journal.jsonl`.
- No telemetry, analytics, or remote content. The updater is the only automatic network caller. SSH and cloud scans contact only the host or provider you select, and remote runs never download file contents or delete remote files.
- Remote credentials: passwords and key passphrases are memory-only; SSH host keys are verified against `~/.ssh/known_hosts`; cloud tokens remain in rclone's own config, not DustBunny's data directory.

## Limitations

- Search matches names, paths, and metadata across the Dust Index and the active scan; file contents are not searched.
- The Dust Index stays in sync only while the app runs (live sync is on by default). Changes made while it is closed are caught up after launch when the index is more than a day old, or by a manual refresh or rebuild; there is no background daemon.
- Remote scans are desktop-only: the CLI still accepts local paths. SSH needs the `sftp` subsystem and reads `HostName`, `User`, `Port`, and `IdentityFile` from `~/.ssh/config`, but not `ProxyJump` or `Match` blocks. Cloud providers are the ones rclone supports and require rclone installed and configured.
- On Wayland no app can register a global shortcut; bind `dustbunny --quick-search` in the desktop environment instead.
- System Optimization on Linux needs systemd; other init systems get no tweaks.
- Only English and Arabic are translated; the localization pipeline and full RTL layout are ready for more.
- Releases are signed and notarized in CI once the repository secrets are set; see [docs/releasing.md](docs/releasing.md).
- CI builds the app and runs its tests on macOS, Windows, and Linux, but no GUI automation drives the running app.

## Support DustBunny

DustBunny is free, local-first, and has no ads or telemetry. If you find it useful, you can support its development:

- [Sponsor on GitHub](https://github.com/sponsors/waelabdrabbo) — monthly or one-time
- [Buy me a coffee on Ko-fi](https://ko-fi.com/waelabdrabbo) — one-time tips, no account needed

## License

MIT. See [LICENSE](LICENSE).
