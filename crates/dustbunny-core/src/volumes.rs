//! Volume discovery and mount relationships.

use crate::paths::{OsBytes, path_key};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use sysinfo::{DiskKind, Disks};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub id: String,
    pub name: String,
    pub mount: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub removable: bool,
    pub network: bool,
    pub kind: String,
    pub is_home: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VolumeSnapshot {
    pub volume_id: String,
    pub name: String,
    pub mount: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
}

impl VolumeInfo {
    pub fn used_fraction(&self) -> f64 {
        if self.total_bytes == 0 {
            0.0
        } else {
            self.used_bytes as f64 / self.total_bytes as f64
        }
    }
}

pub fn home_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf())
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    let home = home_dir();
    let home_key = home.as_deref().map(path_key);
    let disks = Disks::new_with_refreshed_list();
    let mut volumes: Vec<VolumeInfo> = disks
        .list()
        .iter()
        .filter(|disk| {
            let mount = disk.mount_point();
            if mount.as_os_str().is_empty() {
                return false;
            }
            #[cfg(target_os = "macos")]
            {
                // APFS exposes the system/Data volumes separately. They duplicate
                // the user-visible Macintosh HD row and make aggregate totals lie.
                if mount.starts_with("/System/Volumes/") {
                    return false;
                }
            }
            #[cfg(target_os = "linux")]
            {
                if disk.file_system() == "squashfs" {
                    return false;
                }
            }
            true
        })
        .map(|disk| {
            let total = disk.total_space();
            let available = disk.available_space();
            let used = total.saturating_sub(available);
            let mount_key = path_key(disk.mount_point());
            let file_system = disk.file_system().to_string_lossy().into_owned();
            let network = is_network_filesystem(&file_system);
            VolumeInfo {
                id: volume_id(&mount_key),
                name: {
                    let name = disk.name().to_string_lossy();
                    if name.is_empty() {
                        disk.mount_point().display().to_string()
                    } else {
                        name.into_owned()
                    }
                },
                mount: disk.mount_point().display().to_string(),
                file_system,
                total_bytes: total,
                available_bytes: available,
                used_bytes: used,
                removable: disk.is_removable(),
                network,
                kind: match disk.kind() {
                    DiskKind::HDD => "hdd",
                    DiskKind::SSD => "ssd",
                    _ => "unknown",
                }
                .to_owned(),
                is_home: home_key
                    .as_ref()
                    .is_some_and(|key| is_within(&mount_key, key)),
            }
        })
        .collect();
    volumes.sort_by(|a, b| a.mount.cmp(&b.mount));
    volumes.dedup_by(|a, b| a.mount == b.mount);
    volumes
}

pub fn snapshot_volumes(volumes: &[VolumeInfo]) -> Vec<VolumeSnapshot> {
    volumes
        .iter()
        .map(|volume| VolumeSnapshot {
            volume_id: volume.id.clone(),
            name: volume.name.clone(),
            mount: volume.mount.clone(),
            file_system: volume.file_system.clone(),
            total_bytes: volume.total_bytes,
            available_bytes: volume.available_bytes,
            used_bytes: volume.used_bytes,
        })
        .collect()
}

/// Find the volume containing a path by longest mount prefix.
pub fn containing_volume<'a>(path: &Path, volumes: &'a [VolumeInfo]) -> Option<&'a VolumeInfo> {
    let key = path_key(path);
    volumes
        .iter()
        .filter(|volume| {
            let mount_key = path_key(Path::new(&volume.mount));
            is_within(&mount_key, &key) || mount_key == key
        })
        .max_by_key(|volume| volume.mount.len())
}

/// True when `path` is at the volume's mount root (a full-volume scan).
pub fn is_volume_root(path: &Path, volume: &VolumeInfo) -> bool {
    path_key(path) == path_key(Path::new(&volume.mount))
}

/// Every mounted filesystem, keyed the same way as other path lookups.
///
/// The volume list leaves out the APFS system volumes, but the walk still needs
/// them: `/System/Volumes/Data` is a mount point that shares its device with
/// `/`, so a device comparison cannot recognise it as a boundary.
pub fn mount_points() -> HashSet<Vec<u8>> {
    Disks::new_with_refreshed_list()
        .list()
        .iter()
        .map(|disk| path_key(disk.mount_point()))
        .collect()
}

/// Whether the walk should stop at a directory instead of descending.
///
/// A mount whose device is the one already being walked does not add space: it
/// is a second name for a subtree the walk can also reach directly, as with
/// APFS firmlinks and `/System/Volumes/Data`, or a bind mount. Those are always
/// skipped. A mount of a different device follows `cross_filesystems`.
pub fn skips_mount(is_mount: bool, device_changed: bool, crosses_filesystems: bool) -> bool {
    if is_mount && !device_changed {
        return true;
    }
    device_changed && !crosses_filesystems
}

pub fn refresh_volume(mount: &str) -> Option<VolumeInfo> {
    list_volumes()
        .into_iter()
        .find(|volume| path_key(Path::new(&volume.mount)) == path_key(Path::new(mount)))
}

pub fn is_within(parent_key: &[u8], child_key: &[u8]) -> bool {
    if parent_key.is_empty() {
        return true;
    }
    if child_key == parent_key {
        return true;
    }
    if !child_key.starts_with(parent_key) {
        return false;
    }
    #[cfg(windows)]
    let sep = b'\\';
    #[cfg(not(windows))]
    let sep = b'/';
    if parent_key.last().copied() == Some(sep) {
        return true;
    }
    let next = child_key.get(parent_key.len()).copied();
    #[cfg(windows)]
    {
        next == Some(b'\\') || next == Some(b'/')
    }
    #[cfg(not(windows))]
    {
        next == Some(b'/')
    }
}

pub fn is_network_filesystem(fs: &str) -> bool {
    let fs = fs.to_ascii_lowercase();
    [
        "nfs",
        "smb",
        "cifs",
        "afpfs",
        "webdav",
        "davfs",
        "fuse.sshfs",
        "9p",
        "lustre",
        "gluster",
    ]
    .iter()
    .any(|needle| fs.contains(needle))
}

fn volume_id(mount_key: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    mount_key.hash(&mut hasher);
    format!("vol-{:016x}", hasher.finish())
}

/// Display path for a volume, preferring the label but keeping the mount
/// available to the UI.
pub fn volume_label(volume: &VolumeInfo) -> String {
    if volume.name.is_empty() {
        volume.mount.clone()
    } else {
        format!("{} — {}", volume.name, volume.mount)
    }
}

/// Path used for "whole disk" presets on each platform.
pub fn whole_disk_root() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("SystemDrive")
            .map(PathBuf::from)
            .map(|p| p.join("\\"))
            .or_else(|| Some(PathBuf::from("C:\\")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Some(PathBuf::from("/"))
    }
}

/// Canonicalize a root without requiring it to be a directory yet. Missing
/// paths are reported as normal I/O errors by the caller.
pub fn canonical_root(path: &Path) -> std::io::Result<PathBuf> {
    let canonical = std::fs::canonicalize(path)?;
    Ok(canonical)
}

pub fn display_path(path: &Path) -> String {
    OsBytes::from_path(path).display()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_boundary_is_respected() {
        assert!(is_within(b"/Users/me", b"/Users/me/Documents"));
        assert!(!is_within(b"/Users/me", b"/Users/meow"));
    }

    #[test]
    fn detects_network_filesystems() {
        assert!(is_network_filesystem("nfs4"));
        assert!(is_network_filesystem("SMB3"));
        assert!(!is_network_filesystem("apfs"));
    }

    #[test]
    fn same_device_mounts_are_always_skipped() {
        assert!(skips_mount(true, false, false));
        assert!(skips_mount(true, false, true));
    }

    #[test]
    fn other_mounts_follow_the_option() {
        assert!(skips_mount(true, true, false));
        assert!(!skips_mount(true, true, true));
        assert!(skips_mount(false, true, false));
        assert!(!skips_mount(false, true, true));
        assert!(!skips_mount(false, false, false));
    }
}
