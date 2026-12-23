# Agent UI playbook (macOS)

This repository ships a native UI audit harness for the macOS app. It drives the real Tauri
window (WKWebView), reads computed styles and ARIA state, opens native menus, captures
high-DPI screenshots, and prints a pass/fail report. The goal is to replace "launch the app
and eyeball a screenshot" with repeatable probes.

## What this layer is for

This is the default check for anything rendered: layout, spacing, overflow, scroll ownership,
focus order, CSS state, native chrome. jsdom has no layout engine, and a browser replica
exercises a stylesheet rather than the app. Write the check into `scripts/ui/probe/suites.mjs`
(the matching suite; phase 5 for layout) and keep it — `pnpm ui:probe probe --suite <name>`
writes `test-results/ui/latest/probe-<suite>.json`. A one-off preview or probe script is not a
regression check.

## Why the socket bridge

Tauri on macOS uses WKWebView, which does **not** expose the Chrome DevTools Protocol, so
Playwright cannot attach over CDP. CDP mode is Windows/WebView2 only. The macOS channel is
[`tauri-plugin-playwright`](https://crates.io/crates/tauri-plugin-playwright) plus
[`@srsholmes/tauri-playwright`](https://www.npmjs.com/package/@srsholmes/tauri-playwright):
a Unix socket into the real webview with a Playwright-like `TauriPage`.

The browser and CDP test modes are intentionally not built yet. The harness is macOS-only
while the app is developed on a MacBook.

## One-time setup

```bash
# @playwright/test is a peer of the bridge package; no browser download is needed
PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 pnpm install
```

Rust uses the repo-local Cargo home:

```bash
export CARGO_HOME="$PWD/.cargo-home"
export PATH="$HOME/.cargo/bin:$PATH"
```

Grant **Screen Recording** to the terminal/agent host for native screenshots, and
**Accessibility** only if you want AX menu dumps or System Events key presses. `pnpm ui:doctor`
checks both.

## The loop

```bash
# 1. disposable data
pnpm ui:fixture
pnpm ui:seed

# 2. real app with the e2e bridge (detached; waits until the window is visible)
pnpm ui:boot
pnpm ui:doctor

# 3. probe
pnpm ui:probe connect
pnpm ui:probe styles --selectors body,.app-shell,.rail,.app-main,button
pnpm ui:probe dom --selector "[data-tauri-drag-region]" --depth 0
pnpm ui:probe aria --selector .app-shell
pnpm ui:probe probe --suite shell,interactions,a11y,density,native,rtl

# 4. capture evidence only after the structural checks
pnpm ui:probe shot --route "#/" --theme dark --width 1440 --name home-dark
pnpm ui:probe highlight --selectors ".rail,.page-head,.disk-card" --name density

# 5. report + patch + rerun one suite
pnpm ui:probe report
pnpm ui:stop
```

`pnpm ui:loop` runs the suites and report without stopping the app. Add `--native` to include
the native chrome checks. `pnpm ui:baseline` captures the current state into
`test-results/ui/baseline/`.

### Running beside a dev server

`pnpm tauri:dev` owns port 1420 and holds the app's single-instance socket, so `ui:boot` cannot
start a second copy while it runs. Stop it first, or reuse its Vite server with a separate app
identity:

```bash
DUSTBUNNY_DATA_DIR=/tmp/dustbunny-ui/data \
DUSTBUNNY_KEEP_TREES=1 \
DUSTBUNNY_E2E_SOCKET=/tmp/dustbunny-pw-$(id -u).sock \
pnpm tauri dev --features e2e-testing \
  --config src-tauri/tauri.e2e.conf.json \
  --config '{"identifier":"app.dustbunny.e2everify","build":{"beforeDevCommand":""}}'
```

The empty `beforeDevCommand` reuses the running Vite; the identifier keeps the single-instance
lock and the webview data store separate. This launch is not tracked by `.ui-session.json`, so
`pnpm ui:stop` (and `ui:doctor`) will not know about it — end the process yourself. Point each
probe at the same socket:

```bash
DUSTBUNNY_E2E_SOCKET=/tmp/dustbunny-pw-$(id -u).sock pnpm ui:probe probe --suite density
```

## Commands

| Command                             | Purpose                                                                                                                                                                                  |
| ----------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ui:fixture`                        | Recreate `/tmp/dustbunny-ui/fixture` with known files, a 40-row `bulk/` folder for list scrolling, and cleanup artifacts                                                                 |
| `ui:seed`                           | Clear `/tmp/dustbunny-ui/data`, run fifteen CLI scans of the fixture and nine of its subfolders (ten locations, under the app's 25-record retention), build the index, write `seed.json` |
| `ui:boot`                           | Spawn `pnpm tauri dev --features e2e-testing --config src-tauri/tauri.e2e.conf.json`, wait for the socket and a visible window                                                           |
| `ui:stop`                           | Kill the app's process group and remove `.ui-session.json` + socket                                                                                                                      |
| `ui:doctor`                         | Socket/app/fixture/seed, Screen Recording, Accessibility, macOS version                                                                                                                  |
| `ui:probe connect`                  | Print app info, window size/theme, URL                                                                                                                                                   |
| `ui:probe styles`                   | Computed styles for selectors (selection, cursor, overscroll, animation, radii, …)                                                                                                       |
| `ui:probe dom`                      | Serialized DOM with roles, names, boxes, styles, attrs                                                                                                                                   |
| `ui:probe aria`                     | Compact role/name tree with `[unnamed]`, `[tab-without-controls]`, `[nested-interactive]` flags                                                                                          |
| `ui:probe probe --suite …`          | Size the window to the app minimum (`PROBE_WINDOW`, 1140×700), run checks, and write `test-results/ui/latest/probe-<suite>.json`                                                         |
| `ui:probe highlight`                | Inject numbered bounding boxes, screenshot, remove them                                                                                                                                  |
| `ui:probe shot`                     | Native window screenshot; optional route/theme/width                                                                                                                                     |
| `ui:probe press` / `fill` / `click` | Drive the real app (use `Meta+,` not `Meta+Comma` for the settings shortcut)                                                                                                             |
| `ui:probe report`                   | Aggregate `latest/*.json` into `test-results/ui/report.md` and `.json`                                                                                                                   |

`probe --phase N` enforces only checks at or below phase N. Phases: 0 basics, 1 interaction
defaults, 2 keyboard/dialogs/context menus/a11y, 3 native chrome, 4 drag and drop,
5 density/layout and RTL.

`ui:boot` sets `DUSTBUNNY_KEEP_TREES=1`, so the CLI-seeded snapshots keep their `tree.bin`
and scan-page scenarios can open them. The shipping app keeps history records only and drops
persisted trees on launch; do not set that variable outside the audit.

## Suites

- **shell** — body/button/rail cursor, selection, overscroll, scrollbar rules, image drag,
  platform/material attributes, drag strip, titlebar inset, caption-button absence, density
  tokens, home disk cards, search-launcher placement in the rail, and click-to-open.
- **interactions** — Cmd/Ctrl shortcuts, Escape, modal gate, select typing guard, select listbox
  model, context-menu suppression, items, and exclusivity, alert-dialog confirmation, list
  arrows, cleanup Cmd/Ctrl+Enter, drop overlay and drop-to-scan, scoped folder search, search
  footer reveal label, live theme apply, draft preservation, system theme resolution, language
  option label.
- **status** — System status: core cards have readings after the second sample, the borderless
  grid fits the minimum window, and the app list and rail entry.
- **a11y** — tab controls/panel/arrow navigation, search launcher button semantics, search
  combobox/activedescendant/scroll, nested interactive options, unnamed-focusable flags.
- **controls** — the search boxes (Help, Cleanup, Debloat, the ⌘K bar) share one height, border, radius and clear affordance; the overlay is a named dialog and every box shows focus.
- **density** — type floor/ceiling and face loading, text contrast, flat surfaces, disabled
  title/control sizes, radii, rail width, compact home, the disk cards (one card per
  disk, grouped partitions, usage bar ratio, no overflow), home region voids, splitter presence
  and keyboard resize, rail/split behavior, manual rail collapse, fixed page header, pane
  layout for Scan results/tabs and History, scan results layout (one status line, named live
  switch, cached reclaim chip, inspector labels and sort), coverage report consolidation, history
  table rows, settings save model and closed grid, the smart-scan start card and its filled
  session-scan results, text-only Help, compact search, the launcher in the expanded rail and through a rail
  collapse, document pages that keep the body scroll, Help contents chips.
- **native** — platform/material, drag strip, app-menu model and labels, File menu accelerators,
  Arabic menu localization, native theme sync, close-to-hide and geometry restore.
- **rtl** — Arabic document direction, disk usage templates, LTR volume figures, recent-row order,
  the search launcher's rail side, search meta/kind/Manage/footer, and the scrolling inspector
  pane; it restores the locale afterwards.
- **boot** — a cold reload of Home sampled from before React mounts: nothing moves after it is
  first laid out, the Scan page chunk is preloaded by idle time, and a started scan opens its
  page within 500 ms without Home showing a scanning state. Its test scan's record is deleted
  afterwards so the seed stays under the retention limit. Run it first after `ui:boot` for a
  true cold launch.
- **volumes** — opt-in: attaches a temporary disk image, then ejects it, and checks that the home
  disk list and its connected/disconnected notices follow without a reload. It mounts a real
  volume on the host, so `ui:loop` leaves it out; run `pnpm ui:probe probe --suite volumes`.

## Interpreting failures

Each check carries `expected`, `actual`, `selector`, and `target` (the source file to patch).
The report groups failures by target. A failed suite exits non-zero; use `--soft` while
collecting a baseline.

Example:

```json
{
  "id": "body.user-select",
  "phase": 1,
  "expected": "none",
  "actual": "auto",
  "pass": false,
  "selector": "body",
  "target": "src/styles/app.css"
}
```

## Troubleshooting

- **`ui:boot` times out**: inspect `test-results/ui/tauri-dev.log`; the first e2e build is slow.
  Check that Vite's port 1420 is not held by a stale process, then `pnpm ui:stop`. If
  `pnpm tauri:dev` is running it owns 1420 and the single-instance socket: stop it, or use
  "Running beside a dev server" above.
- **Socket missing**: the app was probably built without `--features e2e-testing` or without
  `--config src-tauri/tauri.e2e.conf.json`. `ui:doctor` reports which.
- **Window never appears**: the app starts hidden and calls `app_ready` after settings and the
  menu; a Rust fail-safe shows it after 3s. Check the log for a frontend error.
- **Black native screenshots**: grant Screen Recording to the terminal host.
- **Menu checks fail**: the dev hook records the model only after `setAsAppMenu` resolves; check
  the app log for a `native menu unavailable` warning.
- **Seeded scans disappear**: the app applies `max_snapshots` (25 by default) on launch and keeps
  the newest records, so `ui:seed` must stay under it. A suite that opens `seed.scanIds[0]` fails
  with "That scan could not be loaded" once the oldest runs are pruned.
- **State is odd**: `pnpm ui:stop && pnpm ui:seed && pnpm ui:boot`. The fixture and data dirs are
  disposable.
- **Screens look stale after many edits**: a long-running Vite dev server can keep serving an old
  module graph to WKWebView; the density suite reloads once at start, but a manual shot can still
  show the previous build. Restart `pnpm dev` (or start a second Vite on another port and boot an
  e2e app against it) before trusting an old-looking screen or a blank canvas.

## Security

The bridge embeds a local socket server that can evaluate JavaScript. It is compiled only with
the `e2e-testing` Cargo feature and registered only with `src-tauri/tauri.e2e.conf.json`; the
base capabilities list is explicit, so `playwright:default` is never present in release. Never
add the feature to a shipping build, and keep the socket at a per-user path with `umask 077`.

## Known automation limits

- Synthetic DOM events exercise app handlers but not native menu accelerators or Tauri's native
  drag-region double-click. Menu/model and drag-strip structure are automated; native behavior
  is a manual check.
- Native screenshots on macOS need Screen Recording. CI runners usually do not grant it, so the
  native visual checks are a local gate.
- Windows CDP and Linux WebKitGTK automation are out of scope in this phase.
