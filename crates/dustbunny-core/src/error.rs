use std::path::PathBuf;

/// Broad error categories, usable by the CLI and the Tauri layer without
/// string matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Io,
    InvalidPath,
    NotFound,
    Permission,
    DataCorrupt,
    UnsupportedFormat,
    Safety,
    Busy,
    Canceled,
    Remote,
    Ssh,
    Internal,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Io => "io",
            Self::InvalidPath => "invalid_path",
            Self::NotFound => "not_found",
            Self::Permission => "permission_denied",
            Self::DataCorrupt => "data_corrupt",
            Self::UnsupportedFormat => "unsupported_format",
            Self::Safety => "safety_refused",
            Self::Busy => "busy",
            Self::Canceled => "canceled",
            Self::Remote => "remote",
            Self::Ssh => "ssh",
            Self::Internal => "internal",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid path: {0}")]
    InvalidPath(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("permission denied: {0}")]
    Permission(String),

    #[error("data is corrupt: {0}")]
    DataCorrupt(String),

    #[error("unsupported data format: {0}")]
    UnsupportedFormat(String),

    #[error("refused for safety: {0}")]
    Safety(String),

    #[error("resource is busy: {0}")]
    Busy(String),

    #[error("canceled")]
    Canceled,

    #[error("remote scan error: {0}")]
    Remote(String),

    #[error("SSH error: {0}")]
    Ssh(String),

    #[error("{0}")]
    Internal(String),

    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Io(err) => match err.kind() {
                std::io::ErrorKind::NotFound => ErrorKind::NotFound,
                std::io::ErrorKind::PermissionDenied => ErrorKind::Permission,
                std::io::ErrorKind::WouldBlock => ErrorKind::Busy,
                _ => ErrorKind::Io,
            },
            Self::InvalidPath(_) => ErrorKind::InvalidPath,
            Self::NotFound(_) => ErrorKind::NotFound,
            Self::Permission(_) => ErrorKind::Permission,
            Self::DataCorrupt(_) => ErrorKind::DataCorrupt,
            Self::UnsupportedFormat(_) => ErrorKind::UnsupportedFormat,
            Self::Safety(_) => ErrorKind::Safety,
            Self::Busy(_) => ErrorKind::Busy,
            Self::Canceled => ErrorKind::Canceled,
            Self::Remote(_) => ErrorKind::Remote,
            Self::Ssh(_) => ErrorKind::Ssh,
            Self::Internal(_) | Self::Json(_) => ErrorKind::Internal,
        }
    }

    pub fn with_path(self, path: impl AsRef<std::path::Path>) -> Self {
        let path = path.as_ref().display();
        match self {
            Self::Io(err) => Self::Io(std::io::Error::new(err.kind(), format!("{err} ({path})"))),
            Self::Permission(message) => Self::Permission(format!("{message} ({path})")),
            Self::NotFound(message) => Self::NotFound(format!("{message} ({path})")),
            other => other,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }

    pub fn safety(message: impl Into<String>) -> Self {
        Self::Safety(message.into())
    }

    pub fn path_buf(&self) -> Option<PathBuf> {
        None
    }
}

pub type Result<T> = std::result::Result<T, Error>;
