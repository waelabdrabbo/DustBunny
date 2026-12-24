# CLI

The same `dustbunny` binary runs the GUI and the CLI. When the first argument is a known subcommand, the interface is never initialized, so scans work on a headless machine.

## Commands

```text
dustbunny [open <scan-id|path>]      open the GUI (live scan, recorded path, or a path)
dustbunny scan <path>...             scan without a window
dustbunny history                    saved scans
dustbunny coverage <scan|latest>     coverage report
dustbunny diff <base> <target>       comparison
dustbunny search <query>             search a scan or the Dust Index
dustbunny clean                      review and remove cleanup candidates
dustbunny index <build|status|rebuild|update|clear|pause|resume>
dustbunny completions <shell>
dustbunny info
```

Remote scans are desktop-only in this release: `scan` accepts local paths. The shared history still lists remote records, and the app can reconnect to them.

Global flags: `--data-dir <DIR>`, `--no-color`. Machine output is available with `--json` on every command that returns data.

## Examples

```bash
dustbunny scan ~/Projects --depth 2 --top 5
dustbunny scan / --json --no-save > report.json
dustbunny history --limit 10
dustbunny coverage latest --issues 25
dustbunny diff 01a18... 01a19... --top 20
dustbunny search "report ext:pdf size:>1mb" --source scan
dustbunny index build ~/Developer ~/Downloads
dustbunny search "node_modules" --source index --limit 50
dustbunny clean --category developer_artifacts --dry-run
dustbunny clean --category caches --trash --yes
dustbunny clean --category duplicates --dry-run
dustbunny clean --category old_files --trash --yes
dustbunny clean --path ~/Downloads/old.iso --delete --yes
```

`scan` saves a snapshot by default so the scan appears in History; use `--no-save` for throwaway scripts. CLI scans keep `tree.bin`, but the desktop app drops persisted trees when it opens the same data dir and keeps the history numbers; use a separate `--data-dir` for a CLI-only store. `open <scan-id>` opens live results when the snapshot kept its tree; a history record opens as a fresh scan of its recorded path (or the History page when it has several roots). `clean` is dry-run unless `--trash` or `--delete` is supplied. Destructive commands additionally require `--yes` when non-interactive.

## Exit codes

| Code | Meaning                                                 |
| ---- | ------------------------------------------------------- |
| 0    | success                                                 |
| 1    | I/O or internal failure (also partial cleanup failures) |
| 2    | usage or invalid path/format                            |
| 3    | not found / no index / no snapshot                      |
| 4    | permission denied                                       |
| 5    | refused by cleanup safety                               |
| 6    | canceled                                                |
| 7    | index/resource busy                                     |

## JSON

All JSON responses use:

```json
{
  "schema_version": 1,
  "command": "scan",
  "ok": true,
  "data": {}
}
```

Errors include a code and message on stderr; stdout stays machine-readable. Scan JSON contains the scan ID, totals, coverage, and a depth-limited tree. Search results distinguish the source (`scan` or `index`). Cleanup JSON contains the reviewed plan and per-item failures.

## Search syntax

Fuzzy name terms, `"quoted phrases"`, `'exact-case`, `ext:rs,ts`, `type:file|dir|image|video|audio|archive|code`, `size:>10mb`, `mtime:<7d`, `path:glob`, `in:/path`, `name:`, `case:exact`, and `!exclusion`.

## Data

`--data-dir` (or `DUSTBUNNY_DATA_DIR`) overrides the platform data directory shared with the GUI. Concurrent CLI/GUI index writes are not coordinated by a lock yet; avoid rebuilding the index while the desktop app is indexing.
