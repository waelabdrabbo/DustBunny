//! Descriptions of where a scan reads from.
//!
//! Local paths are the default. Remote origins are stored with history so a
//! later run can reconnect, but they never contain passwords, passphrases, or
//! cloud tokens.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootSource {
    #[default]
    Local,
    Ssh,
    Cloud,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthKind {
    Agent,
    Key,
    Password,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScanOrigin {
    #[default]
    Local,
    Ssh {
        host: String,
        port: u16,
        user: String,
        root: String,
        auth: SshAuthKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_path: Option<String>,
    },
    Cloud {
        remote: String,
        #[serde(default)]
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
    },
}

impl ScanOrigin {
    pub fn source(&self) -> RootSource {
        match self {
            Self::Local => RootSource::Local,
            Self::Ssh { .. } => RootSource::Ssh,
            Self::Cloud { .. } => RootSource::Cloud,
        }
    }

    pub fn is_remote(&self) -> bool {
        !matches!(self, Self::Local)
    }

    pub fn read_only(&self) -> bool {
        self.is_remote()
    }

    pub fn display_path(&self) -> Option<String> {
        match self {
            Self::Local => None,
            Self::Ssh {
                host,
                port,
                user,
                root,
                ..
            } => Some(ssh_display(user, host, *port, root)),
            Self::Cloud { remote, path, .. } => Some(cloud_display(remote, path)),
        }
    }
}

/// A secret used for one connection. It is intentionally not serializable and
/// its `Debug` representation never contains the value.
#[derive(Clone)]
pub enum SshSecret {
    Password(String),
    KeyPassphrase(String),
}

impl SshSecret {
    pub fn expose(&self) -> &str {
        match self {
            Self::Password(value) | Self::KeyPassphrase(value) => value,
        }
    }
}

impl fmt::Debug for SshSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SshSecret([redacted])")
    }
}

#[derive(Clone)]
pub struct SshConnect {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub root: String,
    pub auth: SshAuthKind,
    pub key_path: Option<String>,
    secret: Arc<Mutex<Option<SshSecret>>>,
    preconnected: Arc<Mutex<Option<Box<dyn std::any::Any + Send>>>>,
}

impl fmt::Debug for SshConnect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshConnect")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("root", &self.root)
            .field("auth", &self.auth)
            .field("key_path", &self.key_path)
            .finish()
    }
}

impl SshConnect {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        root: impl Into<String>,
        auth: SshAuthKind,
        key_path: Option<String>,
        secret: Option<SshSecret>,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            user: user.into(),
            root: root.into(),
            auth,
            key_path,
            secret: Arc::new(Mutex::new(secret)),
            preconnected: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_preconnected<T: Send + 'static>(&self, session: T) {
        if let Ok(mut slot) = self.preconnected.lock() {
            *slot = Some(Box::new(session));
        }
    }

    pub fn take_preconnected<T: Send + 'static>(&self) -> Option<T> {
        let boxed = self.preconnected.lock().ok()?.take()?;
        boxed.downcast::<T>().ok().map(|value| *value)
    }

    pub fn take_secret(&self) -> Option<SshSecret> {
        self.secret.lock().ok().and_then(|mut slot| slot.take())
    }

    pub fn has_secret(&self) -> bool {
        self.secret
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }
}

#[derive(Clone, Debug)]
pub struct CloudTarget {
    pub remote: String,
    pub path: String,
    pub provider: Option<String>,
}

impl CloudTarget {
    pub fn new(
        remote: impl Into<String>,
        path: impl Into<String>,
        provider: Option<String>,
    ) -> Self {
        Self {
            remote: remote.into(),
            path: path.into(),
            provider,
        }
    }

    pub fn display_path(&self) -> String {
        cloud_display(&self.remote, &self.path)
    }
}

#[derive(Clone, Debug)]
pub enum RemoteSpec {
    Ssh(SshConnect),
    Cloud(CloudTarget),
}

impl RemoteSpec {
    pub fn origin(&self) -> ScanOrigin {
        match self {
            Self::Ssh(ssh) => ScanOrigin::Ssh {
                host: ssh.host.clone(),
                port: ssh.port,
                user: ssh.user.clone(),
                root: ssh.root.clone(),
                auth: ssh.auth,
                key_path: ssh.key_path.clone(),
            },
            Self::Cloud(cloud) => ScanOrigin::Cloud {
                remote: cloud.remote.clone(),
                path: cloud.path.clone(),
                provider: cloud.provider.clone(),
            },
        }
    }
}

pub fn ssh_display(user: &str, host: &str, port: u16, root: &str) -> String {
    let root = if root.starts_with('/') {
        root.to_owned()
    } else {
        format!("/{root}")
    };
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    format!("ssh://{user}@{host}:{port}{root}")
}

pub fn cloud_display(remote: &str, path: &str) -> String {
    let path = path.trim_matches('/');
    if path.is_empty() {
        format!("{remote}:")
    } else {
        format!("{remote}:{path}")
    }
}

pub fn validate_ssh_host(host: &str) -> Result<()> {
    let host = host.trim();
    if host.is_empty() {
        return Err(Error::InvalidPath("enter an SSH host".into()));
    }
    if host.len() > 255
        || host.starts_with('-')
        || host
            .chars()
            .any(|value| value.is_control() || value.is_whitespace())
    {
        return Err(Error::InvalidPath("that SSH host is not valid".into()));
    }
    Ok(())
}

pub fn validate_ssh_user(user: &str) -> Result<()> {
    let user = user.trim();
    if user.is_empty() {
        return Err(Error::InvalidPath("enter an SSH user".into()));
    }
    if user.len() > 255 || user.chars().any(char::is_control) {
        return Err(Error::InvalidPath("that SSH user is not valid".into()));
    }
    Ok(())
}

pub fn validate_ssh_root(root: &str) -> Result<()> {
    if root.is_empty() {
        return Ok(());
    }
    if root.len() > 4096
        || root
            .chars()
            .any(|value| value == '\0' || value.is_control())
    {
        return Err(Error::InvalidPath("that remote folder is not valid".into()));
    }
    Ok(())
}

pub fn validate_ssh_port(port: u16) -> Result<()> {
    if port == 0 {
        return Err(Error::InvalidPath(
            "SSH port must be between 1 and 65535".into(),
        ));
    }
    Ok(())
}

pub fn validate_cloud_remote(remote: &str) -> Result<()> {
    let remote = remote.trim();
    if remote.is_empty() {
        return Err(Error::Remote("choose a cloud remote".into()));
    }
    if remote.len() > 255
        || remote.starts_with('-')
        || !remote
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, '_' | '-' | '.' | ' '))
    {
        return Err(Error::Remote("that cloud remote name is not valid".into()));
    }
    Ok(())
}

pub fn validate_cloud_path(path: &str) -> Result<()> {
    if path.len() > 4096
        || path
            .chars()
            .any(|value| value == '\0' || value.is_control())
    {
        return Err(Error::Remote("that cloud folder is not valid".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_round_trip_and_default_to_local() {
        let local: ScanOrigin = serde_json::from_str("{\"kind\":\"local\"}").unwrap();
        assert_eq!(local, ScanOrigin::Local);
        assert!(!local.is_remote());

        let ssh = ScanOrigin::Ssh {
            host: "example.com".into(),
            port: 2222,
            user: "me".into(),
            root: "/srv".into(),
            auth: SshAuthKind::Key,
            key_path: Some("/home/me/.ssh/id_ed25519".into()),
        };
        let json = serde_json::to_string(&ssh).unwrap();
        assert_eq!(serde_json::from_str::<ScanOrigin>(&json).unwrap(), ssh);
        assert_eq!(
            ssh.display_path().as_deref(),
            Some("ssh://me@example.com:2222/srv")
        );

        let cloud = ScanOrigin::Cloud {
            remote: "gdrive".into(),
            path: "Media".into(),
            provider: Some("drive".into()),
        };
        assert_eq!(cloud.display_path().as_deref(), Some("gdrive:Media"));
    }

    #[test]
    fn secrets_are_redacted_and_can_be_taken_once() {
        let connect = SshConnect::new(
            "host",
            22,
            "user",
            "/",
            SshAuthKind::Password,
            None,
            Some(SshSecret::Password("hunter2".into())),
        );
        assert!(!format!("{connect:?}").contains("hunter2"));
        assert!(connect.has_secret());
        assert!(connect.take_secret().is_some());
        assert!(!connect.has_secret());
    }

    #[test]
    fn validation_rejects_injection_shaped_names() {
        assert!(validate_cloud_remote("gdrive").is_ok());
        assert!(validate_cloud_remote("-oops").is_err());
        assert!(validate_cloud_remote("bad:name").is_err());
        assert!(validate_ssh_host("host\ncommand").is_err());
        assert!(validate_ssh_port(0).is_err());
    }
}
