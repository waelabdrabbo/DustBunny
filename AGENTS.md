# DustBunny agent notes

## Layout

- `crates/dustbunny-core` — scanner, mutable tree, coverage, snapshots, live updates support, diff, search, Dust Index, cleanup safety.
- `crates/dustbunny-cli` — clap CLI over core; `dustbunny-cli` is the development/test binary.
- `src-tauri` — Tauri commands, scan/index/cleanup/update services; binary name `dustbunny`.
- `src` — React 19 UI, charts, i18n. Vite alias `@` → `src`.

## Commands

- Frontend: `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm build`, `pnpm i18n:check`, `pnpm rtl:check`.
- Rust: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Desktop: `pnpm tauri:dev` (needs Vite on 127.0.0.1:1420), or build the frontend then `cargo run -p dustbunny-app`.
- Native UI audit (macOS): `pnpm ui:fixture && pnpm ui:seed && pnpm ui:boot`; probe with `pnpm ui:probe …`; finish with `pnpm ui:stop`. It needs the `e2e-testing` feature and `src-tauri/tauri.e2e.conf.json`; see `docs/agent-ui-playbook.md`.
- CLI: `cargo run -p dustbunny-cli --bin dustbunny-cli -- <args>`.

## Environment trap

This sandboxed workspace needs a writable Cargo home:

```bash
export CARGO_HOME="$PWD/.cargo-home"
export PATH="$HOME/.cargo/bin:$PATH"
```

`.cargo-home/`, `target/`, `dist/`, and `node_modules/` are ignored. Never lint or search inside them; ESLint is scoped to `src`.

macOS has no `timeout`; the sandbox blocks `/bin/ps`. The system `python3` has no Pillow — use the bundled interpreter from `load_workspace_dependencies` for image measurements.

## Testing data

Use a temporary data dir and fixture:

```bash
DUSTBUNNY_DATA_DIR=/tmp/dustbunny-test ./target/debug/dustbunny-cli scan /tmp/fixture --no-progress
```

The GUI needs macOS Full Disk Access for protected folders. In this environment, launch with `sandbox_permissions: danger-full-access` so WebKit can write its caches. Capture a specific window without stealing focus:

```bash
swift /tmp/list_windows.swift   # helper that prints CGWindow ids
screencapture -x -l <window-id> /tmp/shot.png
```

A window capture is fine for the shell, not for a canvas: an occluded or other-Space window captured unrelated pixels here, and activating the app did not reliably bring it forward. For chart work use the throwaway preview below.

## Testing UI changes

Pick the cheapest layer that can observe the behaviour. The same rule covers a chart, a list, a dialog, a pane, and native chrome.

| What | Use | Assert on |
| --- | --- | --- |
| Geometry, accounting, hit maths | `pnpm test` (vitest) | invariants: minimum sizes, byte/count conservation, ordering, pointer → item mapping; not exact radii or pixels |
| Lists, dialogs, panels, forms | Testing Library + jsdom | role, accessible name, text, focus, keyboard order, `aria-*` state; mock at `@/lib/api` |
| Canvas / custom drawing | throwaway Vite preview + Playwright | tooltip or aria label at known points, plus a screenshot for the picture |
| Layout, scroll, resize, native chrome | `pnpm ui:probe` (fixture + boot) | computed styles, boxes, scroll owner, menu model |
| Appearance | screenshots | eyes only, after the checks above |

- A chart can look right and still be unusable: test the **pointer → item mapping** at known coordinates, not just the image. Rows, tabs, and menus get the same treatment through focus and keyboard, not only rendered labels.
- Test the contract, not the implementation: a list owns `.page-scroll` or it does not, a dialog traps focus and returns it, a splitter resizes from the keyboard. Class names and call counts are not the contract.
- Cut the behaviour down before reaching for the app: a pure function or one component is faster and a failing case is obvious. Keep whole-app runs for integration and native chrome.
- Determinism: fixture or mocked API, fixed viewport and `deviceScaleFactor`, explicit waits. A hang is usually a missing element, not a slow app — read optional DOM with `page.evaluate`, never `locator.textContent()` (30 s wait).
- Screenshots are evidence, not assertions. `screencapture -l` of an occluded or other-Space window captured unrelated pixels here; take native shots from the `ui:*` harness or a frontmost window, and judge canvas visuals in the preview.

### Canvas preview loop
1. `preview.html` + `src/chart-preview.tsx` mounting the real component over a synthetic model; import `@/i18n` + `@/styles/app.css`, or text renders as raw keys with an unstyled tooltip.
2. Playwright (`channel: "chrome"`) → `http://127.0.0.1:1420/preview.html`; screenshot `.chart-canvas-host` at `deviceScaleFactor: 2`.
3. Probe known points and read `.chart-tooltip` via `page.evaluate`; delete the temp page, component, and probe script afterwards.

### App lifecycle
- The debug binary loads the Vite dev server, not `dist/`: `curl 127.0.0.1:1420` first; `strictPort` refuses a second server.
- A background app job can report "completed" while the process runs; take the PID from the window list and kill it. HMR can leave a blank webview; relaunch.
- Real data: `DUSTBUNNY_DATA_DIR=/tmp/... ./target/debug/dustbunny --path "$HOME/Downloads"` rescans on launch (trees are not persisted).
- `/tmp/app_dustbunny_*.sock` is stale unless this session ran `pnpm ui:boot`.

## Formatting trap

`ScanPage.tsx` and `Inspector.tsx` are not Prettier-clean at HEAD. `prettier --write` on one for a small edit rewrites hundreds of unrelated lines. Format new files; check an old one only after `git show HEAD:<file> | prettier --check` already passes. Prettier can also move a property access onto a line beginning with `[next]`, which ESLint's `no-unexpected-multiline` rejects — bind the array to a local first.

## Conventions

- Every destructive path goes through `cleanup::validate_path_for_cleanup`; never send raw delete paths from the frontend.
- Desktop scans persist a history record (`meta.json` + `coverage.json`), never `tree.bin`; scans stay in memory for the session, and live changes update the record's numbers. `AppState::new` drops persisted trees on launch. The CLI `scan --save` still writes full snapshots, so the app's startup migration removes those trees from the shared data dir.
- Page layout goes through `src/app/Page.tsx`: a fixed header plus `.page-scroll`; use `mode="fill"` when a pane (explorer, History list) should own the scrollbar.
- Commands use camelCase Tauri arguments; DTO fields are snake_case (serde).
- CSS uses logical properties; `pnpm rtl:check` guards this. Keep chart/tooltip physical coordinates in TS, not CSS.
- UI strings belong in `src/i18n/locales/*.json`; run `pnpm i18n:check`.
- Snapshot/index formats are versioned; bump the format and document migrations.
- macOS window chrome is real native chrome: keep traffic lights/caption buttons native, use `data-tauri-drag-region` only on the dedicated strip, and gate the Playwright bridge behind `e2e-testing` + the e2e config. `window-state.json` and `dustbunny.inspectorWidth`/`railCollapsed` are per-machine UI state.
- Update signing key is outside the repo (`~/.tauri/dustbunny-updater.key`); never commit it.
