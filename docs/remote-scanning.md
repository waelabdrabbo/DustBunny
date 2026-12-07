# Remote scanning

DustBunny can measure two remote sources without copying their contents onto the local disk:

- **SSH** over the SFTP subsystem, using a password, a private key, or an ssh-agent.
- **Cloud drives** through [rclone](https://rclone.org/), which owns the provider OAuth flow and stores the tokens.

Both produce the same mutable tree, coverage report, chart, ledger, and search results as a local scan. Both are **read-only and point-in-time**: there is no live watcher, no cleanup, no delete, and no remote content download.

## SSH

From the home screen choose **Remote scans → SSH server** and fill in:

- host and port (default 22),
- user,
- authentication: SSH agent, private key, or password,
- the remote folder (leave it empty for the home directory, or browse).

**Test connection** resolves the folder and verifies the host key before authenticating. A first-time host shows its algorithm and SHA-256 fingerprint; **Trust this host and continue** appends the key to `~/.ssh/known_hosts` (or to DustBunny's data directory when that file is not writable) and retries. A changed host key is refused, never overridden.

Notes:

- The server must expose the `sftp` subsystem. Shell-only SSH servers are not supported.
- `~/.ssh/config` host aliases supply `HostName`, `User`, `Port`, and `IdentityFile`. `ProxyJump` and `Match` blocks are not read, so the connection is always direct.
- SSH agent support depends on `SSH_AUTH_SOCK`; key files and passwords work on every platform. On Windows, agent support is limited to agents the SSH backend can reach.
- Servers that offer only keyboard-interactive authentication (not the SSH `password` method) may refuse a password connection; use a key or enable password authentication on the server. Host certificates signed by a CA are not matched against `known_hosts` in this release.
- Passwords and key passphrases are kept in memory for the connection attempt and are never written to history, settings, logs, or coverage.

## Cloud drives

Install rclone (`brew install rclone`, `winget install Rclone.Rclone`, or the instructions at <https://rclone.org/install/>), then open **Remote scans → Cloud drives** and choose **Check again**.

- Existing rclone remotes are listed with their provider type.
- **Connect Google Drive**, **OneDrive**, or **Dropbox** runs `rclone config create` with DustBunny-owned remote names (`dustbunny-gdrive`, `dustbunny-onedrive`, `dustbunny-dropbox`). The browser authorization happens in rclone; DustBunny never sees the token.
- Any other rclone remote can be configured in a terminal with `rclone config` and then scanned here.
- **Browse** lists folders through `rclone lsjson`; **Scan** streams a recursive listing and builds the tree. Sizes are logical sizes, so allocated bytes equal the file size for remote entries. Google Docs, Sheets, and similar native documents have no byte size in Drive metadata and appear as 0 B.
- If rclone is missing, the page shows install guidance and, when present, already-synced OneDrive/Google Drive/Dropbox folders that can be scanned locally.

## Behaviour and limits

| Area           | Behaviour                                                                                                                            |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Cleanup        | Refused by the backend for remote scans; the Cleanup tab is hidden.                                                                  |
| Live updates   | Off for remote scans; they are a snapshot of the moment they ran.                                                                    |
| Open/reveal    | Unavailable for remote paths; **Copy path** still works.                                                                             |
| History        | Records `origin` and a source badge. Cloud records rescan directly; SSH records reopen the connection dialog for the missing secret. |
| Index          | Remote origins are not indexed in this release.                                                                                      |
| Sizes          | Logical size only; allocated is recorded equal to size.                                                                              |
| Multiple roots | One remote root per scan; local multi-root scans are unchanged.                                                                      |
| Format         | Snapshot format 2 adds `origin`; older records load as local. The tree format is unchanged.                                          |

## Troubleshooting

- **Host key unknown**: compare the fingerprint out of band, then trust it. **Host key changed** is a hard stop; clear the stale entry from `~/.ssh/known_hosts` only after verifying the server.
- **Server rejected the key/password**: check the user, port, key permissions (`600`), and that the server permits the method.
- **No SFTP**: the account or server has disabled the subsystem.
- **rclone missing**: install it, then use **Check again**. The app also searches Homebrew, `/usr/local/bin`, and common Windows install locations.
- **rclone exits with an error**: the scan is not recorded; the partial tree stays in the session and the error tail is shown without secrets.
- **Browser never returns**: cancel the dialog; rclone's authorization can be repeated later.
- **An existing remote stopped authorizing**: run `rclone config reconnect <remote>:` in a terminal, then choose **Check again**. DustBunny reuses an existing remote instead of overwriting it.

## Try it locally

These recipes need only `rclone`; no cloud account or SSH host is required.

**SSH with a password**

```bash
mkdir -p /tmp/dustbunny-remote/docs /tmp/dustbunny-remote/photos
printf 'hello' > /tmp/dustbunny-remote/docs/notes.txt
dd if=/dev/zero of=/tmp/dustbunny-remote/photos/a.jpg bs=1024 count=12
rclone serve sftp /tmp/dustbunny-remote \
  --addr 127.0.0.1:2222 --user me --pass secret
```

In DustBunny: **Remote scans → SSH server**, host `127.0.0.1`, port `2222`, user `me`, password `secret`, folder `/`. Test, trust the new host key, then scan.

**SSH with a key**

```bash
ssh-keygen -q -t ed25519 -N "" -f /tmp/dustbunny-test-key
rclone serve sftp /tmp/dustbunny-remote \
  --addr 127.0.0.1:2222 --user me \
  --authorized-keys /tmp/dustbunny-test-key.pub
```

Choose **Private key** and `/tmp/dustbunny-test-key`.

**Cloud drive without an account (WebDAV)**

```bash
mkdir -p /tmp/dustbunny-cloud/docs /tmp/dustbunny-cloud/photos
printf 'hello' > /tmp/dustbunny-cloud/docs/notes.txt
dd if=/dev/zero of=/tmp/dustbunny-cloud/photos/a.jpg bs=1024 count=8
rclone serve webdav /tmp/dustbunny-cloud --addr 127.0.0.1:8080
rclone config create dustbunny-webdav webdav \
  url=http://127.0.0.1:8080 vendor=other
```

In DustBunny: **Remote scans → Cloud drives → dustbunny-webdav → Scan**.

Stop the test servers with `Ctrl+C` when finished.
