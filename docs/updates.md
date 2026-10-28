# Updates

DustBunny uses `tauri-plugin-updater`. Every update artifact is signed with a minisign key and verified against the public key baked into `src-tauri/tauri.conf.json` before installation.

## Current setup

- Public key: `src-tauri/tauri.conf.json` → `plugins.updater.pubkey`.
- Endpoint: `plugins.updater.endpoints` (currently `https://github.com/waelabdrabbo/DustBunny/releases/latest/download/latest.json`).
- Updater artifacts: `bundle.createUpdaterArtifacts = true`.
- The private key for this workspace was generated at `~/.tauri/dustbunny-updater.key` (no password) and must never be committed. Add its contents to the GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if you set one).
- Release workflow: `.github/workflows/release.yml` builds signed bundles, lets `tauri-action` upload `.sig` files and `latest.json`, and publishes a GitHub Release.

## Publishing a release

1. Bump the version in `package.json`, `Cargo.toml` workspace, `src-tauri/Cargo.toml` (inherited), and `src-tauri/tauri.conf.json`.
2. Add the signing key to repository secrets if not present.
3. Tag and push: `git tag v0.1.1 && git push origin v0.1.1`.
4. The release workflow changes the updater endpoint to the repository's release feed, builds macOS/Windows/Linux artifacts, signs them, and uploads `latest.json`.
5. Existing installations check at most once per day (or manually in Settings → Updates), download, verify, install, and relaunch.

## Platform notes

- **macOS**: production updates require a signed/notarized `.app`; unsigned local builds may be blocked by Gatekeeper. The updater replaces the app bundle, then the app restarts.
- **Windows**: per-user NSIS installs avoid elevation. MSI/per-machine installs may prompt for elevation.
- **Linux**: AppImage updates in place. deb/rpm installation may require elevation; the updater reports failures.
- Avoid starting an update while a cleanup is running; the current UI does not hard-block it yet.

## Local testing

A static local feed can be used with a development build and a development signing key by setting an HTTP endpoint and `dangerousInsecureTransportProtocol` in a local-only config merge. Do not ship that configuration. Build a lower version, serve `latest.json` plus a signed artifact over loopback, then use *Check for updates* → *Download and install*.

## Trust

The feed response itself is not trusted; the artifact signature and version are verified by Tauri. Keep the private key offline, rotate only with a release that every installed client can verify.
