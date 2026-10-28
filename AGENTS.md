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
- Commands use camelCase Tauri arguments; DTO fields are snake_case (serde).
- CSS uses logical properties; `pnpm rtl:check` guards this. Keep chart/tooltip physical coordinates in TS, not CSS.
- UI strings belong in `src/i18n/locales/*.json`; run `pnpm i18n:check`.
- Snapshot/index formats are versioned; bump the format and document migrations.
- Update signing key is outside the repo (`~/.tauri/dustbunny-updater.key`); never commit it.
