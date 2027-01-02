# Testing

## Automated

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Rust tests cover tree aggregation, scanner fixtures, permission denial, hardlink dedupe, snapshot round-trip, search parsing/filtering/fuzzy, diff totals, cleanup detection/safety, and index persistence. The desktop app's tests cover formatting, the copy standard in both languages, plural forms and RTL direction, theme contrast, chart layout and hit maths, and whole pages driven through `gpui`'s test window.

## Performance benchmarks

Scan, search, store, and cleanup performance is tracked by two harnesses.

```bash
# In-memory micro-benchmarks: search, store round trip, catalog, cleanup walks.
cargo bench -p dustbunny-core               # all cases
cargo bench -p dustbunny-core -- search     # one group
cargo bench -p dustbunny-core -- --json     # machine-readable lines

# End-to-end release CLI: scan with/without save, broad and narrow search, index.
scripts/perf/bench.sh --compare             # diff against scripts/perf/baseline.json
scripts/perf/bench.sh --save-baseline       # move the baseline after an accepted change
```

The micro-benchmarks build a 490k-node tree in memory and report median and best wall time;
`scripts/perf/bench.sh` records wall time, user and system CPU, and peak RSS per case. Both are
diagnostic: keep them out of CI unless a hosted runner has stable timing.

## Manual macOS checklist

1. Launch with a fixture: `DUSTBUNNY_DATA_DIR=/tmp/dustbunny-test cargo run -p dustbunny-gpui -- --path /tmp/fixture`.
2. Confirm home volume list is not duplicated, scan finishes, saving chip disappears, coverage shows 100%.
3. Attach and eject a disk image while the app is open; confirm the disk list and totals update with a notice and no reload.
4. Add/remove files; confirm totals/chart/ledger update without a rescan and that History keeps the measured totals after relaunch.
5. Switch Sunburst/Treemap, open a folder and select a file with one click, breadcrumb, search overlay (This scan and All indexed files), copy path.
6. Open Coverage, confirm issue list and advice.
7. Open Cleanup from a cold start: start the smart scan, stop one, then run another against a fixture folder. Select developer artifacts, review, and move them to Trash; confirm the panel refreshes, History stays unchanged, and leaving/re-entering Cleanup reattaches to the session scan. Reopen a saved scan's Cleanup tab and confirm the embedded panel still works.
8. Compare two scans from History; confirm scope/coverage warnings.
9. Switch Settings to العربية; confirm whole layout mirrors, paths remain readable, dialogs and cleanup are coherent.
10. Settings → Updates: check returns a controlled error/up-to-date state with the placeholder feed; install is tested against a local signed feed during release QA.
11. CLI: scan, history, coverage, diff, index build/status/search, clean dry-run, completions.

## Not covered by automation

- Real SSH and cloud scans, a real uninstall, and applying startup or debloat changes.
- Open at login, the global shortcut, and tray menu clicks.
- Installing an update, including one over a version from before the native app, and macOS notarization.
- Intel Macs.
