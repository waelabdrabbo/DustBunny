# CI and releasing

Five GitHub Actions workflows live in `.github/workflows`, and `.github/dependabot.yml` keeps the actions and dependencies current with monthly grouped PRs.

| Workflow              | Runs on                                                                                                    | Does                                                                                                                           |
| --------------------- | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `ci.yml`              | pushes to `main`, every PR                                                                                 | text and formatting checks, Rust fmt/clippy/test and an app build on macOS, Linux and Windows, a CLI smoke test                |
| `release.yml`         | a pushed `v*` tag                                                                                          | checks the tag against the app version, runs `ci.yml`, opens a draft release, builds and uploads the bundles and `latest.json` |
| `release-dry-run.yml` | the 1st of each month, a manual run, PRs touching the release workflow, app config or dependency manifests | builds the same bundles unsigned and uploads nothing, so a broken release build shows up before a tag                          |
| `homebrew.yml`        | a published (non-pre) release, or a manual run                                                             | writes `Casks/dustbunny.rb` in `waelabdrabbo/homebrew-tap` with the universal DMG's checksum                                   |
| `winget.yml`          | a published (non-pre) release, or a manual run                                                             | opens a pull request on `microsoft/winget-pkgs` for `WaelAbdrabbo.DustBunny` with the NSIS installer                           |

## Cutting a release

1. Bump the version in the `[workspace.package]` table in `Cargo.toml`. The release fails if the tag disagrees with it.
2. Commit, then tag and push: `git tag v0.2.0 && git push origin v0.2.0`. A tag with a hyphen (`v0.2.0-beta.1`) becomes a prerelease and is skipped by the cask.
3. When the run finishes, review the draft on the Releases page: a universal signed and notarized `.dmg` plus the updater `.app.tar.gz`, an NSIS installer, an AppImage with its `.zsync`, and a `.deb`, their `.sig` files, and `latest.json`.
4. Publish the draft. Installed apps see the update from that moment (the feed is `releases/latest/download/latest.json`, which ignores drafts), `homebrew.yml` updates the tap, and `winget.yml` opens the WinGet pull request.

Re-running a failed release job reuses the existing draft for the tag.

## Repository secrets

| Secret                               | Used for                                                                                                |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| `TAURI_SIGNING_PRIVATE_KEY`          | updater signatures: the contents of `~/.tauri/dustbunny-updater.key` (the name predates cargo-packager) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password; leave unset when the key has none                                                         |
| `APPLE_CERTIFICATE`                  | the Developer ID Application certificate as base64 `.p12`                                               |
| `APPLE_CERTIFICATE_PASSWORD`         | the `.p12` export password                                                                              |
| `APPLE_SIGNING_IDENTITY`             | e.g. `Developer ID Application: Your Name (TEAMID)`                                                     |
| `APPLE_ID`                           | the Apple account that notarizes                                                                        |
| `APPLE_PASSWORD`                     | an app-specific password for that account (appleid.apple.com → Sign-In and Security)                    |
| `APPLE_TEAM_ID`                      | the ten-character team ID                                                                               |
| `HOMEBREW_TAP_TOKEN`                 | a fine-grained token with Contents read/write on `waelabdrabbo/homebrew-tap` only                       |
| `WINGET_TOKEN`                       | a classic token with the `public_repo` and `workflow` scopes; fine-grained tokens are not supported     |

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

## Bundles

`cargo xtask bundle [--target <triple>] [--bundles app,dmg]` (`crates/xtask`) builds `crates/dustbunny-gpui`, names the binary `dustbunny`, and packages it with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) into `target/[triple/]release/bundle`. The settings are in `crates/dustbunny-gpui/packager.json`; the task adds the version and the macOS-only parts. The identifier, publisher, installer names and signature format are the ones installed copies expect, including 0.1.2 and earlier, which were Tauri apps: do not change them.

It installs cargo-packager into `target/packager` at a pinned commit, because 0.11.8 neither records the version in signatures nor lets the desktop file keep its name. Move the pin to the first release that does.

Signing follows the environment: `CARGO_PACKAGER_SIGN_PRIVATE_KEY` signs the updater files, `APPLE_SIGNING_IDENTITY` signs the app (ad hoc without it), and `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID`, or a saved `APPLE_KEYCHAIN_PROFILE`, notarize it. The task fails when notarization was asked for and the app has no ticket.

The `.deb` dependencies in `packager.json` are the libraries the app links or loads; extend the list when a new one is added.

## AppImage update metadata

The AppImage desktop entry carries `X-AppImage-Name`, `X-AppImage-Homepage`, `X-AppImage-UpdateURL`, `X-AppImage-Arch` and an `X-AppImage-Version` taken from the build, so managers such as AppManager can identify it. The AppImage shares the `.deb` desktop template, so `deb.desktopTemplate` points at `crates/dustbunny-gpui/linux.desktop`. That file is generated from `linux.desktop.in` beside it by `cargo xtask bundle` before packaging (the version comes from the workspace, the URL from `homepage` in `packager.json`, the arch from the machine) and is gitignored.

The same task renders `linux.metainfo.xml` from `linux.metainfo.xml.in`. The `.deb` and the AppImage install it as `/usr/share/metainfo/DustBunny.metainfo.xml`, which is where software centers read the app name, icon, license and release from. The component ID must stay equal to the launcher file name, `DustBunny.desktop` (`linux.desktopFileName` in `packager.json`): GNOME Software looks up a package installed from a local `.deb` by that name and ignores the metainfo when they differ. `appstreamcli` warns that the ID is not a reverse domain name, which is expected; the release date is the build date, or `SOURCE_DATE_EPOCH` when it is set. Its screenshots load from `docs/screenshots` at the release tag, so keep the listed files in the repository when tagging. Check edits with `appstreamcli validate` and allow only that warning. The `.deb` also installs `LICENSE` as `/usr/share/doc/dust-bunny/copyright`, where Debian expects a package's license.

The release workflows set `UPDATE_INFORMATION` to a `gh-releases-zsync` pointer at the versioned `.AppImage.zsync`. appimagetool embeds that pointer in the AppImage, and `cargo xtask bundle` writes the `.zsync` beside it with `zsyncmake`, from the `zsync` package; the upload step publishes it and makes a matching `.zsync` for the stable-named copy. `cargo xtask verify-appimage` checks the desktop entry and embedded update information and the `.zsync` checksum before upload. Local AppImage builds get the desktop metadata; they embed update information only when `UPDATE_INFORMATION` is set.

The Linux bundles build on `ubuntu-22.04`, the oldest still-supported Ubuntu LTS that the AppImage catalog tests on, so the AppImage does not require a newer glibc. The stable copy is `DustBunny-x86_64.AppImage`; AppImage filenames must not contain "Linux".
