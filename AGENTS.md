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
