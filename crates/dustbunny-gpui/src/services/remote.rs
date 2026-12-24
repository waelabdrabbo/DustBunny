//! Scans of other machines and cloud storage: testing the connection, trusting
//! a host key, and connecting a cloud account through rclone. Secrets live in
//! memory only.

use super::state::{AppState, CloudConnectJob, SshChallenge};
use super::{ApiError, ApiResult, Event, Services};
use dustbunny_core::remote::rclone;
use dustbunny_core::remote::ssh::{self, SshProbe, SshRequest};
use dustbunny_core::source::SshAuthKind;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How a cloud sign-in in the browser is going.
#[derive(Clone, Debug)]
pub struct CloudConnect {
    pub provider: String,
    pub state: String,
    pub remote: String,
    pub url: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SshConnectRequest {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub root: String,
    pub auth: SshAuthRequest,
}

#[derive(Debug, Clone)]
pub enum SshAuthRequest {
    Agent,
    Key {
        path: Option<String>,
        passphrase: Option<String>,
    },
    Password {
        password: String,
    },
}

#[derive(Debug, Clone)]
pub struct CloudConnectRequest {
    pub remote: String,
    pub path: String,
    pub provider: Option<String>,
}

impl SshConnectRequest {
    fn auth_parts(&self) -> (SshAuthKind, Option<String>, Option<String>) {
        match &self.auth {
            SshAuthRequest::Agent => (SshAuthKind::Agent, None, None),
            SshAuthRequest::Key { path, passphrase } => (
                SshAuthKind::Key,
                path.clone().filter(|value| !value.is_empty()),
                passphrase.clone().filter(|value| !value.is_empty()),
            ),
            SshAuthRequest::Password { password } => {
                (SshAuthKind::Password, None, Some(password.clone()))
            }
        }
    }

    pub(super) fn probe_request(&self) -> SshRequest {
        let (auth, key_path, secret) = self.auth_parts();
        SshRequest {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            root: self.root.clone(),
            auth,
            key_path,
            secret,
        }
    }

    pub(super) fn checked(&self) -> ApiResult<(SshAuthKind, Option<String>, Option<String>)> {
        dustbunny_core::source::validate_ssh_host(&self.host)?;
        dustbunny_core::source::validate_ssh_user(&self.user)?;
        dustbunny_core::source::validate_ssh_root(&self.root)?;
        dustbunny_core::source::validate_ssh_port(self.port)?;
        Ok(self.auth_parts())
    }
}

#[derive(Debug)]
pub enum SshProbeResponse {
    Ok {
        home_dir: String,
        resolved_root: String,
        banner: Option<String>,
    },
    HostKeyUnknown {
        token: String,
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

#[derive(Debug)]
pub struct SshDirsResponse {
    pub path: String,
    pub dirs: Vec<ssh::SshDir>,
}

#[derive(Debug)]
pub struct SshDirsRequest {
    pub connection: SshConnectRequest,
    pub directory: String,
}

#[derive(Clone, Debug)]
pub struct CloudConnectStart {
    pub started: bool,
    pub remote: String,
}

pub fn remote_ssh_test(app: &Services, request: SshConnectRequest) -> ApiResult<SshProbeResponse> {
    let state: &AppState = app;
    request.checked()?;
    let probe = ssh::probe(&request.probe_request());
    Ok(match probe {
        SshProbe::Ok {
            home_dir,
            resolved_root,
            banner,
        } => SshProbeResponse::Ok {
            home_dir,
            resolved_root,
            banner,
        },
        SshProbe::HostKeyUnknown {
            host,
            port,
            algorithm,
            fingerprint,
            public_key,
        } => {
            let token = uuid::Uuid::now_v7().to_string();
            if let Ok(mut challenges) = state.ssh_challenges.lock() {
                challenges
                    .retain(|_, challenge| challenge.created.elapsed() < Duration::from_secs(300));
                challenges.insert(
                    token.clone(),
                    SshChallenge {
                        host: host.clone(),
                        port,
                        public_key: public_key.clone(),
                        created: Instant::now(),
                    },
                );
            }
            SshProbeResponse::HostKeyUnknown {
                token,
                host,
                port,
                algorithm,
                fingerprint,
                public_key,
            }
        }
        SshProbe::HostKeyMismatch {
            host,
            port,
            presented,
            presented_fingerprint,
            expected,
        } => SshProbeResponse::HostKeyMismatch {
            host,
            port,
            presented,
            presented_fingerprint,
            expected,
        },
        SshProbe::PassphraseRequired => SshProbeResponse::PassphraseRequired,
        SshProbe::AuthFailed { message } => SshProbeResponse::AuthFailed { message },
        SshProbe::Unreachable { message } => SshProbeResponse::Unreachable { message },
        SshProbe::NoSftp { message } => SshProbeResponse::NoSftp { message },
    })
}

pub fn remote_ssh_trust(app: &Services, token: String) -> ApiResult<()> {
    let state: &AppState = app;
    let challenge = state
        .ssh_challenges
        .lock()
        .ok()
        .and_then(|mut challenges| challenges.remove(&token));
    let Some(challenge) = challenge else {
        return Err(ApiError {
            code: "ssh_host_key".to_owned(),
            message: "the host-key request expired; test the connection again".to_owned(),
        });
    };
    if challenge.created.elapsed() >= Duration::from_secs(300) {
        return Err(ApiError {
            code: "ssh_host_key".to_owned(),
            message: "the host-key request expired; test the connection again".to_owned(),
        });
    }
    ssh::trust_host(&challenge.host, challenge.port, &challenge.public_key)?;
    Ok(())
}

pub fn remote_ssh_dirs(request: SshDirsRequest) -> ApiResult<SshDirsResponse> {
    request.connection.checked()?;
    let probe = request.connection.probe_request();
    let requested = request.directory.trim().to_owned();
    let dirs = ssh::list_dirs(&probe, &requested)?;
    Ok(SshDirsResponse {
        path: if requested.is_empty() {
            "~".to_owned()
        } else {
            requested
        },
        dirs,
    })
}

pub fn remote_cloud_status() -> rclone::CloudStatus {
    rclone::status()
}

pub fn remote_cloud_browse(remote: String, path: String) -> ApiResult<Vec<rclone::CloudDir>> {
    dustbunny_core::source::validate_cloud_remote(&remote)?;
    dustbunny_core::source::validate_cloud_path(&path)?;
    let bin = rclone::detect()
        .ok_or_else(|| ApiError::from("rclone is not installed or is not on PATH".to_owned()))?;
    rclone::browse(&bin, &remote, &path).map_err(ApiError::from)
}

pub fn remote_cloud_connect(app: &Services, provider: String) -> ApiResult<CloudConnectStart> {
    let (remote, args) = match provider.as_str() {
        "google_drive" => (
            "dustbunny-gdrive",
            rclone::connect_args("dustbunny-gdrive", "google_drive"),
        ),
        "onedrive" => (
            "dustbunny-onedrive",
            rclone::connect_args("dustbunny-onedrive", "onedrive"),
        ),
        "dropbox" => (
            "dustbunny-dropbox",
            rclone::connect_args("dustbunny-dropbox", "dropbox"),
        ),
        _ => ("", None),
    };
    let (Some(args), true) = (args, !remote.is_empty()) else {
        return Err(ApiError {
            code: "cloud_provider".to_owned(),
            message: "configure this provider with rclone config, then choose Check again"
                .to_owned(),
        });
    };
    let remote = remote.to_owned();
    let state: &AppState = app;
    {
        let slot = state
            .cloud_connect
            .lock()
            .map_err(|_| ApiError::from("cloud connection lock poisoned".to_owned()))?;
        if slot.is_some() {
            return Err(ApiError {
                code: "busy".to_owned(),
                message: "a cloud connection is already waiting for the browser".to_owned(),
            });
        }
    }
    let bin = rclone::detect()
        .ok_or_else(|| ApiError::from("rclone is not installed or is not on PATH".to_owned()))?;
    if rclone::remote_exists(&bin, &remote)? {
        return Ok(CloudConnectStart {
            started: false,
            remote,
        });
    }
    let job = Arc::new(CloudConnectJob {
        cancel: Arc::new(AtomicBool::new(false)),
    });
    {
        let mut slot = state
            .cloud_connect
            .lock()
            .map_err(|_| ApiError::from("cloud connection lock poisoned".to_owned()))?;
        if slot.is_some() {
            return Err(ApiError {
                code: "busy".to_owned(),
                message: "a cloud connection is already waiting for the browser".to_owned(),
            });
        }
        *slot = Some(Arc::clone(&job));
    }

    let remote_for_thread = remote.clone();
    let provider_for_thread = provider.clone();
    let app_for_thread = app.clone();
    let job_for_thread = Arc::clone(&job);
    if let Err(err) = std::thread::Builder::new()
        .name("dustbunny-cloud-connect".to_owned())
        .spawn(move || {
            run_cloud_connect(
                &app_for_thread,
                job_for_thread,
                bin,
                remote_for_thread,
                provider_for_thread,
                args,
            );
        })
    {
        clear_cloud_job(app, &job);
        return Err(ApiError::from(format!(
            "cannot start the rclone connection: {err}"
        )));
    }
    Ok(CloudConnectStart {
        started: true,
        remote,
    })
}

pub fn remote_cloud_connect_cancel(state: &AppState) -> ApiResult<bool> {
    let job = state
        .cloud_connect
        .lock()
        .ok()
        .and_then(|slot| slot.clone());
    if let Some(job) = job {
        job.cancel.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn run_cloud_connect(
    app: &Services,
    job: Arc<CloudConnectJob>,
    bin: PathBuf,
    remote: String,
    provider: String,
    args: Vec<String>,
) {
    let emit = |state: &str, url: Option<String>, message: Option<String>| {
        app.emit(Event::CloudConnect(CloudConnect {
            provider: provider.clone(),
            state: state.to_owned(),
            remote: remote.clone(),
            url,
            message,
        }));
    };
    emit("starting", None, None);
    let mut command = rclone::command(&bin);
    command
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = command.spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(err) => {
            emit("failed", None, Some(format!("cannot start rclone: {err}")));
            clear_cloud_job(app, &job);
            return;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stderr_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut readers = Vec::new();
    if let Some(stdout) = stdout {
        let app = app.clone();
        let remote = remote.clone();
        let provider = provider.clone();
        readers.push(std::thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Some(url) = authorization_url(&line) {
                    app.emit(Event::CloudConnect(CloudConnect {
                        provider: provider.clone(),
                        state: "authorizing".to_owned(),
                        remote: remote.clone(),
                        url: Some(url),
                        message: None,
                    }));
                }
            }
        }));
    }
    if let Some(stderr) = stderr {
        let lines = Arc::clone(&stderr_lines);
        let app = app.clone();
        let remote = remote.clone();
        let provider = provider.clone();
        readers.push(std::thread::spawn(move || {
            for line in BufReader::new(stderr)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Some(url) = authorization_url(&line) {
                    app.emit(Event::CloudConnect(CloudConnect {
                        provider: provider.clone(),
                        state: "authorizing".to_owned(),
                        remote: remote.clone(),
                        url: Some(url),
                        message: None,
                    }));
                }
                if let Ok(mut slot) = lines.lock() {
                    if slot.len() >= 20 {
                        slot.remove(0);
                    }
                    slot.push(redact(&line));
                }
            }
        }));
    }

    let started = Instant::now();
    let mut canceled = false;
    let mut timed_out = false;
    let status = loop {
        if job.cancel.load(Ordering::Relaxed) {
            canceled = true;
            let _ = child.kill();
            break child.wait();
        }
        if started.elapsed() > Duration::from_secs(300) {
            timed_out = true;
            let _ = child.kill();
            break child.wait();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(err) => break Err(err),
        }
    };
    for reader in readers {
        let _ = reader.join();
    }
    clear_cloud_job(app, &job);
    if canceled {
        emit(
            "canceled",
            None,
            Some("the browser authorization was canceled".into()),
        );
        return;
    }
    if timed_out {
        emit(
            "failed",
            None,
            Some("the browser authorization timed out".into()),
        );
        return;
    }
    match status {
        Ok(status) if status.success() => emit("finished", None, None),
        Ok(status) => {
            let message = if let Ok(lines) = stderr_lines.lock() {
                lines
                    .iter()
                    .rev()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                String::new()
            };
            emit(
                "failed",
                None,
                Some(if message.is_empty() {
                    format!("rclone exited with {}", status.code().unwrap_or(-1))
                } else {
                    message
                }),
            );
        }
        Err(err) => emit(
            "failed",
            None,
            Some(format!("cannot wait for rclone: {err}")),
        ),
    }
    let _ = provider;
}

fn clear_cloud_job(app: &Services, job: &Arc<CloudConnectJob>) {
    let state: &AppState = app;
    if let Ok(mut slot) = state.cloud_connect.lock()
        && slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, job))
    {
        *slot = None;
    }
}

fn authorization_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let url = line[start..]
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ',', ')', ']']);
    if url.len() > 16 {
        Some(url.to_owned())
    } else {
        None
    }
}

fn redact(line: &str) -> String {
    let lower = line.to_lowercase();
    if ["token", "pass", "secret", "private", "key_file"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        "[redacted]".to_owned()
    } else {
        line.trim().to_owned()
    }
}

pub(super) fn ssh_probe_error(probe: SshProbe) -> ApiError {
    match probe {
        SshProbe::Ok { .. } => ApiError {
            code: "ssh".to_owned(),
            message: "the SSH probe succeeded unexpectedly".to_owned(),
        },
        SshProbe::HostKeyUnknown { fingerprint, .. } => ApiError {
            code: "ssh_host_key".to_owned(),
            message: format!(
                "the server host key is not trusted ({fingerprint}); test the connection and trust it first"
            ),
        },
        SshProbe::HostKeyMismatch {
            presented_fingerprint,
            ..
        } => ApiError {
            code: "ssh_host_key_mismatch".to_owned(),
            message: format!(
                "the server host key changed ({presented_fingerprint}); refusing to connect"
            ),
        },
        SshProbe::PassphraseRequired => ApiError {
            code: "ssh_passphrase_required".to_owned(),
            message: "the private key needs a passphrase".to_owned(),
        },
        SshProbe::AuthFailed { message } => ApiError {
            code: "ssh_auth".to_owned(),
            message,
        },
        SshProbe::Unreachable { message } => ApiError {
            code: "ssh_unreachable".to_owned(),
            message,
        },
        SshProbe::NoSftp { message } => ApiError {
            code: "ssh_no_sftp".to_owned(),
            message,
        },
    }
}
