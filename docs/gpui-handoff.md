# Native app handoff: continue on Windows

Status on 24 December 2026, branch `gpui`. Delete this file when the native app replaces the Tauri one.

## Start here

Open the repository on the Windows PC and give the agent this prompt:

> Read `AGENTS.md` and `docs/gpui-handoff.md`. Continue the GPUI migration on Windows: get `crates/dustbunny-gpui` to build, pass clippy and its tests, then work through the "To do on Windows" list. Do not modify or delete `src` or `src-tauri`. Commit or push only when I ask, and do not open a pull request.

## Goal

Replace the desktop interface (Tauri + React, in `src-tauri` and `src`) with a native Rust one in `crates/dustbunny-gpui`, built on `gpui` and `gpui-component`, with the same features, look and behavior.

| Phase                                                                       | State                                              |
| --------------------------------------------------------------------------- | -------------------------------------------------- |
| 0–2: plan, shell, shared components                                         | done                                               |
| 3: scan, charts, cleanup, history                                           | done                                               |
| 4: runtimes, status, debloat, remote scans, settings, help, quick search    | done                                               |
| 5: parity audit, packaging, release files                                   | done on Apple silicon; Windows and Linux never run |
| Cutover: switch the release to the native app, remove `src` and `src-tauri` | **not approved, not started**                      |

All of it was written and checked on macOS. The Windows code in the new crate **has never been compiled**, so expect compile errors, clippy warnings and unused imports first.

## Rules agreed for this work

1. Do not modify or delete `src` or `src-tauri` until the owner approves the cutover in so many words. They are the reference for every parity question.
2. Look up `gpui` and `gpui-component` signatures in the pinned source before using them (`.cargo-home/registry/src/*/gpui-0.3.0`, `gpui_platform_windows-0.3.0`, `gpui-component-1.1.0`, `gpui-base-1.1.0`). The pins are exact on purpose.
3. Use `crates/dustbunny-core` directly. No duplicated scanner, cleanup or status logic, and no JSON bridge. Call it off the main thread (`store::call`, `store::load`).
4. Keep every invariant in `AGENTS.md`: cleanup path validation, `dustbunny_core::process::command`, `paths::strip_verbatim`, pull-only system status, and the debloat baseline and history.
5. No commentary comments. A known limit is marked `shortcut: <the limit>, <when to upgrade>`.
6. Every string comes from `src/i18n/locales/*.json`, and Arabic mirrors the layout.
7. Prefer a component in `src/components` of the new crate over new markup, and the smallest change that fully works.
8. For looks, match what the current app shows on screen, even where its CSS says otherwise.
9. Test deletes, debloat, startup changes and uninstalls on fixtures or a virtual machine, never on the owner's real files or settings without asking.
10. A slow page load is a defect: cache and measure in the background, do not add a spinner.

## Set up the PC

- Visual Studio Build Tools with "Desktop development with C++" and a Windows 11 SDK.
- Rust stable, 1.100 or newer, for `x86_64-pc-windows-msvc`.
- Node 24 and pnpm 12.6.0.
- WebView2, already part of Windows 11, to run the current app next to the new one.
- About 30 GB free for build output.

Clone with LF line endings, or Prettier and text comparisons will see changes that are not there. Keep the path short, because the dependency tree is deep.

```powershell
git config --global core.longpaths true
git clone -c core.autocrlf=input -b gpui https://github.com/waelabdrabbo/DustBunny.git C:\dev\DustBunny
```

In every new PowerShell window, from the repository root:

```powershell
$env:CARGO_HOME = "$PWD\.cargo-home"
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
```

Always use that Cargo home. Switching between it and the default one recompiles everything.

## Build, run and check

```powershell
pnpm install --frozen-lockfile
cargo build -p dustbunny-gpui
cargo clippy -p dustbunny-gpui --all-targets -- -D warnings
cargo test -p dustbunny-gpui
cargo fmt --all --check
```

CI also runs clippy and the tests for the whole workspace. That includes `src-tauri`, which needs `dist`, so run `pnpm build` once before `cargo clippy --workspace`.

Run the new app on its own data folder:

```powershell
$env:DUSTBUNNY_DATA_DIR = "$env:TEMP\dustbunny-gpui-test"
.\target\debug\dustbunny-gpui.exe --path C:\some\fixture
```

Without that variable it uses a `gpui-preview` folder inside the normal data folder, so it never touches the installed app's data. `DUSTBUNNY_GALLERY=1` opens the component gallery.

Run the current app with `pnpm tauri:dev` to compare the two side by side.

Build the installer. The updater files need the release signing key, so leave them out. PowerShell strips quotes from inline JSON, so put the setting in a file:

```powershell
'{"bundle":{"createUpdaterArtifacts":false}}' | Set-Content "$env:TEMP\no-updater.json"
node scripts/bundle-native.mjs --bundles nsis --config "$env:TEMP\no-updater.json"
```

## To do on Windows

Work in this order. Paths are inside `crates/dustbunny-gpui/src` unless they say otherwise.

1. **Compile, clippy, tests.** Code only Windows compiles is in `services/app_icon.rs`, `services/updater.rs`, `services/privileged.rs`, `services/open.rs`, `services/shell_integration.rs`, `services/debloat.rs`, `services/alerts.rs`, `features/search/panel.rs` and `chrome.rs`.
2. **Executable resources** (`build.rs` of the crate). It adds the icon and version, while `gpui` adds the application manifest. Confirm that they link together and that the program has per-monitor DPI awareness and Common Controls 6.
3. **Window frame** (`chrome.rs`): minimize, maximize and close, the red close hover, dragging, double-click to maximize, resizing from every edge, and Snap Layouts when the pointer rests on maximize. Check that the sidebar toggle and page header line up in the 48 px title row, also when maximized.
4. **Fonts.** The caption glyphs use Segoe Fluent Icons, which Windows 10 lacks; the current app falls back to Segoe MDL2 Assets and this one does not yet. Check Inter, the monospace font, and Arabic with vowel marks ("معطّل").
5. **Display scale** at 125 %, 150 % and with two monitors of different scale. Quick search opens on the monitor with the pointer, but `holds_pointer` in `features/search/panel.rs` assumes 100 %.
6. **System parts:** tray icon and menu, global shortcut, notifications, open at login, single instance, the Explorer "Scan with DustBunny" entry, opening the Recycle Bin, reveal in Explorer, file icons, and dropping a folder on the window.
7. **Pages with Windows data:** disks and drive letters, System status sensors, Applications and uninstall, Startup, System Optimization (PowerShell takes seconds; the page should draw its skeleton meanwhile), Dev & AI, and administrator prompts. No console window may flash.
8. **Parity pass** against the current app: every page and dialog, dark, light and Arabic, with the sidebar open and collapsed.
9. **Installer:** install, update over the current version, uninstall. Test an update install in a virtual machine.

## Already done, so do not redo it

- 219 native app tests and 517 core tests pass on macOS. Formatting and clippy are clean, apart from a warning that `notify` is unused in `crates/dustbunny-core/Cargo.toml`.
- Main pages, scan tabs, Settings, Help and History were compared with the current app on macOS. Light and Arabic were compared on three pages each.
- `vendor/gpui_platform_apple` is a copy of the 0.3.0 crate with one changed line, which puts Arabic marks above their letters on macOS. `[patch.crates-io]` in the root `Cargo.toml` selects it. Windows does not use it, but keep it.
- CI builds the native app on all three systems, and `release-dry-run.yml` packages both apps. Pushing this branch starts neither. Either can be started by hand for the branch from the Actions tab.

## Not checked anywhere

Real SSH and cloud scans, a real uninstall, applying startup or debloat changes, open at login, the global shortcut, installing an update, tray menu clicks, macOS notarization, Intel Macs, and all of Linux.

## Cutover, only after approval

- `services/autostart.rs`: login item name back to `DustBunny`. `state.rs`: use the normal data folder.
- Move the icons and Linux templates out of `src-tauri`, then update `crates/dustbunny-gpui/tauri*.conf.json`, its `build.rs`, `scripts/appimage-desktop.mjs` and `scripts/verify-appimage.mjs`. The translations live in `src/i18n/locales` and must move too.
- `release.yml`: use the inputs under "Native app bundles" in `docs/releasing.md`, and read the version from the new place.
- `ci.yml`: drop the frontend jobs and `cargo build -p dustbunny-app`.
- Update `AGENTS.md` and the docs, then remove `src` and `src-tauri`.
- Known limit: the Linux `.deb` will list two WebKit and GTK libraries the native app does not need, because the Tauri bundler always adds them.
