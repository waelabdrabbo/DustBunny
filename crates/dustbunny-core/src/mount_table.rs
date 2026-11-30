//! A cheap fingerprint of the mount table.
//!
//! Listing volumes measures every filesystem; noticing that something mounted
//! or unmounted only needs the set of mount points. Callers compare
//! fingerprints and pay for a full volume list only when it moved.

/// The sorted mount points, or `None` when the platform cannot answer cheaply.
pub fn mount_fingerprint() -> Option<Vec<Vec<u8>>> {
    let mut mounts = read_mounts()?;
    mounts.sort_unstable();
    mounts.dedup();
    Some(mounts)
}

#[cfg(target_os = "macos")]
fn read_mounts() -> Option<Vec<Vec<u8>>> {
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count < 0 {
        return None;
    }
    // Room for mounts that appear between the two calls.
    let capacity = count as usize + 8;
    let mut buffer: Vec<libc::statfs> = Vec::with_capacity(capacity);
    let bytes = (capacity * std::mem::size_of::<libc::statfs>()) as libc::c_int;
    // SAFETY: the kernel writes at most `bytes` into the buffer's capacity.
    let filled = unsafe { libc::getfsstat(buffer.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    if filled < 0 {
        return None;
    }
    // SAFETY: the kernel initialised the first `filled` records.
    unsafe { buffer.set_len(filled as usize) };
    Some(
        buffer
            .iter()
            .map(|fs| {
                fs.f_mntonname
                    .iter()
                    .take_while(|&&byte| byte != 0)
                    .map(|&byte| byte as u8)
                    .collect()
            })
            .collect(),
    )
}

#[cfg(target_os = "linux")]
fn read_mounts() -> Option<Vec<Vec<u8>>> {
    let table = std::fs::read("/proc/self/mounts").ok()?;
    Some(parse_proc_mounts(&table))
}

/// The mount point field of each `/proc/mounts` line, still octal-escaped:
/// the fingerprint only has to change when the table does.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_proc_mounts(table: &[u8]) -> Vec<Vec<u8>> {
    table
        .split(|&byte| byte == b'\n')
        .filter_map(|line| line.split(|&byte| byte == b' ').nth(1))
        .filter(|mount| !mount.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

#[cfg(windows)]
fn read_mounts() -> Option<Vec<Vec<u8>>> {
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
    // SAFETY: no arguments; returns a drive-letter bitmask.
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return None;
    }
    Some(
        (0u8..26)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|bit| vec![b'A' + bit, b':'])
            .collect(),
    )
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn read_mounts() -> Option<Vec<Vec<u8>>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_mount_point_column() {
        let table = b"sysfs /sys sysfs rw 0 0\n/dev/sda1 / ext4 rw 0 0\n\
/dev/sdb1 /media/My\\040Disk vfat rw 0 0\n";
        assert_eq!(
            parse_proc_mounts(table),
            vec![
                b"/sys".to_vec(),
                b"/".to_vec(),
                b"/media/My\\040Disk".to_vec()
            ]
        );
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_root_filesystem_is_in_the_fingerprint() {
        let mounts = mount_fingerprint().expect("mount table");
        assert!(mounts.iter().any(|mount| mount == b"/"));
        assert_eq!(mount_fingerprint(), Some(mounts));
    }
}
