# DustBunny

A cross-platform disk analyzer, cleaner, and whole-disk search index built with **Rust + Tauri 2** and **React + TypeScript**.

DustBunny shows where disk space actually goes with a sunburst or treemap, keeps the active scan live as files change, records every scan with coverage and history, and lets you clean up through a reviewed Trash-first workflow.

![DustBunny scan view](docs/screenshots/scan-sunburst.png)

## Features

- **Fast, cancellable scans** with a compact mutable tree, on-disk allocation sizes, hardlink dedupe, symlink and mount safety, and coverage tracking.
- **Sunburst and treemap** exploration on a canvas renderer, with drill-down, breadcrumbs, top-N grouping, keyboard controls, and an accessible ledger.
- **Live scan tree** — add, remove, rename, or resize files while the app is open and the chart, totals, ledgers, search results, and coverage update without a rescan. A watcher-health chip exposes pause/resume and catch-up.
- **Results / Coverage / History / Cleanup** on every scan. Coverage distinguishes scope completeness from volume coverage and explains denied folders, skipped mounts, exclusions, and confidence.
- **History comparison** with added/removed/changed counts, scope and coverage warnings, and a bounded list of the biggest changes.
- **Standalone smart cleanup** that scans the home folder (or a chosen folder) for developer and AI tool caches, app caches and logs, uninstalled-app leftovers, system data, temporary and log files, old downloads, duplicates, and large files. Cache roots are listed per app on macOS and Linux; app-leftover detection is conservative and fails closed when the installed-app catalog is unavailable. The page runs its own session-only scan, so it never depends on a recent History run; the Cleanup tab inside a scan keeps the same panel. Review and preflight come first, OS Trash is the default, permanent deletion sits behind a typed confirmation, and every execution lands in a local journal.
- **OS debloating** for macOS and Windows 11. The page detects the host version and architecture, loads only that platform's catalog, verifies every tweak against the live system, and refuses protected security, update, and networking services. Essential, Balanced, and Aggressive presets are cumulative and opt-in; high-risk and app-removal changes need explicit consent. Every change captures its original state first, is written to a local history, and can be restored individually or all at once. Dry-run review and streamed progress are built in.
- **Remote scans** — connect to an SSH server over SFTP, or to Google Drive, OneDrive, Dropbox, S3, WebDAV, and other providers through rclone. Remote runs are read-only, point-in-time, and appear in History with a source badge; passwords and cloud tokens are never stored by DustBunny.
- **Dust Index** — a persistent local name/metadata index for whole-computer search. Build it for any set of roots, search from anywhere, and reopen it without rebuilding. Content search is not enabled in this build.
- **CLI** for scanning, history, coverage, diff, search (scan and index), cleanup, index management, completions, and info.
- **Full RTL UI** with Arabic (including bidi path isolation, logical CSS, mirrored chrome, and RTL-aware charts) and English. Locale files are ready for additional languages.
- **Keyboard shortcuts** and an offline Help center with contextual troubleshooting.
- **Signed self-update** plumbing (Tauri updater) with a configurable release feed.
- **Local-first by default**: no telemetry, analytics, or remote content. Update checks, an SSH server you choose, and the `rclone` process you configure are the only network callers. See [remote scanning](docs/remote-scanning.md) for setup and limits.

## Screens

|                                            |                                                         |
| ------------------------------------------ | ------------------------------------------------------- |
| ![Home](docs/screenshots/home.png)         | ![Search](docs/screenshots/search.png)                  |
| ![Cleanup](docs/screenshots/cleanup.png)   | ![Compare](docs/screenshots/compare.png)                |
| ![Coverage](docs/screenshots/coverage.png) | ![Arabic RTL treemap](docs/screenshots/rtl-treemap.png) |

## Build and run

Prerequisites: Rust stable (edition 2024), Node.js 24+, pnpm 12+, and the platform Tauri prerequisites. Cloud-drive scans additionally use the external `rclone` binary; SSH scans have no external dependency.

```bash
pnpm install
pnpm tauri:dev       # desktop app
pnpm dev             # frontend only (the scanner API is unavailable in a plain browser)
```

CLI:

```bash
cargo run -p dustbunny-cli --bin dustbunny-cli -- scan ~/Projects --depth 2 --top 5
# or, once the app binary is built:
./target/debug/dustbunny scan ~/Projects
```

The app and CLI share `DUSTBUNNY_DATA_DIR` (defaults to the platform application-support directory). Scans are stored under `scans/`, the index under `search/index/`, and cleanup journals under `cleanup/`.

Useful checks:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm typecheck && pnpm lint && pnpm test && pnpm i18n:check && pnpm rtl:check && pnpm format:check && pnpm build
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
dustbunny completions zsh
```

Search syntax supports fuzzy name terms, quoted phrases, `ext:`, `type:`, `size:`, `mtime:`, `in:`, `path:`, `name:`, `case:exact`, and `!` exclusions. Unknown terms are treated as names.

## Self-update

The updater public key is committed in `src-tauri/tauri.conf.json`. The endpoint currently points at this repository's GitHub Releases `latest.json`; set it to your release feed, then publish signed updater artifacts. The private key was generated outside the repository at `~/.tauri/dustbunny-updater.key` for this workspace and must be stored in `TAURI_SIGNING_PRIVATE_KEY` (and its password if used) in CI. See [docs/updates.md](docs/updates.md).

macOS production updates require a signed/notarized app; unsigned local builds can be blocked by Gatekeeper. Linux AppImage updates in place; deb/rpm installs may require elevation. Windows per-user NSIS installs are the smoothest update path.

## Data and privacy

- Scan history: `meta.json` + `coverage.json` per finished run. App scans stay in memory and keep no tree; CLI scans may add `tree.bin`. Live updates record their own counters and leave the measurement the scan took alone.
- Dust Index: `search/index/meta.json` + `tree.bin`.
- Cleanup plans are short-lived in memory; executed operations are appended to `cleanup/journal.jsonl`.
- No telemetry, analytics, or remote content. The updater is the only automatic network caller. SSH and cloud scans contact only the host or provider you select, and remote runs never download file contents or delete remote files.
- Remote credentials: passwords and key passphrases are memory-only; SSH host keys are verified against `~/.ssh/known_hosts`; cloud tokens remain in rclone's own config, not DustBunny's data directory.

## Limitations

- Dust Index content search is not in this build; name/path/metadata search works across the index and the active scan.
- The Dust Index is refreshed manually (or via a rebuild); it does not run as an always-on daemon and does not yet carry its own watcher.
- Remote scans are desktop-only: the CLI still accepts local paths. SSH supports direct SFTP connections (not `~/.ssh/config` aliases or ProxyJump), and shell-only servers are unsupported. Cloud providers are the ones rclone supports and require rclone installed and configured.
- Additional LTR locales are not translated yet; the localization pipeline and full RTL layout are in place with English and Arabic.
- Bundle signing/notarization is a release-ops task; CI wiring is provided but secrets are required.
- macOS was the only platform GUI-tested in this session. Windows/Linux are covered by CI builds where available.

## License

MIT. See [LICENSE](LICENSE).

FSearch (MIT) inspired the query model and index vocabulary; DustBunny does not link to or vendor FSearch.
