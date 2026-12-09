# Privacy

DustBunny runs on your computer and keeps what it learns about your files there. It has no account, no analytics, no telemetry, no advertising, and no crash reporting, and it does not send your file names, paths, or scan results anywhere.

## What stays on your computer

DustBunny stores its data in a local folder:

- Windows: `%LOCALAPPDATA%\dustbunny`
- macOS: `~/Library/Application Support/DustBunny`
- Linux: `~/.local/share/dustbunny`

That folder holds your settings, scan history (totals, coverage, and the largest files and folders of each scan; the command-line `scan --save` also keeps the full scan), the Dust Index if you build one, a journal of cleanup actions, and, for System Optimization, a baseline of the settings it changed so they can be restored. Window size and similar interface preferences are kept by the app's web view in the same user profile.

Nothing in this folder leaves your computer unless you export it yourself. Deleting the folder removes all of it.

## When DustBunny goes online

DustBunny connects to the internet only in these cases:

- **Update checks.** About once a day, and when you choose _Check for updates_, it downloads `latest.json` from DustBunny's GitHub Releases page to see whether a new version exists. If you install an update, the installer comes from the same place. GitHub receives the request like any web request, including your IP address, under [GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement). You can turn automatic checks off in Settings.
- **Remote scans you set up.** An SSH scan connects to the server you name, and a cloud scan runs the `rclone` program you installed against the provider you configured. These scans are read-only. DustBunny keeps SSH passwords in memory only for the connection and never stores cloud tokens; rclone keeps its own configuration.
- **Restoring Microsoft Store apps.** If you restore a Windows app that System Optimization removed, DustBunny may ask WinGet to reinstall it, and WinGet downloads it from Microsoft.

Package managers that DustBunny can call on your request, such as Homebrew or WinGet, follow their own privacy policies.

## Permissions

On macOS, Full Disk Access lets DustBunny measure protected folders. It uses that access only to read sizes and metadata for the scans and cleanups you start. Cleanup moves files to the Trash or Recycle Bin by default, and only after you review the plan.

## Changes

Changes to this policy are made in this file, and its history is public in the repository.

## Contact

Questions about privacy: open an issue at <https://github.com/waelabdrabbo/DustBunny/issues>.
