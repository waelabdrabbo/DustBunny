# Updates

`crates/dustbunny-gpui/src/services/updater.rs` checks the feed, downloads the package, and installs it. Every update artifact is signed with a minisign key and verified against the public key built into that file before installation.

## Current setup

- Public key: `PUBLIC_KEY` in `updater.rs`.
- Endpoint: a constant in `updater.rs` ( `https://github.com/waelabdrabbo/DustBunny/releases/latest/download/latest.json`).
- Updater artifacts: `cargo xtask bundle` signs them when `CARGO_PACKAGER_SIGN_PRIVATE_KEY` is set. The signature records the version, and the app refuses a package signed for another one.
- The private key for this workspace was generated at `~/.tauri/dustbunny-updater.key` (no password) and must never be committed. Add its contents to the GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if you set one).
- Release workflow: `.github/workflows/release.yml` uploads the signed bundles and their `.sig` files to a draft GitHub Release, then `cargo xtask update-feed` writes `latest.json` from those signatures. See [releasing.md](releasing.md).

## Publishing a release

Follow [releasing.md](releasing.md): bump the version, push a `v*` tag, then publish the draft. Existing installations check at most once per day (or manually in Settings → Updates), download, verify, install, and relaunch.

## Rehearsing an update

`DUSTBUNNY_UPDATE_FEED` and `DUSTBUNNY_UPDATE_KEY` replace the feed address and the public key while compiling; a finished app ignores them. Generate a throwaway key with `target/packager/bin/cargo-packager signer generate`, build an old and a new version with both variables set, write the feed with `cargo xtask update-feed`, serve the folder on localhost, and update the old copy with a temporary `DUSTBUNNY_DATA_DIR`. Never set them for a release.

## Platform notes

- **macOS**: production updates require a signed/notarized `.app`; unsigned local builds may be blocked by Gatekeeper. The updater replaces the app bundle, then the app restarts.
- **Windows**: per-user NSIS installs avoid elevation. MSI/per-machine installs may prompt for elevation.
- **Linux**: AppImage updates in place. Each release also embeds `gh-releases-zsync` update information plus `X-AppImage-*` desktop-entry metadata and publishes its `.AppImage.zsync`, so AppImageUpdate and AppManager can detect releases and apply delta updates. deb/rpm installation may require elevation; the updater reports failures.
- Avoid starting an update while a cleanup is running; the current UI does not hard-block it yet.

## Trust

The feed response itself is not trusted; the artifact signature and version are verified by the app. Keep the private key offline, rotate only with a release that every installed client can verify.
