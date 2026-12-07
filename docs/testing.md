# Testing

## Automated

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm typecheck
pnpm lint
pnpm test
pnpm i18n:check
pnpm rtl:check
pnpm build
```

Rust tests cover tree aggregation, scanner fixtures, permission denial, hardlink dedupe, snapshot round-trip, search parsing/filtering/fuzzy, diff totals, cleanup detection/safety, and index persistence. Frontend tests cover formatting, RTL direction mapping, and path presentation.

## Native UI audit harness (macOS)

The native shell is checked with a real-WKWebView Playwright bridge, not browser mocks:

```bash
pnpm ui:fixture && pnpm ui:seed
pnpm ui:boot
pnpm ui:doctor
pnpm ui:loop --native
pnpm ui:report
pnpm ui:stop
```

`pnpm ui:probe` also exposes `styles`, `dom`, `aria`, `highlight`, `shot`, `press`, `fill`, and
`click` for targeted investigation. See [`docs/agent-ui-playbook.md`](agent-ui-playbook.md) for
the full loop, phases, permissions, and troubleshooting.

The harness is not part of `pnpm test`; it needs the `e2e-testing` Cargo feature, a visible
window, and macOS Screen Recording permission for native screenshots. It is intentionally not
wired into release builds. Windows/Linux native interaction remains manual.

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

1. Launch with a fixture: `DUSTBUNNY_DATA_DIR=/tmp/dustbunny-test cargo run -p dustbunny-app -- --path /tmp/fixture`.
2. Confirm home volume list is not duplicated, scan finishes, saving chip disappears, coverage shows 100%.
3. Attach and eject a disk image while the app is open; confirm the disk list and totals update with a notice and no reload.
4. Add/remove files; confirm totals/chart/ledger update without a rescan and that History keeps the measured totals after relaunch.
5. Switch Sunburst/Treemap, zoom, breadcrumb, search overlay (This scan and All indexed files), copy path.
6. Open Coverage, confirm issue list and advice.
7. Open Cleanup from a cold start: start the smart scan, stop one, then run another against a fixture folder. Select developer artifacts, review, and move them to Trash; confirm the panel refreshes, History stays unchanged, and leaving/re-entering Cleanup reattaches to the session scan. Reopen a saved scan's Cleanup tab and confirm the embedded panel still works.
8. Compare two scans from History; confirm scope/coverage warnings.
9. Switch Settings to العربية; confirm whole layout mirrors, paths remain readable, dialogs and cleanup are coherent.
10. Settings → Updates: check returns a controlled error/up-to-date state with the placeholder feed; install is tested against a local signed feed during release QA.
11. CLI: scan, history, coverage, diff, index build/status/search, clean dry-run, completions.

## Known untested in this session

- Windows and Linux GUI interaction (CI builds only; the native UI harness is macOS-only).
- Production signed/notarized self-update feed and install.
- Gatekeeper behavior for unsigned bundles.
- Additional locales beyond English and Arabic.
