# CI and releasing

Five GitHub Actions workflows live in `.github/workflows`, and `.github/dependabot.yml` keeps the actions and dependencies current with monthly grouped PRs.

| Workflow              | Runs on                                                                                                    | Does                                                                                                                                        |
| --------------------- | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `ci.yml`              | pushes to `main`, every PR                                                                                 | frontend checks, Rust fmt/clippy/test and an app build on macOS, Linux and Windows, a CLI smoke test                                        |
| `release.yml`         | a pushed `v*` tag                                                                                          | checks the tag against the app version, runs `ci.yml`, opens a draft release, builds and uploads the bundles                                |
| `release-dry-run.yml` | the 1st of each month, a manual run, PRs touching the release workflow, app config or dependency manifests | builds the same bundles unsigned, for the shipping and the native app, and uploads nothing, so a broken release build shows up before a tag |
| `homebrew.yml`        | a published (non-pre) release, or a manual run                                                             | writes `Casks/dustbunny.rb` in `waelabdrabbo/homebrew-tap` with the universal DMG's checksum                                                |
| `winget.yml`          | a published (non-pre) release, or a manual run                                                             | opens a pull request on `microsoft/winget-pkgs` for `WaelAbdrabbo.DustBunny` with the NSIS installer                                        |

## Cutting a release

1. Bump the version in `package.json`, the `[workspace.package]` table in `Cargo.toml`, and `src-tauri/tauri.conf.json`. The release fails if the tag disagrees with any of them.
2. Commit, then tag and push: `git tag v0.2.0 && git push origin v0.2.0`. A tag with a hyphen (`v0.2.0-beta.1`) becomes a prerelease and is skipped by the cask.
3. When the run finishes, review the draft on the Releases page: a universal signed and notarized `.dmg` plus the updater `.app.tar.gz`, an NSIS installer, an AppImage with its `.zsync`, and a `.deb`, their `.sig` files, and `latest.json`.
4. Publish the draft. Installed apps see the update from that moment (the feed is `releases/latest/download/latest.json`, which ignores drafts), `homebrew.yml` updates the tap, and `winget.yml` opens the WinGet pull request.

Re-running a failed release job reuses the existing draft for the tag.

## Repository secrets

| Secret                               | Used for                                                                                            |
| ------------------------------------ | --------------------------------------------------------------------------------------------------- |
| `TAURI_SIGNING_PRIVATE_KEY`          | updater signatures: the contents of `~/.tauri/dustbunny-updater.key`                                |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password; leave unset when the key has none                                                     |
| `APPLE_CERTIFICATE`                  | the Developer ID Application certificate as base64 `.p12`                                           |
| `APPLE_CERTIFICATE_PASSWORD`         | the `.p12` export password                                                                          |
| `APPLE_SIGNING_IDENTITY`             | e.g. `Developer ID Application: Your Name (TEAMID)`                                                 |
| `APPLE_ID`                           | the Apple account that notarizes                                                                    |
| `APPLE_PASSWORD`                     | an app-specific password for that account (appleid.apple.com → Sign-In and Security)                |
| `APPLE_TEAM_ID`                      | the ten-character team ID                                                                           |
| `HOMEBREW_TAP_TOKEN`                 | a fine-grained token with Contents read/write on `waelabdrabbo/homebrew-tap` only                   |
| `WINGET_TOKEN`                       | a classic token with the `public_repo` and `workflow` scopes; fine-grained tokens are not supported |

Export the certificate from Keychain Access (My Certificates → the Developer ID Application entry, with its private key → Export as `.p12`), then encode it:

```bash
base64 -i DeveloperID.p12 | pbcopy
```

The build job stops before compiling when a required secret is missing, and the macOS job checks the result with `codesign`, `spctl` and `stapler` before it finishes.

## Homebrew tap

Create the public repository `waelabdrabbo/homebrew-tap` once, with a `README.md` so it has a default branch. After the first published release, users install with:

```bash
brew install --cask waelabdrabbo/tap/dustbunny
```

The cask sets `auto_updates true`, so `brew upgrade` leaves updates to the in-app updater. To rewrite the cask for an existing release, run **Homebrew cask** from the Actions tab with its tag.

## WinGet

WinGet adds new versions only to a package that already exists in `microsoft/winget-pkgs`, so the first version goes in by hand:

1. Fork `microsoft/winget-pkgs` under `waelabdrabbo`. The workflow opens its pull requests from that fork.
2. After the first published release, create the manifest with Microsoft's `wingetcreate`, from a Windows machine:

   ```powershell
   winget install Microsoft.WingetCreate
   wingetcreate new https://github.com/waelabdrabbo/DustBunny/releases/download/v0.1.0/DustBunny_0.1.0_x64-setup.exe
   ```

   Use the identifier `WaelAbdrabbo.DustBunny`, then let `wingetcreate` submit the pull request.

3. Once a WinGet maintainer merges it, every later release is submitted by `winget.yml`. Users install with `winget install WaelAbdrabbo.DustBunny`.

Each submission is still reviewed by the WinGet maintainers before it reaches users, usually within a day or two.

## Windows and Linux

The Windows installer is not code-signed. Installs through WinGet usually avoid the SmartScreen prompt, while a browser download shows it (More info → Run anyway) until the installer builds reputation. SignPath Foundation offers free signing for open-source projects once the repository is public with a release history. Linux bundles need no signing.

## Native app bundles

`node scripts/bundle-native.mjs` takes the arguments of `tauri build`. It builds `crates/dustbunny-gpui`, names the binary `dustbunny`, and hands it to `tauri bundle` with the config in that crate, so the identifier, installers, signatures and `latest.json` stay the ones installed copies expect. To release the native app instead of the Tauri one, give the `tauri-action` step of `release.yml` these inputs, and install `libxkbcommon-x11-dev libwayland-dev libfontconfig-dev` on Linux:

```yaml
projectPath: crates/dustbunny-gpui
tauriScript: node ../../scripts/bundle-native.mjs
```

The Tauri bundler always lists `libwebkit2gtk-4.1-0` and `libgtk-3-0` as dependencies of the `.deb`, although the native app uses neither.

## AppImage update metadata

The AppImage desktop entry carries `X-AppImage-Name`, `X-AppImage-Homepage`, `X-AppImage-UpdateURL`, `X-AppImage-Arch` and an `X-AppImage-Version` taken from the build, so managers such as AppManager can identify it. Tauri shares the `.deb` desktop template with the AppImage, so `bundle.linux.deb.desktopTemplate` points at `src-tauri/linux.desktop`. That file is generated from `src-tauri/linux.desktop.in` by `scripts/appimage-desktop.mjs` in the `beforeBundleCommand` hook (the version comes from `tauri.conf.json`, the URL from `bundle.homepage`, the arch from the Tauri target) and is gitignored.

The same script renders `src-tauri/linux.metainfo.xml` from `src-tauri/linux.metainfo.xml.in`. The `.deb` and the AppImage install it as `/usr/share/metainfo/DustBunny.metainfo.xml`, which is where software centers read the app name, icon, license and release from. The component ID must stay equal to the launcher file name, `DustBunny.desktop` (Tauri names it after `productName`): GNOME Software looks up a package installed from a local `.deb` by that name and ignores the metainfo when they differ. `appstreamcli` warns that the ID is not a reverse domain name, which is expected; the release date is the build date, or `SOURCE_DATE_EPOCH` when it is set. Its screenshots load from `docs/screenshots` at the release tag, so keep the listed files in the repository when tagging. Check edits with `appstreamcli validate` and allow only that warning. The `.deb` also installs `LICENSE` as `/usr/share/doc/dust-bunny/copyright`, where Debian expects a package's license.

The release workflows set `UPDATE_INFORMATION` to a `gh-releases-zsync` pointer at the versioned `.AppImage.zsync`. The Linux runners install `zsync` (for `zsyncmake`) so appimagetool embeds that pointer in the AppImage and writes the `.zsync` to its working directory, `src-tauri`, from where the workflow moves it next to the AppImage; the upload step publishes it and makes a matching `.zsync` for the stable-named copy. `scripts/verify-appimage.mjs` checks the desktop entry and embedded update information and the `.zsync` checksum before upload. Local AppImage builds get the desktop metadata; they embed update information only when `UPDATE_INFORMATION` is set.

The Linux bundles build on `ubuntu-22.04`, the oldest still-supported Ubuntu LTS that the AppImage catalog tests on, so the AppImage does not require a newer glibc. The stable copy is `DustBunny-x86_64.AppImage`; AppImage filenames must not contain "Linux".
