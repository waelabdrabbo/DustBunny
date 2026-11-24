//! Inspect and empty the OS Trash / Recycle Bin.

use crate::error::{Error, Result};
use crate::now_rfc3339;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TrashInfo {
    pub supported: bool,
    pub items: u64,
    pub bytes: u64,
    pub restricted: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrashEmptyResult {
    pub removed: u64,
    pub bytes: u64,
    pub finished_at: String,
}

/// Measure the current user's OS Trash without modifying any files.
pub fn inspect_trash() -> TrashInfo {
    #[cfg(target_os = "macos")]
    {
        let Some(home) = crate::volumes::home_dir() else {
            return TrashInfo::default();
        };
        inspect_trash_dir(&home.join(".Trash"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let Some(dir) = linux_trash_files_dir() else {
            return TrashInfo::default();
        };
        inspect_trash_dir(&dir)
    }
    #[cfg(target_os = "windows")]
    {
        inspect_windows_recycle_bin()
    }
}

/// Permanently empty the OS Trash after explicit user confirmation.
pub fn empty_trash() -> Result<TrashEmptyResult> {
    let before = inspect_trash();
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg("tell application \"Finder\" to empty trash")
            .output()
            .map_err(|err| Error::internal(format!("cannot empty Trash: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(if stderr.is_empty() {
                "Finder refused to empty Trash".to_owned()
            } else {
                format!("cannot empty Trash: {stderr}")
            }));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let root = linux_trash_root()
            .ok_or_else(|| Error::internal("cannot locate XDG Trash directory".to_owned()))?;
        empty_dir_contents(&root.join("files"))?;
        empty_dir_contents(&root.join("info"))?;
    }
    #[cfg(target_os = "windows")]
    {
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Clear-RecycleBin -Force -ErrorAction Stop",
            ])
            .output()
            .map_err(|err| Error::internal(format!("cannot empty Recycle Bin: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(Error::internal(format!(
                "cannot empty Recycle Bin: {stderr}"
            )));
        }
    }

    Ok(TrashEmptyResult {
        removed: before.items,
        bytes: before.bytes,
        finished_at: now_rfc3339(),
    })
}

pub fn inspect_trash_dir(root: &Path) -> TrashInfo {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return TrashInfo {
                supported: true,
                items: 0,
                bytes: 0,
                restricted: false,
            };
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return TrashInfo {
                supported: true,
                items: 0,
                bytes: 0,
                restricted: true,
            };
        }
        Err(_) => {
            return TrashInfo {
                supported: true,
                items: 0,
                bytes: 0,
                restricted: false,
            };
        }
    };

    let mut items = 0u64;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == ".DS_Store" {
            continue;
        }
        items = items.saturating_add(1);
        let path = entry.path();
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => stack.push(path),
            Ok(meta) => bytes = bytes.saturating_add(entry_bytes(&meta)),
            Err(_) => {}
        }
    }

    while let Some(dir) = stack.pop() {
        let Ok(children) = std::fs::read_dir(&dir) else {
            continue;
        };
        for child in children.flatten() {
            let path = child.path();
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => stack.push(path),
                Ok(meta) => bytes = bytes.saturating_add(entry_bytes(&meta)),
                Err(_) => {}
            }
        }
    }

    TrashInfo {
        supported: true,
        items,
        bytes,
        restricted: false,
    }
}

fn entry_bytes(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let allocated = meta.blocks().saturating_mul(512);
        if allocated > 0 { allocated } else { meta.len() }
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_trash_root() -> Option<PathBuf> {
    let home = crate::volumes::home_dir()?;
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local").join("share"));
    Some(data.join("Trash"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_trash_files_dir() -> Option<PathBuf> {
    Some(linux_trash_root()?.join("files"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn empty_dir_contents(dir: &Path) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(Error::Io(err)),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn inspect_windows_recycle_bin() -> TrashInfo {
    let script = "$s = New-Object -ComObject Shell.Application; $b = $s.NameSpace(0xa); $items = @($b.Items()); $bytes = ($items | Measure-Object -Property Size -Sum).Sum; if (-not $bytes) { $bytes = 0 }; \"$($items.Count)|$bytes\"";
    let Ok(output) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return TrashInfo {
            supported: true,
            items: 0,
            bytes: 0,
            restricted: false,
        };
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.trim().split('|');
    let items = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let bytes = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    TrashInfo {
        supported: true,
        items,
        bytes,
        restricted: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_trash_dir_counts_top_level_items_and_nested_bytes() {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-trash-test-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("one.bin"), vec![1u8; 4096]).unwrap();
        std::fs::write(dir.join("folder/two.bin"), vec![2u8; 8192]).unwrap();
        std::fs::write(dir.join(".DS_Store"), b"skip").unwrap();

        let info = inspect_trash_dir(&dir);
        assert!(info.supported);
        assert!(!info.restricted);
        assert_eq!(info.items, 2);
        assert!(info.bytes >= 4096 + 8192);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_missing_trash_dir_is_empty_and_not_restricted() {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-trash-missing-{}", uuid::Uuid::now_v7()));
        let info = inspect_trash_dir(&dir);
        assert!(info.supported);
        assert!(!info.restricted);
        assert_eq!(info.items, 0);
        assert_eq!(info.bytes, 0);
    }
}
