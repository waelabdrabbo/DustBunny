//! SSH/SFTP remote scans.
//!
//! A connection is verified against the user's known_hosts before any
//! authentication is attempted. Directory reads are pipelined over one SFTP
//! subsystem session and written into the shared scan tree in batches.

use super::{RemoteRun, remote_root};
use crate::coverage::IssueKind;
use crate::platform::{EntryKind, FLAG_HIDDEN, FLAG_SPECIAL, FLAG_SYMLINK};
use crate::scan::{PreparedScan, ScanOutcome, ScanProgress, ScanStatus};
use crate::source::{RemoteSpec, SshAuthKind, SshConnect};
use crate::tree::NewEntry;
use crate::{Error, Result};
use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt};
use globset::{GlobSet, GlobSetBuilder};
use russh::client::{self, Handle, Handler as ClientHandler};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::known_hosts::{
    check_known_hosts_path, known_host_keys_path, learn_known_hosts_path,
};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::FileType;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Runtime;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct SshRequest {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub root: String,
    pub auth: SshAuthKind,
    pub key_path: Option<String>,
    /// Password, or the passphrase of the selected key.
    pub secret: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SshDir {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SshProbe {
    Ok {
        home_dir: String,
        resolved_root: String,
        banner: Option<String>,
    },
    HostKeyUnknown {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        public_key: String,
    },
    HostKeyMismatch {
        host: String,
        port: u16,
        presented: String,
        presented_fingerprint: String,
        expected: Vec<String>,
    },
    PassphraseRequired,
    AuthFailed {
        message: String,
    },
    Unreachable {
        message: String,
    },
    NoSftp {
        message: String,
    },
}

pub struct PreparedSshSession {
    runtime: Runtime,
    connected: Connected,
    resolved_root: String,
}

pub fn connect_for_scan(
    request: &SshRequest,
) -> std::result::Result<(String, PreparedSshSession), SshProbe> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| SshProbe::Unreachable {
            message: format!("cannot start the SSH runtime: {err}"),
        })?;
    let resolved_req = apply_ssh_config(request);
    match runtime.block_on(connect(&resolved_req)) {
        Ok(connected) => {
            let resolved_root = match runtime.block_on(resolve_root(&connected.sftp, &resolved_req))
            {
                Ok(path) => path,
                Err(err) => {
                    let _ = runtime.block_on(connected.session.disconnect(
                        russh::Disconnect::ByApplication,
                        "",
                        "en",
                    ));
                    return Err(SshProbe::AuthFailed {
                        message: err.to_string(),
                    });
                }
            };
            Ok((
                resolved_root.clone(),
                PreparedSshSession {
                    runtime,
                    connected,
                    resolved_root,
                },
            ))
        }
        Err(failure) => Err(failure.into_probe(&resolved_req)),
    }
}

pub fn probe(request: &SshRequest) -> SshProbe {
    let resolved = apply_ssh_config(request);
    with_runtime(|runtime| runtime.block_on(probe_async(&resolved)))
}

pub fn list_dirs(request: &SshRequest, path: &str) -> Result<Vec<SshDir>> {
    let resolved = apply_ssh_config(request);
    with_runtime(|runtime| runtime.block_on(list_dirs_async(&resolved, path)))
}

pub fn trust_host(host: &str, port: u16, public_key: &str) -> Result<()> {
    let key = PublicKey::from_openssh(public_key)
        .map_err(|err| Error::Ssh(format!("the server key is not readable: {err}")))?;
    let primary = user_known_hosts();
    if let Some(parent) = primary.parent()
        && std::fs::create_dir_all(parent).is_ok()
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let path = match learn_known_hosts_path(host, port, &key, &primary) {
        Ok(()) => primary,
        Err(_) => {
            let fallback = fallback_known_hosts();
            learn_known_hosts_path(host, port, &key, &fallback)
                .map_err(|err| Error::Ssh(format!("cannot save the server key: {err}")))?;
            fallback
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn with_runtime<T>(work: impl FnOnce(&Runtime) -> T) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("cannot start the SSH runtime");
    work(&runtime)
}

async fn probe_async(request: &SshRequest) -> SshProbe {
    match connect(request).await {
        Ok(connected) => {
            let home_dir = connected
                .sftp
                .canonicalize(".")
                .await
                .unwrap_or_else(|_| "/".to_owned());
            let resolved = match resolve_root(&connected.sftp, request).await {
                Ok(path) => path,
                Err(err) => {
                    return SshProbe::AuthFailed {
                        message: err.to_string(),
                    };
                }
            };
            let banner = connected.banner.clone();
            let _ = connected
                .session
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
            SshProbe::Ok {
                home_dir,
                resolved_root: resolved,
                banner,
            }
        }
        Err(failure) => failure.into_probe(request),
    }
}

async fn list_dirs_async(request: &SshRequest, path: &str) -> Result<Vec<SshDir>> {
    let connected = connect(request)
        .await
        .map_err(|failure| failure.into_error())?;
    let path = if path.trim().is_empty() || path == "~" {
        connected
            .sftp
            .canonicalize(".")
            .await
            .map_err(|err| Error::Ssh(format!("cannot read the home folder: {err}")))?
    } else {
        connected
            .sftp
            .canonicalize(path)
            .await
            .map_err(|err| Error::Ssh(format!("cannot open {path}: {err}")))?
    };
    let entries = connected
        .sftp
        .read_dir(&path)
        .await
        .map_err(|err| Error::Ssh(format!("cannot list {path}: {err}")))?;
    let mut dirs: Vec<SshDir> = entries
        .filter(|entry| entry.file_type() == FileType::Dir)
        .map(|entry| {
            let name = entry.file_name();
            SshDir {
                path: join_remote(&path, &name),
                name,
            }
        })
        .filter(|entry| entry.name != "." && entry.name != "..")
        .collect();
    dirs.sort_by_key(|a| a.name.to_lowercase());
    let _ = connected
        .session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
    Ok(dirs)
}

struct Connected {
    session: Handle<Client>,
    sftp: Arc<SftpSession>,
    banner: Option<String>,
}

enum Failure {
    HostKeyUnknown {
        host: String,
        port: u16,
        key: Box<PublicKey>,
    },
    HostKeyMismatch {
        host: String,
        port: u16,
        key: Box<PublicKey>,
        expected: Vec<String>,
    },
    PassphraseRequired,
    AuthFailed(String),
    Unreachable(String),
    NoSftp(String),
}

impl Failure {
    fn into_probe(self, _request: &SshRequest) -> SshProbe {
        match self {
            Self::HostKeyUnknown { host, port, key } => SshProbe::HostKeyUnknown {
                host,
                port,
                algorithm: key.algorithm().as_str().to_owned(),
                fingerprint: fingerprint(&key),
                public_key: key.to_openssh().unwrap_or_default(),
            },
            Self::HostKeyMismatch {
                host,
                port,
                key,
                expected,
            } => SshProbe::HostKeyMismatch {
                host,
                port,
                presented: key.to_openssh().unwrap_or_default(),
                presented_fingerprint: fingerprint(&key),
                expected,
            },
            Self::PassphraseRequired => SshProbe::PassphraseRequired,
            Self::AuthFailed(message) => SshProbe::AuthFailed { message },
            Self::Unreachable(message) => SshProbe::Unreachable { message },
            Self::NoSftp(message) => SshProbe::NoSftp { message },
        }
    }

    fn into_error(self) -> Error {
        match self {
            Self::HostKeyUnknown { host, port, key } => Error::Ssh(format!(
                "the host key for {host}:{port} is not trusted ({})",
                fingerprint(&key)
            )),
            Self::HostKeyMismatch { host, port, .. } => Error::Ssh(format!(
                "the host key for {host}:{port} changed; refusing to connect"
            )),
            Self::PassphraseRequired => Error::Ssh("the private key needs a passphrase".into()),
            Self::AuthFailed(message) => Error::Ssh(message),
            Self::Unreachable(message) => Error::Ssh(message),
            Self::NoSftp(message) => Error::Ssh(message),
        }
    }
}

async fn connect(request: &SshRequest) -> std::result::Result<Connected, Failure> {
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(120)),
        ..client::Config::default()
    });
    let seen = Arc::new(Mutex::new(None));
    let banner = Arc::new(Mutex::new(None));
    let handler = Client {
        seen: Arc::clone(&seen),
        banner: Arc::clone(&banner),
    };
    let connect = tokio::time::timeout(
        CONNECT_TIMEOUT,
        client::connect(config, (request.host.as_str(), request.port), handler),
    )
    .await;
    let mut session = match connect {
        Ok(Ok(session)) => session,
        Ok(Err(err)) => return Err(Failure::Unreachable(err.to_string())),
        Err(_) => {
            return Err(Failure::Unreachable(format!(
                "connecting to {}:{} timed out",
                request.host, request.port
            )));
        }
    };
    let key = seen.lock().ok().and_then(|mut slot| slot.take());
    let Some(key) = key else {
        return Err(Failure::Unreachable(
            "the server did not present a host key".into(),
        ));
    };
    match key_status(&request.host, request.port, &key) {
        KeyStatus::Trusted => {}
        KeyStatus::Unknown => {
            let _ = session
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
            return Err(Failure::HostKeyUnknown {
                host: request.host.clone(),
                port: request.port,
                key: Box::new(key),
            });
        }
        KeyStatus::Mismatch(expected) => {
            let _ = session
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
            return Err(Failure::HostKeyMismatch {
                host: request.host.clone(),
                port: request.port,
                key: Box::new(key),
                expected,
            });
        }
    }

    authenticate(&mut session, request).await?;

    let channel = session
        .channel_open_session()
        .await
        .map_err(|err| Failure::NoSftp(format!("cannot open an SSH channel: {err}")))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|err| Failure::NoSftp(format!("this server does not offer SFTP: {err}")))?;
    let sftp = tokio::time::timeout(READ_TIMEOUT, SftpSession::new(channel.into_stream()))
        .await
        .map_err(|_| Failure::NoSftp("the SFTP subsystem timed out".into()))?
        .map_err(|err| Failure::NoSftp(format!("cannot start SFTP: {err}")))?;
    sftp.set_timeout(READ_TIMEOUT.as_secs());
    let banner = banner.lock().ok().and_then(|slot| slot.clone());
    Ok(Connected {
        session,
        sftp: Arc::new(sftp),
        banner,
    })
}

async fn authenticate(
    session: &mut Handle<Client>,
    request: &SshRequest,
) -> std::result::Result<(), Failure> {
    match request.auth {
        SshAuthKind::Password => {
            let password = request.secret.clone().unwrap_or_default();
            if password.is_empty() {
                return Err(Failure::AuthFailed("enter the SSH password".into()));
            }
            let result = session
                .authenticate_password(&request.user, password)
                .await
                .map_err(|err| Failure::Unreachable(err.to_string()))?;
            if result.success() {
                Ok(())
            } else {
                Err(Failure::AuthFailed(
                    "the server rejected the password".into(),
                ))
            }
        }
        SshAuthKind::Key => authenticate_key(session, request).await,
        SshAuthKind::Agent => authenticate_agent(session, request).await,
    }
}

async fn authenticate_key(
    session: &mut Handle<Client>,
    request: &SshRequest,
) -> std::result::Result<(), Failure> {
    let path = match request.key_path.as_deref().filter(|path| !path.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => discover_key()
            .ok_or_else(|| Failure::AuthFailed("no private key found in ~/.ssh".into()))?,
    };
    let passphrase = request.secret.as_deref().filter(|value| !value.is_empty());
    let key = match russh::keys::load_secret_key(&path, passphrase) {
        Ok(key) => key,
        Err(russh::keys::Error::KeyIsEncrypted) => return Err(Failure::PassphraseRequired),
        Err(err) => {
            return Err(Failure::AuthFailed(format!(
                "cannot read {}: {err}",
                path.display()
            )));
        }
    };
    let hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();
    let result = session
        .authenticate_publickey(
            &request.user,
            PrivateKeyWithHashAlg::new(Arc::new(key), hash),
        )
        .await
        .map_err(|err| Failure::Unreachable(err.to_string()))?;
    if result.success() {
        Ok(())
    } else {
        Err(Failure::AuthFailed(
            "the server rejected the private key".into(),
        ))
    }
}

async fn authenticate_agent(
    session: &mut Handle<Client>,
    request: &SshRequest,
) -> std::result::Result<(), Failure> {
    #[cfg(windows)]
    {
        const OPENSSH_AGENT_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";
        match AgentClient::connect_named_pipe(OPENSSH_AGENT_PIPE).await {
            Ok(agent) => authenticate_with_agent(session, request, agent).await,
            Err(pipe_err) => match AgentClient::connect_pageant().await {
                Ok(agent) => authenticate_with_agent(session, request, agent).await,
                Err(pageant_err) => Err(Failure::AuthFailed(format!(
                    "no Windows SSH agent is available (OpenSSH pipe: {pipe_err}; Pageant: {pageant_err})"
                ))),
            },
        }
    }
    #[cfg(unix)]
    {
        let agent = AgentClient::connect_env()
            .await
            .map_err(|err| Failure::AuthFailed(format!("no SSH agent is available: {err}")))?;
        authenticate_with_agent(session, request, agent).await
    }
}

async fn authenticate_with_agent<S>(
    session: &mut Handle<Client>,
    request: &SshRequest,
    mut agent: AgentClient<S>,
) -> std::result::Result<(), Failure>
where
    S: russh::keys::agent::client::AgentStream + Send + Unpin + 'static,
{
    let identities = agent
        .request_identities()
        .await
        .map_err(|err| Failure::AuthFailed(format!("the SSH agent did not answer: {err}")))?;
    let hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();
    for identity in identities {
        let AgentIdentity::PublicKey { key, .. } = identity else {
            continue;
        };
        match session
            .authenticate_publickey_with(&request.user, key, hash, &mut agent)
            .await
        {
            Ok(result) if result.success() => return Ok(()),
            Ok(_) | Err(_) => continue,
        }
    }
    Err(Failure::AuthFailed(
        "the SSH agent had no key the server accepted".into(),
    ))
}

pub(crate) fn run<F>(prepared: &PreparedScan, on_progress: F) -> Result<ScanOutcome>
where
    F: FnMut(&ScanProgress),
{
    let preconnected = match &prepared.remote {
        Some(RemoteSpec::Ssh(ssh)) => ssh.take_preconnected::<PreparedSshSession>(),
        _ => None,
    };
    if let Some(session) = preconnected {
        let PreparedSshSession {
            runtime,
            connected,
            resolved_root,
        } = session;
        return runtime.block_on(run_with_connected(
            prepared,
            connected,
            resolved_root,
            on_progress,
        ));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Error::Io)?;
    runtime.block_on(run_async(prepared, on_progress))
}

async fn run_async<F>(prepared: &PreparedScan, on_progress: F) -> Result<ScanOutcome>
where
    F: FnMut(&ScanProgress),
{
    let ssh = match &prepared.remote {
        Some(RemoteSpec::Ssh(ssh)) => ssh,
        _ => return Err(Error::internal("SSH scan has no SSH target")),
    };
    let request = apply_ssh_config(&request_from(ssh));
    let connected = connect(&request).await.map_err(Failure::into_error)?;
    let root = resolve_root(&connected.sftp, &request)
        .await
        .map_err(|err| Error::Ssh(err.to_string()))?;
    run_with_connected(prepared, connected, root, on_progress).await
}

async fn run_with_connected<F>(
    prepared: &PreparedScan,
    connected: Connected,
    root: String,
    mut on_progress: F,
) -> Result<ScanOutcome>
where
    F: FnMut(&ScanProgress),
{
    let root_display = remote_root(prepared)?;
    let globs = build_globs(&prepared.options.exclude_patterns)?;
    let root_id = prepared
        .roots
        .first()
        .map(|root| root.node_id)
        .ok_or_else(|| Error::internal("SSH scan has no root node"))?;

    let mut state = RemoteRun::new();
    state.set_current_path(root_display.clone());
    state.maybe_emit(prepared, &mut on_progress, true);

    let concurrency = prepared.options.workers.clamp(1, 16);
    let mut queue: VecDeque<(u32, String)> = VecDeque::new();
    queue.push_back((root_id, root.clone()));
    type DirFuture = BoxFuture<
        'static,
        (
            u32,
            String,
            String,
            std::result::Result<Vec<RemoteEntry>, String>,
        ),
    >;
    let mut in_flight: futures::stream::FuturesUnordered<DirFuture> =
        futures::stream::FuturesUnordered::new();
    let mut canceled = false;

    loop {
        if prepared.is_canceled() {
            canceled = true;
            break;
        }
        while in_flight.len() < concurrency
            && let Some((node_id, path)) = queue.pop_front()
        {
            let sftp = Arc::clone(&connected.sftp);
            let display = display_for(&root_display, &root, &path);
            let path_for_read = path.clone();
            let path_for_display = display.clone();
            in_flight.push(
                async move {
                    let result =
                        match tokio::time::timeout(READ_TIMEOUT, sftp.read_dir(&path_for_read))
                            .await
                        {
                            Ok(Ok(entries)) => Ok(entries
                                .filter(|entry| {
                                    entry.file_name() != "." && entry.file_name() != ".."
                                })
                                .map(RemoteEntry::from)
                                .collect()),
                            Ok(Err(err)) => Err(err.to_string()),
                            Err(_) => Err("timed out while listing the folder".to_owned()),
                        };
                    (node_id, path_for_read, path_for_display, result)
                }
                .boxed(),
            );
        }
        if in_flight.is_empty() {
            break;
        }
        tokio::select! {
            Some((node_id, path, display, result)) = in_flight.next() => {
                match result {
                    Ok(entries) => {
                        state.progress.dirs_visited = state.progress.dirs_visited.saturating_add(1);
                        state.progress.dirs_pending = (queue.len() + in_flight.len()) as u64;
                        let has_globs = !globs.is_empty();
                        let trimmed_display = display.trim_end_matches('/');
                        let mut batch = Vec::with_capacity(entries.len());
                        let mut dir_names: Vec<(usize, String)> = Vec::new();
                        for entry in entries {
                            let is_excluded = (entry.name.starts_with('.')
                                && !prepared.options.include_hidden)
                                || (has_globs
                                    && globs.is_match(format!(
                                        "{trimmed_display}/{}",
                                        entry.name
                                    )));
                            if is_excluded {
                                state.progress.excluded_entries += 1;
                                continue;
                            }
                            match entry.kind {
                                EntryKind::Directory => {
                                    dir_names.push((batch.len(), entry.name.clone()));
                                }
                                EntryKind::File => state.progress.files += 1,
                                EntryKind::Symlink => state.progress.symlinks += 1,
                                EntryKind::Other => state.progress.special += 1,
                            }
                            batch.push(entry.into_new_entry());
                        }
                        let mut tree = prepared
                            .tree
                            .write()
                            .map_err(|_| Error::internal("scan tree lock poisoned"))?;
                        let inserted = tree.insert_entries_batch(node_id, batch);
                        drop(tree);
                        for (idx, name) in dir_names {
                            if let Some(&new_id) = inserted.get(idx) {
                                queue.push_back((new_id, join_remote(&path, &name)));
                            }
                        }
                    }
                    Err(message) => {
                        let denied = message.to_lowercase().contains("permission");
                        state.add_issue(
                            &display,
                            if denied {
                                IssueKind::PermissionDenied
                            } else {
                                IssueKind::IoError
                            },
                            Some(message),
                        );
                        if denied {
                            state.progress.dirs_denied = state.progress.dirs_denied.saturating_add(1);
                        } else {
                            state.progress.dirs_errored = state.progress.dirs_errored.saturating_add(1);
                        }
                        if let Ok(mut tree) = prepared.tree.write() {
                            tree.set_denied(node_id);
                        }
                    }
                }
                state.set_current_path(display);
                state.maybe_emit(prepared, &mut on_progress, false);
            }
            _ = tokio::time::sleep(Duration::from_millis(150)) => {
                state.maybe_emit(prepared, &mut on_progress, false);
            }
        }
    }

    let _ = connected
        .session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
    if canceled || prepared.is_canceled() {
        return Ok(state.finish(prepared, on_progress, ScanStatus::Canceled, true));
    }
    Ok(state.finish(prepared, on_progress, ScanStatus::Complete, false))
}

fn request_from(ssh: &SshConnect) -> SshRequest {
    let secret = ssh.take_secret().map(|secret| secret.expose().to_owned());
    SshRequest {
        host: ssh.host.clone(),
        port: ssh.port,
        user: ssh.user.clone(),
        root: ssh.root.clone(),
        auth: ssh.auth,
        key_path: ssh.key_path.clone(),
        secret,
    }
}

async fn resolve_root(sftp: &SftpSession, request: &SshRequest) -> Result<String> {
    let root = if request.root.trim().is_empty() || request.root == "~" {
        ".".to_owned()
    } else {
        request.root.clone()
    };
    let resolved = sftp
        .canonicalize(&root)
        .await
        .map_err(|err| Error::Ssh(format!("cannot open {}: {err}", request.root)))?;
    let metadata = sftp
        .metadata(&resolved)
        .await
        .map_err(|err| Error::Ssh(format!("cannot read {resolved}: {err}")))?;
    if !metadata.is_dir() {
        return Err(Error::Ssh(format!("{resolved} is not a folder")));
    }
    Ok(resolved)
}

fn build_globs(patterns: &[String]) -> Result<Arc<GlobSet>> {
    let mut builder = GlobSetBuilder::new();
    crate::scan::add_exclude_patterns(&mut builder, patterns)?;
    builder
        .build()
        .map(Arc::new)
        .map_err(|err| Error::InvalidPath(format!("invalid excludes: {err}")))
}

struct RemoteEntry {
    name: String,
    kind: EntryKind,
    size: u64,
    allocated: u64,
    mtime: i64,
    flags: u16,
}

impl From<russh_sftp::client::fs::DirEntry> for RemoteEntry {
    fn from(entry: russh_sftp::client::fs::DirEntry) -> Self {
        let name = entry.file_name();
        let file_type = entry.file_type();
        let metadata = entry.metadata();
        let kind = if file_type == FileType::Dir {
            EntryKind::Directory
        } else if file_type == FileType::File {
            EntryKind::File
        } else if file_type == FileType::Symlink {
            EntryKind::Symlink
        } else {
            EntryKind::Other
        };
        let mut flags = 0;
        if name.starts_with('.') {
            flags |= FLAG_HIDDEN;
        }
        let (size, allocated) = match kind {
            EntryKind::File => (metadata.len(), metadata.len()),
            EntryKind::Symlink => {
                flags |= FLAG_SYMLINK;
                (0, 0)
            }
            EntryKind::Other => {
                flags |= FLAG_SPECIAL;
                (0, 0)
            }
            EntryKind::Directory => (0, 0),
        };
        Self {
            name,
            kind,
            size,
            allocated,
            mtime: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0),
            flags,
        }
    }
}

impl RemoteEntry {
    fn into_new_entry(self) -> NewEntry {
        NewEntry {
            name: self.name.into_bytes(),
            kind: self.kind,
            flags: self.flags,
            size: self.size,
            allocated: self.allocated,
            mtime: self.mtime,
        }
    }
}

fn join_remote(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", parent.trim_end_matches('/'), name)
    }
}

fn display_for(display_root: &str, root: &str, path: &str) -> String {
    if path == root {
        return display_root.to_owned();
    }
    let suffix = path.strip_prefix(root).unwrap_or(path);
    format!("{}{}", display_root.trim_end_matches('/'), suffix)
}

fn discover_key() -> Option<PathBuf> {
    let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
    for name in ["id_ed25519", "id_ecdsa", "id_rsa"] {
        let path = home.join(".ssh").join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

fn user_known_hosts() -> PathBuf {
    directories::BaseDirs::new()
        .map(|base| base.home_dir().join(".ssh").join("known_hosts"))
        .unwrap_or_else(fallback_known_hosts)
}

fn fallback_known_hosts() -> PathBuf {
    crate::default_data_dir().join("known_hosts")
}

enum KeyStatus {
    Trusted,
    Unknown,
    Mismatch(Vec<String>),
}

fn key_status(host: &str, port: u16, key: &PublicKey) -> KeyStatus {
    let paths = [user_known_hosts(), fallback_known_hosts()];
    let mut mismatch = false;
    let mut known_any = false;
    for path in paths {
        match check_known_hosts_path(host, port, key, &path) {
            Ok(true) => return KeyStatus::Trusted,
            Err(russh::keys::Error::KeyChanged { .. }) => mismatch = true,
            Ok(false) => {
                if let Ok(keys) = known_host_keys_path(host, port, &path)
                    && !keys.is_empty()
                {
                    known_any = true;
                }
            }
            Err(_) => {}
        }
    }
    if mismatch || known_any {
        let expected = if user_known_hosts().exists() {
            known_host_keys_path(host, port, user_known_hosts())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(_, key)| key.to_openssh().ok())
                .collect()
        } else {
            Vec::new()
        };
        KeyStatus::Mismatch(expected)
    } else {
        KeyStatus::Unknown
    }
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

struct Client {
    seen: Arc<Mutex<Option<PublicKey>>>,
    banner: Arc<Mutex<Option<String>>>,
}

impl ClientHandler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        if let Ok(mut slot) = self.seen.lock() {
            *slot = Some(server_public_key.public_key());
        }
        Ok(true)
    }

    async fn auth_banner(
        &mut self,
        banner: &str,
        _session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        if let Ok(mut slot) = self.banner.lock() {
            *slot = Some(banner.to_owned());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SshConfigMatch {
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
}

fn ssh_pattern_matches(pattern: &str, host: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let h: Vec<char> = host.chars().collect();
    let (mut pi, mut hi) = (0usize, 0usize);
    let (mut star_pi, mut star_hi) = (None, 0usize);
    while hi < h.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi].eq_ignore_ascii_case(&h[hi])) {
            pi += 1;
            hi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            pi += 1;
            star_hi = hi;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_hi += 1;
            hi = star_hi;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn host_line_matches(patterns: &str, host: &str) -> bool {
    let mut matched = false;
    for token in patterns.split_whitespace() {
        if let Some(neg) = token.strip_prefix('!') {
            if ssh_pattern_matches(neg, host) {
                return false;
            }
        } else if ssh_pattern_matches(token, host) {
            matched = true;
        }
    }
    matched
}

fn expand_tilde(path: &str, home: Option<&std::path::Path>) -> String {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = home
    {
        return home.join(rest).display().to_string();
    }
    path.to_owned()
}

pub fn parse_ssh_config(
    host_alias: &str,
    config_text: &str,
    home: Option<&std::path::Path>,
) -> SshConfigMatch {
    let mut result = SshConfigMatch::default();
    let mut active = true;
    for raw_line in config_text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut split = line.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let key = split.next().unwrap_or("").trim();
        let value = split
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('=')
            .trim()
            .trim_matches('"');
        if key.is_empty() || value.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("Host") {
            active = host_line_matches(value, host_alias);
            continue;
        }
        if key.eq_ignore_ascii_case("Match") {
            active = false;
            continue;
        }
        if !active {
            continue;
        }
        if key.eq_ignore_ascii_case("HostName") && result.hostname.is_none() {
            result.hostname = Some(value.to_owned());
        } else if key.eq_ignore_ascii_case("User") && result.user.is_none() {
            result.user = Some(value.to_owned());
        } else if key.eq_ignore_ascii_case("Port") && result.port.is_none() {
            result.port = value.parse::<u16>().ok().filter(|port| *port > 0);
        } else if key.eq_ignore_ascii_case("IdentityFile") && result.identity_file.is_none() {
            result.identity_file = Some(expand_tilde(value, home));
        }
    }
    result
}

fn apply_ssh_config(request: &SshRequest) -> SshRequest {
    let mut resolved = request.clone();
    let Some(home) = directories::BaseDirs::new().map(|base| base.home_dir().to_path_buf()) else {
        return resolved;
    };
    let config_path = home.join(".ssh").join("config");
    let Ok(text) = std::fs::read_to_string(&config_path) else {
        return resolved;
    };
    let cfg = parse_ssh_config(&request.host, &text, Some(&home));
    if let Some(hostname) = cfg.hostname {
        resolved.host = hostname;
    }
    if resolved.user.trim().is_empty()
        && let Some(user) = cfg.user
    {
        resolved.user = user;
    }
    if resolved.port == 22
        && let Some(port) = cfg.port
    {
        resolved.port = port;
    }
    if resolved
        .key_path
        .as_deref()
        .is_none_or(|path| path.trim().is_empty())
        && let Some(identity) = cfg.identity_file
    {
        resolved.key_path = Some(identity);
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_and_displays_remote_paths() {
        assert_eq!(join_remote("/", "home"), "/home");
        assert_eq!(join_remote("/home/me", "docs"), "/home/me/docs");
        assert_eq!(
            display_for("ssh://me@host:22/srv", "/srv", "/srv/data"),
            "ssh://me@host:22/srv/data"
        );
        assert_eq!(
            display_for("ssh://me@host:22/srv", "/srv", "/srv"),
            "ssh://me@host:22/srv"
        );
    }

    #[test]
    fn parses_ssh_config_aliases_and_identity_file() {
        let config = r#"
# Example config
Host prod-* !prod-staging
    HostName 10.0.0.42
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_prod

Host *
    User fallback
    Port 2200
"#;
        let home = std::path::Path::new("/Users/tester");
        let matched = parse_ssh_config("prod-web", config, Some(home));
        assert_eq!(matched.hostname.as_deref(), Some("10.0.0.42"));
        assert_eq!(matched.user.as_deref(), Some("deploy"));
        assert_eq!(matched.port, Some(2222));
        let expected = home.join(".ssh/id_prod").display().to_string();
        assert_eq!(matched.identity_file.as_deref(), Some(expected.as_str()));

        let negated = parse_ssh_config("prod-staging", config, Some(home));
        assert_eq!(negated.hostname, None);
        assert_eq!(negated.user.as_deref(), Some("fallback"));
        assert_eq!(negated.port, Some(2200));
    }
}
