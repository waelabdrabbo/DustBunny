# Updates

DustBunny uses `tauri-plugin-updater`. Every update artifact is signed with a minisign key and verified against the public key baked into `src-tauri/tauri.conf.json` before installation.

## Current setup

- Public key: `src-tauri/tauri.conf.json` → `plugins.updater.pubkey`.
- Endpoint: `plugins.updater.endpoints` (currently `https://github.com/waelabdrabbo/DustBunny/releases/latest/download/latest.json`).
- Updater artifacts: `bundle.createUpdaterArtifacts = true`.
- The private key for this workspace was generated at `~/.tauri/dustbunny-updater.key` (no password) and must never be committed. Add its contents to the GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if you set one).
- Release workflow: `.github/workflows/release.yml` builds signed bundles into a draft GitHub Release and lets `tauri-action` upload `.sig` files and `latest.json`. See [releasing.md](releasing.md).

## Publishing a release

Follow [releasing.md](releasing.md): bump the version, push a `v*` tag, then publish the draft. Existing installations check at most once per day (or manually in Settings → Updates), download, verify, install, and relaunch.

## Platform notes

- **macOS**: production updates require a signed/notarized `.app`; unsigned local builds may be blocked by Gatekeeper. The updater replaces the app bundle, then the app restarts.
- **Windows**: per-user NSIS installs avoid elevation. MSI/per-machine installs may prompt for elevation.
- **Linux**: AppImage updates in place. Each release also embeds `gh-releases-zsync` update information plus `X-AppImage-*` desktop-entry metadata and publishes its `.AppImage.zsync`, so AppImageUpdate and AppManager can detect releases and apply delta updates. deb/rpm installation may require elevation; the updater reports failures.
- Avoid starting an update while a cleanup is running; the current UI does not hard-block it yet.

## Local testing

A static local feed can be used with a development build and a development signing key by setting an HTTP endpoint and `dangerousInsecureTransportProtocol` in a local-only config merge. Do not ship that configuration. Build a lower version, serve `latest.json` plus a signed artifact over loopback, then use _Check for updates_ → _Download and install_.

## Trust

The feed response itself is not trusted; the artifact signature and version are verified by Tauri. Keep the private key offline, rotate only with a release that every installed client can verify.
