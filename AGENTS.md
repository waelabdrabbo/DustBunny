# DustBunny agent notes

## Layout

- `crates/dustbunny-core` — scanner, mutable tree, coverage, snapshots, live updates support, diff, search, Dust Index, cleanup safety, and remote sources (`source.rs`, `remote/{ssh,cloud,rclone}.rs`).
- Remote scans are read-only: `origin` comes from `ScanOrigin`, SSH auth is memory-only, and cloud scans use the external `rclone` binary. The desktop Remote scans dialog is in `crates/dustbunny-gpui/src/features/connections`.
- `crates/dustbunny-cli` — clap CLI over core; `dustbunny-cli` is the development/test binary.
- `crates/dustbunny-gpui` — the desktop app, built on `gpui` and `gpui-component`; `src/features` holds the pages, `src/components` the shared controls, `src/charts` the charts, `src/services` the blocking work behind them. The debug binary is `dustbunny-gpui`; the bundle script ships it as `dustbunny`, which also answers the CLI subcommands.
- `crates/xtask` — packaging and release tasks, run as `cargo xtask <task>`: `bundle`, `update-feed`, `verify-appimage`, `release-notes`, `icons`.
- `gpui`, `gpui_platform`, `gpui-component` and `gpui-base` are pinned exactly: look signatures up in the pinned source (`.cargo-home/registry/src/*/gpui-*`) before using them. `vendor/gpui_platform_apple` is the 0.3.0 crate with one changed line that puts Arabic marks above their letters on macOS, and `vendor/gpui` is the 0.3.0 crate without its examples and tests, with one change in `text_system/line_layout.rs` that wraps right-to-left text in reading order; `[patch.crates-io]` selects both.
- Linux AppImage metadata: `cargo xtask bundle` renders `crates/dustbunny-gpui/linux.desktop` from `linux.desktop.in` beside it, using the workspace version and `homepage` in `packager.json`; the release workflows set `UPDATE_INFORMATION` (a `gh-releases-zsync` pointer) so appimagetool embeds it, and the task writes the `.AppImage.zsync` that the upload step publishes. Linux bundles build on `ubuntu-22.04` for glibc compatibility, and the stable copy is `DustBunny-x86_64.AppImage` (never put "Linux" in an AppImage name). It also renders the AppStream `linux.metainfo.xml` from its `.in` template for both Linux bundles. `cargo xtask verify-appimage` checks the result on Linux.
- `crates/dustbunny-core/src/runtimes` — managed AI models, container engines, Xcode, and package caches. `probe` answers from `runtimes/size-cache.json` first (`SizeMode::Cached`), a background pass measures unknown stores and emits `runtimes-updated`, and a plan waits for a fully sized probe. The page and panel are `src/features/runtimes`.
- `crates/dustbunny-core/src/system_status` — readings for the System status page (`crates/dustbunny-gpui/src/services/system_status.rs`, `src/features/status`). The page pulls samples and the service skips a hidden window; never add a background sampler. Sensors are read-only, need no administrator rights, and never install a driver; undocumented macOS sources stay in `sensors/macos.rs`. Zero is a valid fan speed. On macOS use `used_memory`, never `available_memory`, which counts active pages as available.
- The global search shortcut summons a floating panel, not the main window: `crates/dustbunny-gpui/src/features/search/panel.rs` shows the search view on the Dust Index only and hands anything that needs the app to the main window. `dustbunny --quick-search` toggles it; on Wayland that command is what the user binds, since no app can grab a global key there.
- Clicking the tray icon toggles `crates/dustbunny-gpui/src/features/status/panel.rs`, a floating overview that draws the System status cards compactly; right-click keeps the menu. It has its own `LiveSampler`, so it and the page never reset each other's rates, and it samples only while open. `src/features/status/recent.rs` takes one set of readings at launch and keeps the last ones either view had, so both open on figures instead of placeholders. Linux trays may only show the menu, so the menu has the overview too.
- `crates/dustbunny-core/src/debloat` — OS detection, per-platform catalogs, plan/token, baseline/history, and isolated macOS, Windows, and Linux executors. The app's calls are in `crates/dustbunny-gpui/src/services/debloat.rs`; the page is `src/features/debloat`.
  - Catalog operations are typed and validated against `safety.rs`; never add Windows Defender, firewall, UAC, update, BitLocker, or macOS SIP/security/update/network entries. Presets are cumulative and exclude high-risk or consent-required entries.
  - Apply writes `debloat/baseline.json` before the first system change, then appends `debloat/history.jsonl`. Restores use the captured state, never an assumed default; keep that invariant when editing `plan.rs`.

## Commands

- Rust: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Desktop: `cargo run -p dustbunny-gpui`; `DUSTBUNNY_GALLERY=1` opens the component gallery.
- Hot reload: `dx serve --hot-patch --desktop -p dustbunny-dev --features hot-reload`, with `dx` at the version `gpui` pins (0.7.10). `crates/dustbunny-dev` exists because `dx` only patches a library that lives in another package than its binary. On Windows use `scripts/hot-reload.ps1`: it builds a `dx` whose patch stubs leave RAX alone (`__chkstk` takes the frame size there) and opts out of cargo's new build layout, whose rustc command is too long for `dx` to capture. When `gpui` pins another `dx`, update the version and checksum in the script.
- Text: `cargo test -p dustbunny-gpui i18n`.
- Installer: `cargo xtask bundle --bundles app` (see `docs/releasing.md`).
- CLI: `cargo run -p dustbunny-cli --bin dustbunny-cli -- <args>`.

## Environment trap

This sandboxed workspace needs a writable Cargo home:

```bash
export CARGO_HOME="$PWD/.cargo-home"
export PATH="$HOME/.cargo/bin:$PATH"
```

Keep that Cargo home for every build. Cargo records the registry source path in its fingerprints, so builds under `~/.cargo` and `.cargo-home` invalidate each other and every flip recompiles the whole dependency tree. Let a full rebuild finish: an interrupted one leaves rustc temp files in `target/debug/deps`, and once that directory holds tens of thousands of entries it costs about 13 ms to enumerate each one (roughly 14 minutes per pass), so cargo, `find`, and `du` all look hung. Recover by moving `target` out of the repository and rebuilding once, uninterrupted.

`.cargo-home/`, `target/` and `dist/` are ignored. Never search inside them.

macOS has no `timeout`; the sandbox blocks `/bin/ps`. The system `python3` has no Pillow — use the bundled interpreter from `load_workspace_dependencies` for image measurements.

Keep `$HOME/.cargo/bin` first on `PATH`.

## Testing data

Use a temporary data dir and fixture:

```bash
DUSTBUNNY_DATA_DIR=/tmp/dustbunny-test ./target/debug/dustbunny-cli scan /tmp/fixture --no-progress
```

The app takes the same variable, plus `--path <folder>` to scan on launch and `--route <path>` to open a page. Without the variable it uses the installed app's data, so always set it when testing. The login item is shared either way: every launch applies its own data dir's "open at login" setting to it, so a test run can switch off the installed app's. It needs macOS Full Disk Access for protected folders.

A window capture (`screencapture -x -l <window-id>`) of an occluded or other-Space window captured unrelated pixels here; bring the window forward first.

## Cross-platform tests

CI runs every Rust test on macOS, Linux and Windows; a test that only passes on the machine it was written on breaks `main` for the other two.

- Build expected paths with `Path::join` and compare them as paths (`Path::ends_with`, `==` on `PathBuf`), never as `/`-joined strings.
- Apply `paths::strip_verbatim` to every `fs::canonicalize` result a test compares: Windows returns `\\?\C:\…`.
- Close (`drop`) a file before scanning it: NTFS reports the size in the directory entry only once the handle closes.
- Do not put fixtures under the Windows temp dir when the code under test skips protected folders: `%TEMP%` lives in `AppData`.
- Never rely on directory listing order. When an outcome could depend on which entry comes first (hardlinks, duplicates), test both orders.
- Pick system paths that exist on every Unix the test runs on: `/System` is macOS-only, and Ubuntu 24.04 is usr-merged (`/bin` → `/usr/bin`).
- Gate platform-only code with `#[cfg(...)]`, or `cfg_attr(not(target_os = "…"), allow(dead_code))` scoped to the platforms that do not use it; clippy runs with `-D warnings` everywhere.

`release.yml` runs only on a tag, so `release-dry-run.yml` builds the same unsigned bundles monthly, on demand, and on PRs that touch the release workflow, bundle config, or dependency manifests.

## Profiling

Time a release scan of a real folder with `/usr/bin/time -l ./target/release/dustbunny-cli scan "$HOME" --no-progress --no-save --top 0 --depth 0 --json` and watch `sys`: a scan's cost is kernel time, not user time. `sample <pid> 8 -file out.txt` works on the running CLI without root; the release profile strips symbols, so tell frames apart by return address and read the "Sort by top of stack" summary. The sandbox refuses `hdiutil create`, so non-APFS volumes cannot be exercised with a disk image here.

## Testing UI changes

Pick the cheapest layer that can observe the behavior.

| What                                       | Use                                              | Assert on                                                                         |
| ------------------------------------------ | ------------------------------------------------ | --------------------------------------------------------------------------------- |
| Geometry, accounting, hit maths            | plain `#[test]`                                  | minimum sizes, byte and count conservation, ordering, pointer → item mapping      |
| Pages, dialogs, focus, keyboard, live data | `#[gpui::test]` with `VisualTestContext`         | state and effects after simulated input, as in `crates/dustbunny-gpui/src/app.rs` |
| Appearance, window chrome, system parts    | the running app on a fixture and a temp data dir | eyes, in dark, light and Arabic                                                   |

- A chart can look right and still be unusable: test the pointer → item mapping at known coordinates.
- Test the contract, not the implementation: a dialog traps focus and returns it, a splitter resizes from the keyboard.
- Test deletes, debloat, startup changes and uninstalls on fixtures or a virtual machine, never on real files or settings without asking.

## Conventions

- Every destructive path goes through `cleanup::validate_path_for_cleanup`; never delete a path a view hands over unchecked.
- Start child processes with `dustbunny_core::process::command`, never `Command::new`: on Windows it sets `CREATE_NO_WINDOW`, without which every command-line tool the GUI runs flashes a console window. Canonicalize roots and paths you compare with `paths::strip_verbatim` applied, since Windows hands back `\\?\C:\` forms that match nothing else.
- The Trash is not reachable with `open`: LaunchServices refuses the folder (`-54`) and revealing it selects a hidden item, which shows its parent (the home folder). `open::open_trash` asks Finder to open the trash and activate it — without the activation its window opens behind the app.
- Cleanup detection is platform-profiled in `cleanup_env`: the walker consumes `CleanupEnvironment` (root kinds, name tables, installed-app catalog). Keep name-only `classify_existing` for the duplicate pass; add platform behavior through the profile tables and tests that build fake profiles for macOS, Linux, and Windows rather than `cfg` checks in the walker.
- Desktop scans persist a history record (`meta.json` + `coverage.json`), never `tree.bin`; scans stay in memory for the session, and live or cleanup changes update only the record's live counters, never the totals and catalog it measured. `AppState::new` drops persisted trees on launch. The CLI `scan --save` still writes full snapshots, so the app's startup migration removes those trees from the shared data dir.
- Call `dustbunny-core` directly and off the main thread, through `store::call` and `store::load`; a view never blocks. The live watcher lists a directory before taking the tree write lock and reconciles it by name in one pass.
- Page layout goes through `Page` in `src/page.rs`: a fixed header over the page's scroller. UI paths in this section are inside `crates/dustbunny-gpui`.
- Page-level waits paint nothing: the calls behind them are kept fast (warmed disk identity, concurrent macOS probes, a startup prefetch for the debloat overview), so a placeholder would only flash. The spinner stays for an in-place action already on screen — a button, a row, a refresh. The exception is a wait the platform makes slow regardless: the System Optimization overview spends seconds in PowerShell on Windows, so its page draws a skeleton for exactly as long as the read is pending.
- Volume grouping is `volumes::list_volumes_with_disks`: macOS resolves the physical disk with `diskutil`, Linux with `/proc/mounts` + sysfs, Windows with `IOCTL_STORAGE_GET_DEVICE_NUMBER`. Scans keep using the cheap `list_volumes`; the home screen groups by `disk_id`.
- Platform probes that shell out run their independent reads concurrently (`std::thread::scope`), and the volume watcher fills the disk identity cache at startup so the first volume listing does not pay for `diskutil`.
- No commentary comments: never add a note that explains a change, justifies a value, or narrates a design decision (a palette shift, what a rule used to be). Token tables and data stay bare — a comment is only for non-obvious behaviour of the code that follows it, so do not add one unless the code cannot say it itself. A known limit is marked `shortcut: <the limit>, <when to upgrade>`.
- Lay out with the logical helpers (`LogicalStyledExt`, `JustifyDir`) so Arabic mirrors; charts and tooltips keep physical coordinates.
- The interface is borderless: surfaces separate by a tone step (`bg` → `surface` → `surface_raised`) plus one soft token shadow (`shadow_card`, `shadow_raised` on hover), never by a rule, and always from the scale rather than a hand-written value. The accent marks data only. `docs/design-system.md` is the reference, and the tests in `src/theme.rs` hold the contrast contract.
- An action is either an `IconButton` (round, icon only; its label is the accessible name and the tooltip) or a `Button` that keeps its words — never an icon beside a label on an action. Hover hints go through `Hint` (`src/components/tooltip.rs`). A path or name that may not fit is a `cut_text`, which explains itself only when some of it is missing.
- Theme colours live in the `tokens!` table of `src/theme.rs`, dark then light; views read them through `tokens(cx)` and never write a hex. `warning` is warning text while `warning_mark` is a warning fill.
- Chart motion is `src/charts/motion.rs`: identity-keyed shapes approach the layout exponentially, entering shapes open and dropped ones fade. Reduced motion adopts layouts at once.
- Search and text inputs use `SearchField` and `TextField` (`src/components/field.rs`): they own the box, the focus treatment and the clear affordance.
- Every modal goes through `open_modal` with a `DialogFrame`, its button row in `dialog_actions`; a yes-or-no question is `confirm`.
- Build UI from `src/components` before writing markup, and look there first: choices, waits, empty states, section heads, disclosure rows, review lists, selection bars, notices, tags, figures and preferences all have a control. A new shared pattern goes there, not into a feature.
- Warnings and errors stay inline, with the control, row, section, dialog or page that owns them, until dismissed; a success shows in the shared bottom-center `Callout` and clears itself. Publish both through `Feedback` (`inline_feedback`, `row_feedback`).
- UI strings belong in `locales/*.json`; run `cargo test -p dustbunny-gpui i18n`.
- Snapshot/index formats are versioned; bump the format and document migrations.
- macOS draws the legacy traffic lights (16pt, lower) for a binary linked below SDK 26 or run before macOS 26, so releases build on `macos-26` and `src/chrome.rs` measures the native button height to centre them in the title row.
- Window chrome is `src/chrome.rs`. macOS keeps the native traffic lights. Windows and Linux have no native title bar: the app draws the caption buttons over a title row the page header shares, Segoe Fluent Icons (MDL2 Assets on Windows 10) on Windows and round GNOME-style ones on Linux. Drag regions are `drag_strip`. `window-state.json` and `ui-state.json` are per-machine UI state.
- The macOS Liquid Glass icon is `icons/AppIcon.icon`, compiled to `icons/Assets.car` and added to the app only on macOS by `cargo xtask bundle`; run `cargo xtask icons` after editing the document. It also exports the full-bleed `assets/icon-source.png` from that same document with Icon Composer's `ictool`, regenerates the cross-platform icons from it, and rebuilds `icon.icns` from an 824-in-1024 copy with a baked ambient shadow, because macOS 15 and earlier still use Apple's legacy icon grid. `icons` in `packager.json` is the cross-platform list.
- Interface icons are Phosphor SVGs in `crates/dustbunny-gpui/assets/icons`, named `<icon>-<weight>.svg`. Copy new ones from `assets/<weight>` in the `phosphor-icons/core` repository; regular files there have no weight in their name.
- Update signing key is outside the repo (`~/.dustbunny/updater.key`); never commit it.
- Quick Look peeks go through the shared `QLPreviewPanel` in `src/services/quick_look.rs`.
