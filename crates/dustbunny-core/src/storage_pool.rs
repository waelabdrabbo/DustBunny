//! Which mounted volumes draw on the same free space.
//!
//! APFS volumes share their container, Btrfs subvolumes and bind mounts share
//! a partition, ZFS datasets share a pool, and one Windows volume can be
//! mounted in several places. A warning about free space concerns the pool.

use crate::volumes::VolumeInfo;

/// A key that is equal for volumes sharing one pool of free space. A volume
/// that nothing identifies is a pool of its own.
pub fn pool_key(volume: &VolumeInfo) -> String {
    platform_pool(volume).unwrap_or_else(|| volume.mount.clone())
}

#[cfg(target_os = "macos")]
fn platform_pool(volume: &VolumeInfo) -> Option<String> {
    let device = crate::volumes::disk_identity::mount_device(&volume.mount)?;
    if !volume.file_system.eq_ignore_ascii_case("apfs") {
        return Some(device);
    }
    crate::volumes::disk_identity::whole_disk_identifier(device.strip_prefix("/dev/")?)
}

#[cfg(windows)]
fn platform_pool(volume: &VolumeInfo) -> Option<String> {
    windows_volume(&volume.mount)
}

#[cfg(windows)]
fn windows_volume(mount: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    let mut path = mount.trim_end_matches('\\').to_owned();
    path.push('\\');
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // `\\?\Volume{GUID}\` is 49 characters and a terminator.
    let mut name = [0_u16; 64];
    // SAFETY: the path is NUL-terminated and `name` has the stated length.
    let found = unsafe {
        GetVolumeNameForVolumeMountPointW(path.as_ptr(), name.as_mut_ptr(), name.len() as u32)
    };
    if found == 0 {
        return None;
    }
    let end = name.iter().position(|unit| *unit == 0)?;
    Some(String::from_utf16_lossy(&name[..end]))
}

#[cfg(target_os = "linux")]
fn platform_pool(volume: &VolumeInfo) -> Option<String> {
    linux_pool(&volume.name, &volume.file_system)
}

/// Linux volumes are named after their mount source.
#[cfg(any(target_os = "linux", test))]
fn linux_pool(source: &str, file_system: &str) -> Option<String> {
    if file_system == "zfs" {
        return source.split('/').next().map(|pool| format!("zfs:{pool}"));
    }
    source.starts_with("/dev/").then(|| source.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_mounts_share_a_pool_through_their_source() {
        assert_eq!(
            linux_pool("/dev/sda2", "btrfs"),
            Some("/dev/sda2".to_owned())
        );
        assert_eq!(
            linux_pool("tank/home", "zfs"),
            linux_pool("tank/var", "zfs")
        );
        assert_ne!(linux_pool("tank", "zfs"), linux_pool("other", "zfs"));
        assert_eq!(linux_pool("tmpfs", "tmpfs"), None);
        assert_eq!(linux_pool("overlay", "overlay"), None);
    }

    #[test]
    fn this_computer_identifies_its_home_volume() {
        let volumes = crate::volumes::list_volume_capacity();
        let home = volumes.iter().find(|volume| volume.is_home);
        if let Some(home) = home {
            let key = pool_key(home);
            assert!(!key.is_empty());
            assert_eq!(key, pool_key(home));
        }
    }
}
