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

/// Whether a normalized key is `parent` itself or inside it. A key is a path
/// with its separators intact, so `…/Library Cache` is not inside `…/Library`.
pub fn key_is_under(path: &[u8], parent: &[u8]) -> bool {
    if parent.is_empty() {
        return false;
    }
    let Some(rest) = path.strip_prefix(parent) else {
        return false;
    };
    if rest.is_empty() || parent.last().is_some_and(|byte| is_separator(*byte)) {
        return true;
    }
    rest.first().is_some_and(|byte| is_separator(*byte))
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

/// [`std::fs::canonicalize`] in the ordinary form, through [`strip_verbatim`].
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|canonical| strip_verbatim(&canonical))
}

/// Windows `canonicalize` returns verbatim paths (`\\?\C:\…`). The prefix
/// defeats byte-prefix comparisons against ordinary paths and globs, so it is
/// removed: `\\?\C:\…` becomes `C:\…` and `\\?\UNC\server\share` becomes
/// `\\server\share`. Anything else, including the verbatim volume form, is
/// returned unchanged.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let raw = OsBytes::from_path(path).0;
    let Some(rest) = raw.strip_prefix(br"\\?\") else {
        return path.to_path_buf();
    };
    let stripped = if let Some(unc) = rest.strip_prefix(br"UNC\") {
        let mut out = Vec::with_capacity(unc.len() + 2);
        out.extend_from_slice(br"\\");
        out.extend_from_slice(unc);
        out
    } else if rest.len() >= 3
        && rest[0].is_ascii_alphabetic()
        && rest[1] == b':'
        && is_separator(rest[2])
    {
        rest.to_vec()
    } else {
        return path.to_path_buf();
    };
    PathBuf::from(OsString::assert_from_raw_vec(stripped))
}

fn is_separator(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

/// Move a file the app could not read to a sibling name, so the next write
/// cannot destroy what it held. Returns the name it was moved to.
pub fn quarantine_corrupt(path: &Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_owned());
    for attempt in 0..100 {
        let candidate = path.with_file_name(if attempt == 0 {
            format!("{name}.corrupt-{stamp}")
        } else {
            format!("{name}.corrupt-{stamp}-{attempt}")
        });
        if candidate.exists() {
            continue;
        }
        std::fs::rename(path, &candidate)?;
        return Ok(candidate);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no free name beside the unreadable file",
    ))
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
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\Windows\Temp")),
            PathBuf::from(r"C:\Windows\Temp")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\server\share\dir")),
            PathBuf::from(r"\\server\share\dir")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\Volume{1234-abcd}\")),
            PathBuf::from(r"\\?\Volume{1234-abcd}\")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"C:\Windows\Temp")),
            PathBuf::from(r"C:\Windows\Temp")
        );
        assert_eq!(
            strip_verbatim(Path::new("/tmp/dust")),
            PathBuf::from("/tmp/dust")
        );
    }

    #[test]
    fn a_key_is_only_under_a_parent_at_a_component_boundary() {
        assert!(key_is_under(b"/users/me/library", b"/users/me/library"));
        assert!(key_is_under(
            b"/users/me/library/caches",
            b"/users/me/library"
        ));
        assert!(!key_is_under(
            b"/users/me/library cache",
            b"/users/me/library"
        ));
        assert!(!key_is_under(b"/users/me", b"/users/me/library"));
        assert!(key_is_under(b"/users/me", b"/"));
        assert!(key_is_under(br"c:\windows\system32", br"c:\windows"));
        assert!(!key_is_under(br"c:\windows.old\system32", br"c:\windows"));
        assert!(!key_is_under(b"/users/me", b""));
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration_ms(42), "42 ms");
        assert_eq!(format_duration_ms(1_500), "1.5 s");
        assert_eq!(format_duration_ms(62_000), "1m 02s");
    }
}
