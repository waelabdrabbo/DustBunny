//! Lossless platform string/path handling.
//!
//! Non-UTF-8 paths are real on Unix, and Windows paths are UTF-16. We keep the
//! platform encoding intact in storage and at the API boundary; the UI only
//! ever sees a lossy display string and refers to opaque node/reference IDs for
//! actions.

use os_str_bytes::{OsStrBytes, OsStringBytes};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Lossless bytes of an `OsStr` (raw bytes on Unix, WTF-8 on Windows).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OsBytes(#[serde(with = "serde_bytes")] pub Vec<u8>);

impl OsBytes {
    pub fn from_os(value: &OsStr) -> Self {
        Self(value.to_raw_bytes().into_owned())
    }

    pub fn from_path(path: &Path) -> Self {
        Self::from_os(path.as_os_str())
    }

    pub fn as_os_str(&self) -> std::borrow::Cow<'_, OsStr> {
        OsStr::assert_from_raw_bytes(&self.0)
    }

    pub fn into_os_string(self) -> OsString {
        OsString::assert_from_raw_vec(self.0)
    }

    pub fn to_path_buf(&self) -> PathBuf {
        Path::new(&*self.as_os_str()).to_path_buf()
    }

    pub fn into_path_buf(self) -> PathBuf {
        PathBuf::from(self.into_os_string())
    }

    pub fn display(&self) -> String {
        self.as_os_str().to_string_lossy().into_owned()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl From<Vec<u8>> for OsBytes {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

/// A case-normalized key for path lookups.
///
/// Windows and macOS default filesystems are case-insensitive in practice, so
/// path identity is normalized there. Unix stays byte-exact.
pub fn path_key(path: &Path) -> Vec<u8> {
    let raw = OsBytes::from_path(path).0;
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        String::from_utf8_lossy(&raw).to_lowercase().into_bytes()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        raw
    }
}

pub fn path_key_from_bytes(raw: &[u8]) -> Vec<u8> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        String::from_utf8_lossy(raw).to_lowercase().into_bytes()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        raw.to_vec()
    }
}

/// Display a duration for friendly CLI output.
pub fn format_duration_ms(millis: u64) -> String {
    if millis < 1_000 {
        format!("{millis} ms")
    } else if millis < 60_000 {
        format!("{:.1} s", millis as f64 / 1000.0)
    } else {
        let seconds = millis / 1000;
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_unicode_path() {
        let path = Path::new("/tmp/نص عربي/🧹 dust.txt");
        let bytes = OsBytes::from_path(path);
        assert_eq!(bytes.to_path_buf(), path);
        assert!(bytes.display().contains("🧹"));
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration_ms(42), "42 ms");
        assert_eq!(format_duration_ms(1_500), "1.5 s");
        assert_eq!(format_duration_ms(62_000), "1m 02s");
    }
}
