# DustBunny agent notes

## Layout

- `crates/dustbunny-core` — scanner, mutable tree, coverage, snapshots, live updates support, diff, search, Dust Index, cleanup safety, and remote sources (`source.rs`, `remote/{ssh,cloud,rclone}.rs`).
- Remote scans are read-only: `origin` comes from `ScanOrigin`, SSH auth is memory-only, and cloud scans use the external `rclone` binary. The desktop Remote scans dialog is `src/features/connections/RemoteScanDialog.tsx`.
- `crates/dustbunny-cli` — clap CLI over core; `dustbunny-cli` is the development/test binary.
- `crates/dustbunny-gpui` — the native interface that will replace `src` and `src-tauri`; status, rules and next steps are in `docs/gpui-handoff.md`.
- `src-tauri` — Tauri commands, scan/index/cleanup/update services; binary name `dustbunny`.
- Linux AppImage metadata: `beforeBundleCommand` renders `src-tauri/linux.desktop` from `src-tauri/linux.desktop.in` using the config version and `bundle.homepage`; the release workflows set `UPDATE_INFORMATION` (a `gh-releases-zsync` pointer) so appimagetool embeds it and writes the `.AppImage.zsync` that the upload step publishes. Linux bundles build on `ubuntu-22.04` for glibc compatibility, and the stable copy is `DustBunny-x86_64.AppImage` (never put "Linux" in an AppImage name). The same hook renders the AppStream `src-tauri/linux.metainfo.xml` from its `.in` template for both Linux bundles. `scripts/verify-appimage.mjs` checks the result on Linux.
- `crates/dustbunny-core/src/runtimes` — managed AI models, container engines, Xcode, and package caches. `probe` answers from `runtimes/size-cache.json` first (`SizeMode::Cached`), a background pass measures unknown stores and emits `runtimes-updated`, and a plan waits for a fully sized probe. The page and panel are `src/features/runtimes`; the panel's card header sits above `.runtimes-scroll`, so the list owns the whole scrollbar.
- `crates/dustbunny-core/src/system_status` — readings for the System status page (`src-tauri/src/system_status.rs`, `src/features/status`). The page pulls samples and the backend skips a hidden window; never add a background sampler. Sensors are read-only, need no administrator rights, and never install a driver; undocumented macOS sources stay in `sensors/macos.rs`. Zero is a valid fan speed. On macOS use `used_memory`, never `available_memory`, which counts active pages as available.
- `src` — React 19 UI, charts, i18n. Vite alias `@` → `src`.
- The global search shortcut summons a floating panel, not the main window: `src-tauri/src/quick_search.rs` (a non-activating `NSPanel` via `tauri-nspanel` on macOS, a frameless always-on-top window elsewhere) loads `quick-search.html` → `src/features/search/QuickSearchPanel.tsx`, which shows `SearchOverlay` on the Dust Index only. Actions that need the app go through `SearchHandoff` (`searchHost.ts`) to the main window. `dustbunny --quick-search` toggles it; on Wayland that command is what the user binds, since no app can grab a global key there.
- `crates/dustbunny-core/src/debloat` — OS detection, per-platform catalogs, plan/token, baseline/history, and isolated macOS, Windows, and Linux executors. Tauri commands are in `src-tauri/src/debloat.rs`; the page is `src/features/debloat`.
  - Catalog operations are typed and validated against `safety.rs`; never add Windows Defender, firewall, UAC, update, BitLocker, or macOS SIP/security/update/network entries. Presets are cumulative and exclude high-risk or consent-required entries.
  - Apply writes `debloat/baseline.json` before the first system change, then appends `debloat/history.jsonl`. Restores use the captured state, never an assumed default; keep that invariant when editing `plan.rs`.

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

Keep that Cargo home for every build. Cargo records the registry source path in its fingerprints, so builds under `~/.cargo` and `.cargo-home` invalidate each other and every flip recompiles the whole dependency tree. Let a full rebuild finish: an interrupted one leaves rustc temp files in `target/debug/deps`, and once that directory holds tens of thousands of entries it costs about 13 ms to enumerate each one (roughly 14 minutes per pass), so cargo, prettier, `find`, and `du` all look hung. Recover by moving `target` out of the repository and rebuilding once, uninterrupted.

`.cargo-home/`, `target/`, `dist/`, and `node_modules/` are ignored. Never lint or search inside them; ESLint is scoped to `src`.

macOS has no `timeout`; the sandbox blocks `/bin/ps`. The system `python3` has no Pillow — use the bundled interpreter from `load_workspace_dependencies` for image measurements.

Run `pnpm test` and `pnpm tauri` on the system node, not the one `load_workspace_dependencies` reports: that binary is signed under a different Team ID, so `dlopen` refuses the native bindings (`rolldown` for vitest, `@tauri-apps/cli` for the e2e app). Keep `$HOME/.cargo/bin` first on `PATH` and leave the bundled node out of it.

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

A window capture is fine for the shell, not for a canvas: an occluded or other-Space window captured unrelated pixels here, and activating the app did not reliably bring it forward. For chart work prefer the native probe; use the throwaway preview below only for paint/hit experiments the probe cannot observe.

## Cross-platform tests

CI runs every Rust test on macOS, Linux and Windows; a test that only passes on the machine it was written on breaks `main` for the other two.

- Build expected paths with `Path::join` and compare them as paths (`Path::ends_with`, `==` on `PathBuf`), never as `/`-joined strings.
- Apply `paths::strip_verbatim` to every `fs::canonicalize` result a test compares: Windows returns `\\?\C:\…`.
- Close (`drop`) a file before scanning it: NTFS reports the size in the directory entry only once the handle closes.
- Do not put fixtures under the Windows temp dir when the code under test skips protected folders: `%TEMP%` lives in `AppData`.
- Never rely on directory listing order. When an outcome could depend on which entry comes first (hardlinks, duplicates), test both orders.
- Pick system paths that exist on every Unix the test runs on: `/System` is macOS-only, and Ubuntu 24.04 is usr-merged (`/bin` → `/usr/bin`).
- Gate platform-only code with `#[cfg(...)]`, or `cfg_attr(not(target_os = "…"), allow(dead_code))` scoped to the platforms that do not use it; clippy runs with `-D warnings` everywhere.
- Platform-specific Tauri builder options (such as `scroll_bar_style`) need the same `cfg` as the API they call.

`release.yml` runs only on a tag, so `release-dry-run.yml` builds the same unsigned bundles monthly, on demand, and on PRs that touch the release workflow, Tauri config, or dependency manifests.

## Profiling

Time a release scan of a real folder with `/usr/bin/time -l ./target/release/dustbunny-cli scan "$HOME" --no-progress --no-save --top 0 --depth 0 --json` and watch `sys`: a scan's cost is kernel time, not user time. `sample <pid> 8 -file out.txt` works on the running CLI without root; the release profile strips symbols, so tell frames apart by return address and read the "Sort by top of stack" summary. The sandbox refuses `hdiutil create`, so non-APFS volumes cannot be exercised with a disk image here.

## Testing UI changes

Pick the cheapest layer that can observe the behaviour. Anything rendered — CSS, layout, spacing,
overflow, scroll — goes through the native probe: it is the shipping WKWebView with the real
stylesheet and seeded data.

| What                                       | Use                                                                                                              | Assert on                                                                                                       |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Geometry, accounting, hit maths            | `pnpm test` (vitest)                                                                                             | invariants: minimum sizes, byte/count conservation, ordering, pointer → item mapping; not exact radii or pixels |
| Lists, dialogs, panels, forms              | Testing Library + jsdom                                                                                          | role, accessible name, text, focus, keyboard order, `aria-*` state; mock at `@/lib/api`                         |
| CSS, layout, scroll, resize, native chrome | `pnpm ui:probe` (fixture + boot)                                                                                 | computed styles, boxes, overlap, scroll owner, menu model                                                       |
| Canvas / custom drawing                    | `pnpm ui:probe` for the shipped behaviour; throwaway Vite preview only for paint/hit experiments it cannot reach | tooltip or aria label at known points                                                                           |
| Appearance                                 | `pnpm ui:probe shot`                                                                                             | eyes only, after the structural checks                                                                          |

- Put every rendered check in `scripts/ui/probe/suites.mjs` (phase 5 for layout) and keep it. Run
  `pnpm ui:probe probe --suite <name>`. A one-off script or a browser replica exercises a
  stylesheet, not the app — jsdom has no layout engine, so `getComputedStyle` there says nothing.
- The Full Disk Access surfaces are audited with `DUSTBUNNY_E2E_ACCESS=denied|granted` on both `ui:boot` and the probe; the access checks in `suites.mjs` skip without it.
- The harness owns port 1420 and the app's single-instance socket. Stop `pnpm tauri:dev` before
  `pnpm ui:boot`, or boot the e2e app beside it against the running Vite (separate identifier +
  empty `beforeDevCommand`): see "Running beside a dev server" in `docs/agent-ui-playbook.md`.
- A chart can look right and still be unusable: test the **pointer → item mapping** at known
  coordinates, not just the image. Rows, tabs, and menus get the same treatment through focus and
  keyboard, not only rendered labels.
- Test the contract, not the implementation: a list owns `.page-scroll` or it does not, a dialog
  traps focus and returns it, a splitter resizes from the keyboard. Class names and call counts
  are not the contract.
- Cut the behaviour down before reaching for the app: a pure function or one component is faster,
  and a failing case is obvious. Once the behaviour only exists rendered, the probe is the check.
- Determinism: fixture or mocked API, fixed viewport and `deviceScaleFactor`, explicit waits. A
  hang is usually a missing element, not a slow app — read optional DOM with `page.evaluate`,
  never `locator.textContent()` (30 s wait).
- Screenshots are evidence, not assertions. `screencapture -l` of an occluded or other-Space
  window captured unrelated pixels here; take native shots from the `ui:*` harness or a
  frontmost window, and judge canvas visuals in the preview.

### Canvas preview loop

Only for canvas paint/hit experiments the native probe cannot observe; prefer a probe check.

1. `preview.html` + `src/chart-preview.tsx` mounting the real component over a synthetic model; import `@/i18n` + `@/styles/app.css`, or text renders as raw keys with an unstyled tooltip.
2. Playwright (`channel: "chrome"`) → `http://127.0.0.1:1420/preview.html`; screenshot `.chart-canvas-host` at `deviceScaleFactor: 2`.
3. Probe known points and read `.chart-tooltip` via `page.evaluate`; delete the temp page, component, and probe script afterwards.

### App lifecycle

- The debug binary loads the Vite dev server, not `dist/`: `curl 127.0.0.1:1420` first; `strictPort` refuses a second server.
- A background app job can report "completed" while the process runs; take the PID from the window list and kill it. HMR can leave a blank webview; relaunch.
- Real data: `DUSTBUNNY_DATA_DIR=/tmp/... ./target/debug/dustbunny --path "$HOME/Downloads"` rescans on launch (trees are not persisted).
- `/tmp/app_dustbunny_*.sock` is stale unless this session booted the e2e app (`pnpm ui:boot` or the playbook's sidecar launch).

## Formatting

Prettier is configured in `.prettierrc` (print width 80) and `.prettierignore`; `pnpm format:check` passes and CI enforces it. Run `pnpm format` after broad edits. Prettier can move a property access onto a line beginning with `[next]`, which ESLint's `no-unexpected-multiline` rejects — bind the array to a local first.

`.prettierignore` selects which files are formatted, not which directories are walked: `prettier --check .` still traverses `target/`, `.cargo-home/`, and `dist/`, so a pathological build directory stalls `pnpm format:check` even though none of its files are checked.

## Conventions

- Every destructive path goes through `cleanup::validate_path_for_cleanup`; never send raw delete paths from the frontend.
- Start child processes with `dustbunny_core::process::command`, never `Command::new`: on Windows it sets `CREATE_NO_WINDOW`, without which every command-line tool the GUI runs flashes a console window. Canonicalize roots and paths you compare with `paths::strip_verbatim` applied, since Windows hands back `\\?\C:\` forms that match nothing else.
- The Trash is not reachable with `open`: LaunchServices refuses the folder (`-54`) and revealing it selects a hidden item, which shows its parent (the home folder). `open::open_trash` asks Finder to open the trash and activate it — without the activation its window opens behind the app.
- Cleanup detection is platform-profiled in `cleanup_env`: the walker consumes `CleanupEnvironment` (root kinds, name tables, installed-app catalog). Keep name-only `classify_existing` for the duplicate pass; add platform behavior through the profile tables and tests that build fake profiles for macOS, Linux, and Windows rather than `cfg` checks in the walker.
- Desktop scans persist a history record (`meta.json` + `coverage.json`), never `tree.bin`; scans stay in memory for the session, and live or cleanup changes update only the record's live counters, never the totals and catalog it measured. `AppState::new` drops persisted trees on launch. The CLI `scan --save` still writes full snapshots, so the app's startup migration removes those trees from the shared data dir.
- Page layout goes through `src/app/Page.tsx`: a fixed header plus `.page-scroll`; use `mode="fill"` when a pane (explorer, History list) should own the scrollbar.
- Page-level waits paint nothing: the commands behind them are kept fast (warmed disk identity, concurrent macOS probes, a startup prefetch for the debloat overview), so a placeholder would only flash. The spinner stays for an in-place action already on screen — a button, a row, a refresh. The exception is a wait the platform makes slow regardless: the System Optimization overview spends seconds in PowerShell on Windows, so `DebloatSkeleton` draws the page's grid from the first frame for exactly as long as the read is pending — no show delay and no minimum, which would only hold back the content. Every capability file must be listed in `app.security.capabilities` in `tauri.conf.json`: that list is explicit, and a file left out of it (such as `windows-caption`) is never loaded.
- Commands use camelCase Tauri arguments; DTO fields are snake_case (serde).
- Volume grouping is `volumes::list_volumes_with_disks`: macOS resolves the physical disk with `diskutil`, Linux with `/proc/mounts` + sysfs, Windows with `IOCTL_STORAGE_GET_DEVICE_NUMBER`. Scans keep using the cheap `list_volumes`; the home screen groups by `disk_id` in `src/lib/volumes.ts`.
- Platform probes that shell out run their independent reads concurrently (`std::thread::scope`), and the volume watcher fills the disk identity cache at startup so the first `volumes_list` does not pay for `diskutil`.
- Synchronous Tauri commands run on the webview's main thread; anything that reads the scan tree or touches disk is `async` and goes through `commands::off_thread`. The live watcher lists a directory before taking the tree write lock and reconciles it by name in one pass.
- No commentary comments: never add a note that explains a change, justifies a value, or narrates a design decision (a palette shift, why a hex became neutral, what a rule used to be). Token blocks, hex tables, and data stay bare — a comment is only for non-obvious behaviour of the code that follows it, so do not add one unless the code cannot say it itself.
- CSS uses logical properties; `pnpm rtl:check` guards this. Keep chart/tooltip physical coordinates in TS, not CSS.
- The interface is borderless: surfaces separate by a tone step (`--bg` → `--surface` → `--surface-raised`) plus one soft token shadow (`--shadow-card`, `--shadow-raised` on hover), never by a rule, and always from the scale rather than a hand-written value. The accent marks data only; focus rings use `--focus`, which is `--text`, and the one primary action is an inverted fill. `docs/design-system.md` is the reference, and `src/styles/theme.test.ts` holds the token and contrast contract.
- An action is either an `IconButton` (round, icon only; its `label` is the accessible name and the tooltip) or a `Button` that keeps its words — never an icon beside a label on an action. `IconButton` renders its own `Tooltip`; pass `tooltip={false}` only inside an outer `Tooltip` that adds detail. Hover hints also go through the shared `Tooltip` (`src/components/Tooltip.tsx`): `hint` for a sentence, `label`/`value` for a named value, with one provider mounted in `App.tsx`. Never add a native `title` hint. Radix's `asChild` stringifies a function `className`, so a router link used as a trigger needs a string class.
- Theme colours live in `src/styles/app.css` as `:root` (dark) and `:root[data-theme="light"]`; components consume semantic tokens only. `--brand-*` is the raw palette, `--warning` is warning text while `--warning-mark` is a warning fill, and `src/styles/theme.test.ts` enforces the contrast contract across the surface and status pairs.
- `:focus-visible` outlines are gated on `<html data-input="pointer">`: `src/lib/inputModality.ts` records whether the last focus move came from Tab or a pointer, so a dialog's focus restore on close (which is a key press) does not flash a ring. Text fields and the search box draw focus with `:focus` instead — an inset ring in `--focus`, with no border — so the ring is never clipped at a scroll-container edge.
- Chart motion lives beside the charts (`sunburstMotion.ts`, `treemapMotion.ts`): identity-keyed shapes approach the layout exponentially, entering shapes open and dropped ones fade. Both canvases draw from a `requestAnimationFrame` loop without per-frame React state, and `useReducedMotion` adopts layouts at once.
- Search and text inputs use `src/components/SearchField.tsx` and `TextField.tsx`: they own the box, the focus treatment and the clear affordance, so a page supplies value, labels and placeholder instead of restyling a field.
- WebKit on macOS never gives a clicked `<button>` focus (`HTMLFormControlElement::isMouseFocusable()` is false there), so keyboard capture cannot hang off `onKeyDown` on a button the user clicked: listen on `window` in the capture phase, cancel on Escape and outside pointer, and call `focus()` yourself when the button should be announced. The shortcut recorder in `src/features/settings/SettingsDialog.tsx` is the pattern.
- Every modal is `Dialog.Root` around `src/components/DialogShell.tsx`, with its button row in `DialogActions`; never hand-build `Dialog.Portal`/`Overlay`/`Content`. The shell applies `useReturnFocus()` by default, because a dialog opened without a `Dialog.Trigger` otherwise strands focus on `<body>` when Radix cancels its own restore; pass `returnFocus={false}` only beside a `Dialog.Trigger`. `ConfirmDialog` is the one alert-dialog exception.
- The settings and help dialogs mount with the shell; gating that mount behind the first open suspends the click and delays the dialog by a third of a second in dev. `motion.dialog-first-open` in the probe suite holds the line.
- Build UI from `src/components` before writing markup: `SegmentedControl` for an exclusive choice, `InlineLoading` for a spinner wait (`LoadingState` when the rows are known), `EmptyState` for nothing to show or a full-pane phase (`busy`, `surface="card"`), `SectionHeading` for a section title row, `Rail`/`RailHead` for a rail-and-ledger side column, `DisclosureItem`/`DisclosureChevron` for expandable rows, the `Review` pieces (`ReviewLedger`, `ReviewList`/`ReviewRow`/`ReviewPath`, `ReviewWarning`, `ReviewError`, `DeleteModeField`) for a destructive plan, `SelectionBar` (`density="compact"` under a dense list) for a selection figure and its commit action, `Notice` for messages, `Tag` for status words, `Chip`/`ChipButton` for a pill fact or quick action, `Kbd` for keys, `Toolbar` for the search-and-filter band over a list, `StatList` for labelled figures, `SettingsGroup`/`SettingsRow` for preferences. A list row keeps its own root and layout but closes with `SizeFigure` and starts with `RowMark`. A new shared pattern goes into `src/components` with a test, not into a feature-prefixed class.
- Warnings and errors stay inline, with the control, row, section, dialog or page that owns them,
  until dismissed; a success shows in the shared bottom-centre pill (`FloatingCallout`) and clears
  itself. Publish both through `useFeedback()` for a page or dialog slot,
  `<SectionFeedback anchor>` beside a panel's control, `<RowFeedback>` for one row, and
  `<InlineFeedback>` where a surface draws its own slot; never mount `FloatingCallout` directly.
  `DialogShell` provides the dialog scope (pass `feedback` when the dialog's own component
  publishes).
- UI strings belong in `src/i18n/locales/*.json`; run `pnpm i18n:check`.
- Snapshot/index formats are versioned; bump the format and document migrations.
- macOS draws the legacy traffic lights (16pt, lower) for a binary linked below SDK 26 or run before macOS 26, so releases build on `macos-26` and `window_chrome::create_main_window` builds the main window (`create: false` in `tauri.macos.conf.json`) with a `y` inset measured from AppKit to centre the buttons in the 52px row.
- macOS window chrome is real native chrome: keep the traffic lights native, use `data-tauri-drag-region` only on the rail strip and on the page header (`Page.tsx` wraps it in a `deep` region, which shares the 52px title bar row with the traffic lights), and gate the Playwright bridge behind `e2e-testing` + the e2e config.
- Windows has no native title bar: `tauri.windows.conf.json` sets `decorations: false`, and `WindowCaptionButtons` draws minimize/maximize/close in Segoe Fluent glyphs over a 48px title row that the page header shares, the same drag regions as macOS. Holding the pointer on maximize calls `tauri-plugin-decorum`'s `show_snap_overlay` (a Windows-only dependency with its own capability in `capabilities/windows.json`) so Snap Layouts still open. Do not use decorum's injected titlebar script; the buttons stay React so they use the theme tokens. On both platforms the rail toggle stays at `--rail-toggle-start` in the title row whether the rail is open or collapsed (beside the traffic lights on macOS, over the collapsed rail's icons on Windows), and the rail starts below the title row so its items never move. `window-state.json` and `dustbunny.inspectorWidth`/`railCollapsed` are per-machine UI state.
- Linux also has no native title bar: `tauri.linux.conf.json` sets `decorations: false`, so it shares the Windows title-row layout (`drawsTitleRow`/`drawsCaptionButtons` in `src/lib/platform.ts`) with round GNOME-style caption buttons (`.window-caption.is-linux`) and its own `linux-caption` capability. Tauri provides the 5px resize edge; the window is `transparent` and `.app-window` (the main window's `body`, not the quick search panel) clips the page to `--window-radius`, so `#root` paints `--bg` there instead of `body`. A 1px `--border-strong` outline stands in for the missing compositor shadow; the radius and the outline drop while `data-window-maximized` is set. The rail collapses without a transition on Linux: WebKitGTK shows blank frames of the rail and the chart canvas while it animates. The sunburst and treemap therefore redraw on Linux before a resized frame paints (`flushSync` in their `ResizeObserver`), so a pane that changes size in one step never shows the old picture shifted.
- The macOS Liquid Glass icon is `src-tauri/icons/AppIcon.icon`, compiled to `src-tauri/icons/Assets.car` and referenced only from `tauri.macos.conf.json`; run `pnpm icons:car` after editing the document. `pnpm icons` exports the full-bleed `assets/icon-source.png` from that same document with Icon Composer's `ictool`, regenerates the cross-platform icons from it, and rebuilds `icon.icns` from an 824-in-1024 copy with a baked ambient shadow, because macOS 15 and earlier still use Apple's legacy icon grid. `bundle.icon` in `tauri.conf.json` stays the cross-platform list.
- Update signing key is outside the repo (`~/.tauri/dustbunny-updater.key`); never commit it.
- Quick Look peeks go through the shared `QLPreviewPanel` in `src-tauri/src/quick_look.rs`. `open::quick_look` (`qlmanage -p`) stays only as the fallback: its window is titled `[DEBUG]` and carries that tool's test icon, which no caller can suppress.
