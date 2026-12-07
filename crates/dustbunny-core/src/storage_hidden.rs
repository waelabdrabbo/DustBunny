//! Platform probes for space a file walk cannot attribute to a file.
//!
//! Local snapshots, purgeable capacity, and fixed system reserve files belong
//! to the volume rather than to any path inside it. The probes here are
//! read-only and best-effort, except the explicit macOS snapshot deletion and
//! thinning calls.

use crate::coverage::{LocalSnapshotInfo, VolumeSpaceDetails};
use crate::paths::path_key;
use crate::{Error, Result};
use std::path::Path;

const TM_PREFIX: &str = "com.apple.TimeMachine.";
const SNAPSHOT_ID_LEN: usize = 17;
const MAX_THIN_BYTES: u64 = 1_099_511_627_776;

/// Snapshot, purgeable, and reserve figures for one mount.
///
/// Every field is best-effort: a probe that is unavailable, denied, or silent
/// leaves its field `None` instead of failing the call.
pub fn volume_space_details(mount: &str) -> VolumeSpaceDetails {
    let snapshots = probe_snapshots(mount);
    VolumeSpaceDetails {
        purgeable_bytes: purgeable_bytes(mount),
        snapshots_bytes: snapshots.bytes,
        snapshots: snapshots.items,
    }
}

/// Capacity the OS reports it can reclaim on demand, if any.
pub fn purgeable_bytes(mount: &str) -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        macos::purgeable_bytes(mount)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = mount;
        None
    }
}

/// Local filesystem snapshots of the volume holding `mount`.
pub fn local_snapshots(mount: &str) -> Vec<LocalSnapshotInfo> {
    probe_snapshots(mount).items
}

/// Remove one allowlisted local Time Machine snapshot.
///
/// `snapshot_id` must be a `YYYY-MM-DD-HHMMSS` local snapshot id that the
/// platform lists as deletable on `mount`.
pub fn delete_local_snapshot(mount: &str, snapshot_id: &str) -> Result<()> {
    validate_snapshot_id(snapshot_id)?;
    validate_mount(mount)?;
    #[cfg(target_os = "macos")]
    {
        let snapshots = probe_snapshots(mount).items;
        if !snapshots
            .iter()
            .any(|snapshot| snapshot.deletable && snapshot.id == snapshot_id)
        {
            return Err(Error::InvalidPath(format!(
                "no deletable local snapshot {snapshot_id} on {mount}"
            )));
        }
        macos::delete(snapshot_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(Error::UnsupportedFormat(
            "deleting local snapshots is only supported on macOS".to_owned(),
        ))
    }
}

/// Thin local snapshots until at least `target_bytes` are reclaimed.
pub fn thin_local_snapshots(mount: &str, target_bytes: u64) -> Result<()> {
    validate_thin_target(target_bytes)?;
    validate_mount(mount)?;
    #[cfg(target_os = "macos")]
    {
        macos::thin(mount, target_bytes)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(Error::UnsupportedFormat(
            "thinning local snapshots is only supported on macOS".to_owned(),
        ))
    }
}

/// Bytes held by fixed system files no walk can remove (Windows hibernation,
/// paging, and swap files). `None` when the platform keeps none, reports them
/// as absent, or the scanned mounts do not include the drive that holds them.
pub fn system_reserve_bytes(mounts: &[std::path::PathBuf]) -> Option<u64> {
    #[cfg(windows)]
    {
        windows::system_reserve_bytes(mounts)
    }
    #[cfg(not(windows))]
    {
        let _ = mounts;
        None
    }
}

#[derive(Default)]
struct SnapshotProbe {
    items: Vec<LocalSnapshotInfo>,
    bytes: Option<u64>,
}

fn probe_snapshots(mount: &str) -> SnapshotProbe {
    #[cfg(target_os = "macos")]
    {
        macos::snapshots(mount)
    }
    #[cfg(target_os = "linux")]
    {
        linux::snapshots(mount)
    }
    #[cfg(windows)]
    {
        windows::snapshots(mount)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = mount;
        SnapshotProbe::default()
    }
}

fn validate_thin_target(target_bytes: u64) -> Result<()> {
    if !(1..=MAX_THIN_BYTES).contains(&target_bytes) {
        return Err(Error::InvalidPath(format!(
            "snapshot thinning target must be between 1 and {MAX_THIN_BYTES} bytes"
        )));
    }
    Ok(())
}

fn validate_mount(mount: &str) -> Result<()> {
    let path = Path::new(mount);
    if mount.trim().is_empty() || !path.is_absolute() {
        return Err(Error::InvalidPath(format!(
            "{mount:?} is not an absolute mount point"
        )));
    }
    if !path.is_dir() {
        return Err(Error::NotFound(format!("{mount} is not a directory")));
    }
    if !crate::volumes::mount_points().contains(&path_key(path)) {
        return Err(Error::InvalidPath(format!(
            "{mount} is not a mounted volume"
        )));
    }
    Ok(())
}

/// Validate an APFS local snapshot date in `YYYY-MM-DD-HHMMSS` form.
pub fn validate_snapshot_id(snapshot_id: &str) -> Result<()> {
    let shape_ok = snapshot_id.len() == SNAPSHOT_ID_LEN
        && snapshot_id
            .bytes()
            .enumerate()
            .all(|(index, byte)| match index {
                4 | 7 | 10 => byte == b'-',
                _ => byte.is_ascii_digit(),
            });
    if !shape_ok {
        return Err(Error::InvalidPath(format!(
            "snapshot id {snapshot_id:?} is not YYYY-MM-DD-HHMMSS"
        )));
    }
    let component = |range: std::ops::Range<usize>| -> u32 {
        snapshot_id
            .get(range)
            .and_then(|digits| digits.parse().ok())
            .unwrap_or(0)
    };
    let month = component(5..7);
    let day = component(8..10);
    let hour = component(11..13);
    let minute = component(13..15);
    let second = component(15..17);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(Error::InvalidPath(format!(
            "snapshot id {snapshot_id:?} has no valid date"
        )));
    }
    Ok(())
}

/// The date id and creation timestamp of an allowlisted local Time Machine
/// snapshot name.
pub fn extract_tm_date(name: &str) -> Option<(String, Option<String>)> {
    let suffix = name.strip_prefix(TM_PREFIX)?;
    let date = suffix.strip_suffix(".local").unwrap_or(suffix);
    validate_snapshot_id(date).ok()?;
    Some((date.to_owned(), created_at_from_id(date)))
}

fn created_at_from_id(snapshot_id: &str) -> Option<String> {
    let year = snapshot_id.get(0..4)?;
    let month = snapshot_id.get(5..7)?;
    let day = snapshot_id.get(8..10)?;
    let time = snapshot_id.get(11..17)?;
    Some(format!(
        "{year}-{month}-{day}T{}:{}:{}",
        time.get(0..2)?,
        time.get(2..4)?,
        time.get(4..6)?
    ))
}

/// Parse `diskutil apfs listSnapshots -plist` output.
///
/// Names are kept whole. A Time Machine name gets its date id and timestamp;
/// any other snapshot uses the APFS UUID as its id because it has no date.
pub fn parse_diskutil_snapshots(plist: &str, mount: &str) -> Vec<LocalSnapshotInfo> {
    let Ok(value) = plist::from_bytes::<plist::Value>(plist.as_bytes()) else {
        return Vec::new();
    };
    let Some(entries) = value
        .as_dictionary()
        .and_then(|dictionary| dictionary.get("Snapshots"))
        .and_then(plist::Value::as_array)
    else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let dictionary = entry.as_dictionary()?;
            let name = dictionary.get("SnapshotName")?.as_string()?;
            let uuid = dictionary
                .get("SnapshotUUID")
                .and_then(plist::Value::as_string);
            Some(snapshot_info(name, uuid, snapshot_size(dictionary), mount))
        })
        .collect()
}

fn snapshot_size(dictionary: &plist::Dictionary) -> Option<u64> {
    ["SnapshotSize", "Size"].iter().find_map(|key| {
        let value = dictionary.get(key)?;
        value.as_unsigned_integer().or_else(|| {
            value
                .as_signed_integer()
                .and_then(|size| u64::try_from(size).ok())
        })
    })
}

fn snapshot_info(
    name: &str,
    uuid: Option<&str>,
    bytes: Option<u64>,
    mount: &str,
) -> LocalSnapshotInfo {
    let tm = extract_tm_date(name);
    let deletable = tm.is_some();
    let (id, created_at) = match tm {
        Some((id, created_at)) => (id, created_at),
        None => (
            uuid.filter(|uuid| !uuid.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| name.to_owned()),
            None,
        ),
    };
    LocalSnapshotInfo {
        id,
        name: name.to_owned(),
        volume: mount.to_owned(),
        created_at,
        bytes,
        deletable,
    }
}

/// Snapshot names from `tmutil listlocalsnapshots` output.
pub fn parse_tmutil_names(output: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    output
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("com.apple."))
        .filter(|line| seen.insert((*line).to_owned()))
        .map(str::to_owned)
        .collect()
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn merge_snapshots(
    mut snapshots: Vec<LocalSnapshotInfo>,
    names: &[String],
    mount: &str,
) -> Vec<LocalSnapshotInfo> {
    let mut seen: std::collections::HashSet<String> = snapshots
        .iter()
        .map(|snapshot| snapshot.name.clone())
        .collect();
    for name in names {
        if seen.insert(name.clone()) {
            snapshots.push(snapshot_info(name, None, None, mount));
        }
    }
    snapshots
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn sum_snapshot_bytes(snapshots: &[LocalSnapshotInfo]) -> Option<u64> {
    let mut total = 0u64;
    let mut known = false;
    for bytes in snapshots.iter().filter_map(|snapshot| snapshot.bytes) {
        total = total.saturating_add(bytes);
        known = true;
    }
    known.then_some(total)
}

/// Parse `zfs list -H -o name,used -t snapshot` rows.
pub fn parse_zfs_snapshots(output: &str, mount: &str) -> Vec<LocalSnapshotInfo> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            if !name.contains('@') {
                return None;
            }
            let bytes = fields.next().and_then(parse_zfs_size);
            Some(LocalSnapshotInfo {
                id: name.to_owned(),
                name: name.to_owned(),
                volume: mount.to_owned(),
                created_at: None,
                bytes,
                deletable: false,
            })
        })
        .collect()
}

fn parse_zfs_size(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || text == "-" || text.eq_ignore_ascii_case("none") {
        return None;
    }
    let digits_end = text
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(text.len());
    let (number, suffix) = text.split_at(digits_end);
    let value: f64 = number.parse().ok()?;
    let multiplier = match suffix.trim().to_ascii_uppercase().as_str() {
        "" | "B" => 1u64,
        "K" | "KB" | "KIB" => 1 << 10,
        "M" | "MB" | "MIB" => 1 << 20,
        "G" | "GB" | "GIB" => 1 << 30,
        "T" | "TB" | "TIB" => 1u64 << 40,
        "P" | "PB" | "PIB" => 1u64 << 50,
        "E" | "EB" | "EIB" => 1u64 << 60,
        _ => return None,
    };
    Some((value * multiplier as f64) as u64)
}

/// Parse `btrfs subvolume list -r` rows into read-only subvolumes.
pub fn parse_btrfs_subvolumes(output: &str, mount: &str) -> Vec<LocalSnapshotInfo> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let id = line.strip_prefix("ID ")?.split_whitespace().next()?;
            let (_before, path) = line.rsplit_once(" path ")?;
            let path = path.trim();
            if path.is_empty() {
                return None;
            }
            Some(LocalSnapshotInfo {
                id: id.to_owned(),
                name: path.to_owned(),
                volume: mount.to_owned(),
                created_at: None,
                bytes: None,
                deletable: false,
            })
        })
        .collect()
}

/// The "Used Shadow Copy Storage space" figures from
/// `vssadmin list shadowstorage`, summed across shadow-storage associations.
pub fn parse_vssadmin_used_shadow_storage(output: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut found = false;
    for line in output.lines() {
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        if !label
            .to_ascii_lowercase()
            .contains("used shadow copy storage space")
        {
            continue;
        }
        if let Some(bytes) = parse_windows_size(value) {
            total = total.saturating_add(bytes);
            found = true;
        }
    }
    found.then_some(total)
}

/// Parse locale-independent JSON output from
/// `Get-CimInstance -ClassName Win32_ShadowStorage | Select-Object UsedSpace,AllocatedSpace | ConvertTo-Json -Compress`.
pub fn parse_wmi_shadow_storage_json(output: &str) -> Option<u64> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let entries: Vec<&serde_json::Value> = match &value {
        serde_json::Value::Array(items) => items.iter().collect(),
        serde_json::Value::Object(_) => vec![&value],
        _ => return None,
    };
    let mut total = 0u64;
    let mut found = false;
    for entry in entries {
        let bytes = entry
            .get("UsedSpace")
            .and_then(serde_json::Value::as_u64)
            .or_else(|| {
                entry
                    .get("AllocatedSpace")
                    .and_then(serde_json::Value::as_u64)
            });
        if let Some(bytes) = bytes {
            total = total.saturating_add(bytes);
            found = true;
        }
    }
    found.then_some(total)
}

fn parse_windows_size(text: &str) -> Option<u64> {
    let text = text.split('(').next()?.trim();
    let mut fields = text.split_whitespace();
    let value: f64 = fields.next()?.parse().ok()?;
    let unit = fields.next().unwrap_or("B").to_ascii_uppercase();
    let multiplier = match unit.as_str() {
        "B" | "BYTE" | "BYTES" => 1u64,
        "KB" => 1 << 10,
        "MB" => 1 << 20,
        "GB" => 1 << 30,
        "TB" => 1u64 << 40,
        "PB" => 1u64 << 50,
        _ => return None,
    };
    Some((value * multiplier as f64) as u64)
}

/// The filesystem type `/proc/mounts` records for `mount`.
pub fn fs_type_for_mount(mount: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let contents = std::fs::read_to_string("/proc/mounts").ok()?;
        fs_type_from_mounts(&contents, mount)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = mount;
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn fs_type_from_mounts(contents: &str, mount: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        fields.next()?;
        let point = fields.next()?;
        let file_system = fields.next()?;
        (decode_mount_field(point) == mount).then(|| file_system.to_owned())
    })
}

#[cfg(any(target_os = "linux", test))]
fn decode_mount_field(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let digits = &bytes[index + 1..index + 4];
            if digits.iter().all(|digit| (b'0'..=b'7').contains(digit)) {
                let value = u16::from(digits[0] - b'0') * 64
                    + u16::from(digits[1] - b'0') * 8
                    + u16::from(digits[2] - b'0');
                out.push(value as u8);
                index += 4;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{
        LocalSnapshotInfo, SnapshotProbe, merge_snapshots, parse_diskutil_snapshots,
        parse_tmutil_names, sum_snapshot_bytes,
    };
    use crate::{Error, Result};
    use std::process::Command;

    const DISKUTIL: &str = "/usr/sbin/diskutil";
    const TMUTIL: &str = "/usr/bin/tmutil";

    pub(super) fn snapshots(mount: &str) -> SnapshotProbe {
        let (diskutil, names) = std::thread::scope(|scope| {
            let diskutil = scope.spawn(|| diskutil_snapshots(mount));
            let names = scope.spawn(|| tmutil_names(mount));
            (
                diskutil.join().unwrap_or_default(),
                names.join().unwrap_or_default(),
            )
        });
        let merged = merge_snapshots(diskutil, &names, mount);
        SnapshotProbe {
            bytes: sum_snapshot_bytes(&merged),
            items: merged,
        }
    }

    fn diskutil_snapshots(mount: &str) -> Vec<LocalSnapshotInfo> {
        let output = Command::new(DISKUTIL)
            .args(["apfs", "listSnapshots", mount, "-plist"])
            .output();
        match output {
            Ok(output) if output.status.success() => {
                parse_diskutil_snapshots(&String::from_utf8_lossy(&output.stdout), mount)
            }
            _ => Vec::new(),
        }
    }

    fn tmutil_names(mount: &str) -> Vec<String> {
        let output = Command::new(TMUTIL)
            .args(["listlocalsnapshots", mount])
            .output();
        match output {
            Ok(output) if output.status.success() => {
                parse_tmutil_names(&String::from_utf8_lossy(&output.stdout))
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn purgeable_bytes(mount: &str) -> Option<u64> {
        let important = important_usage_available(mount)?;
        let available = raw_available(mount)?;
        let purgeable = important.saturating_sub(available);
        (purgeable > 0).then_some(purgeable)
    }

    fn important_usage_available(mount: &str) -> Option<u64> {
        use objc2::rc::{Retained, autoreleasepool};
        use objc2::runtime::AnyObject;
        use objc2_foundation::{
            NSNumber, NSString, NSURL, NSURLVolumeAvailableCapacityForImportantUsageKey,
        };

        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(mount));
            let mut value: Option<Retained<AnyObject>> = None;
            // SAFETY: the key reports an NSNumber, the type this method writes,
            // and the URL was built from a path that exists.
            unsafe {
                url.getResourceValue_forKey_error(
                    &mut value,
                    NSURLVolumeAvailableCapacityForImportantUsageKey,
                )
            }
            .ok()?;
            let number = value?.downcast::<NSNumber>().ok()?;
            Some(number.unsignedLongLongValue())
        })
    }

    fn raw_available(mount: &str) -> Option<u64> {
        let raw = std::ffi::CString::new(mount.as_bytes()).ok()?;
        // SAFETY: `raw` is NUL-terminated and statfs only writes its struct.
        let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(raw.as_ptr(), &mut stats) } != 0 {
            return None;
        }
        Some(stats.f_bavail.saturating_mul(u64::from(stats.f_bsize)))
    }

    pub(super) fn delete(snapshot_id: &str) -> Result<()> {
        run_tmutil(
            &["deletelocalsnapshots", snapshot_id],
            "cannot delete local snapshot",
        )
    }

    pub(super) fn thin(mount: &str, target_bytes: u64) -> Result<()> {
        let target = target_bytes.to_string();
        run_tmutil(
            &["thinlocalsnapshots", mount, &target, "4"],
            "cannot thin local snapshots",
        )
    }

    fn run_tmutil(args: &[&str], context: &str) -> Result<()> {
        let output = Command::new(TMUTIL)
            .args(args)
            .output()
            .map_err(|err| Error::internal(format!("{context}: {err}")))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(Error::internal(if stderr.is_empty() {
            format!("{context}: tmutil exited with {}", output.status)
        } else {
            format!("{context}: {stderr}")
        }))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{
        LocalSnapshotInfo, SnapshotProbe, fs_type_for_mount, parse_btrfs_subvolumes,
        parse_zfs_snapshots, sum_snapshot_bytes,
    };
    use std::process::Command;

    pub(super) fn snapshots(mount: &str) -> SnapshotProbe {
        let items = match fs_type_for_mount(mount).as_deref() {
            Some("btrfs") => btrfs_snapshots(mount),
            Some("zfs") => zfs_snapshots(mount),
            _ => Vec::new(),
        };
        SnapshotProbe {
            bytes: sum_snapshot_bytes(&items),
            items,
        }
    }

    fn btrfs_snapshots(mount: &str) -> Vec<LocalSnapshotInfo> {
        let output = Command::new("btrfs")
            .args(["subvolume", "list", "-r", mount])
            .output();
        match output {
            Ok(output) if output.status.success() => {
                parse_btrfs_subvolumes(&String::from_utf8_lossy(&output.stdout), mount)
            }
            _ => Vec::new(),
        }
    }

    fn zfs_snapshots(mount: &str) -> Vec<LocalSnapshotInfo> {
        let output = Command::new("zfs")
            .args(["list", "-H", "-o", "name,used", "-t", "snapshot"])
            .output();
        match output {
            Ok(output) if output.status.success() => {
                parse_zfs_snapshots(&String::from_utf8_lossy(&output.stdout), mount)
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::{SnapshotProbe, parse_vssadmin_used_shadow_storage, parse_wmi_shadow_storage_json};
    use std::path::PathBuf;
    use std::process::Command;

    pub(super) fn snapshots(_mount: &str) -> SnapshotProbe {
        SnapshotProbe {
            items: Vec::new(),
            bytes: shadow_storage_bytes(),
        }
    }

    pub(super) fn system_reserve_bytes(mounts: &[std::path::PathBuf]) -> Option<u64> {
        let drive = std::env::var_os("SystemDrive")
            .map(|drive| drive.to_string_lossy().into_owned())
            .unwrap_or_else(|| "C:".to_owned());
        let on_system_drive = mounts.iter().any(|mount| {
            mount
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with(&drive.to_ascii_uppercase())
        });
        if !on_system_drive {
            return None;
        }
        let mut total = 0u64;
        let mut found = false;
        for name in ["hiberfil.sys", "pagefile.sys", "swapfile.sys"] {
            let full = format!("{drive}\\{name}");
            let size = find_file_size(&full).or_else(|| {
                std::fs::metadata(&full)
                    .ok()
                    .filter(|meta| meta.is_file())
                    .map(|meta| meta.len())
            });
            if let Some(bytes) = size {
                total = total.saturating_add(bytes);
                found = true;
            }
        }
        found.then_some(total)
    }

    /// Query file size from the parent directory entry without opening the file,
    /// avoiding `ERROR_SHARING_VIOLATION` on locked `pagefile.sys`/`hiberfil.sys`.
    fn find_file_size(path: &str) -> Option<u64> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FindClose, FindFirstFileW, WIN32_FIND_DATAW,
        };

        let wide: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let handle = unsafe { FindFirstFileW(wide.as_ptr(), &raw mut data) };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        unsafe {
            FindClose(handle);
        }
        if data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return None;
        }
        Some(((u64::from(data.nFileSizeHigh)) << 32) | u64::from(data.nFileSizeLow))
    }

    fn shadow_storage_bytes() -> Option<u64> {
        if let Some(bytes) = wmi_shadow_storage_bytes() {
            return Some(bytes);
        }
        vssadmin_shadow_storage_bytes()
    }

    fn wmi_shadow_storage_bytes() -> Option<u64> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let mut command = Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance -ClassName Win32_ShadowStorage -ErrorAction SilentlyContinue | Select-Object UsedSpace,AllocatedSpace | ConvertTo-Json -Compress",
        ]);
        command.creation_flags(CREATE_NO_WINDOW);
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        parse_wmi_shadow_storage_json(&String::from_utf8_lossy(&output.stdout))
    }

    fn vssadmin_shadow_storage_bytes() -> Option<u64> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let root = std::env::var_os("SystemRoot").map(PathBuf::from);
        let program = root
            .map(|root| root.join("System32").join("vssadmin.exe"))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("vssadmin"));
        let mut command = Command::new(program);
        command.args(["list", "shadowstorage"]);
        command.creation_flags(CREATE_NO_WINDOW);
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        parse_vssadmin_used_shadow_storage(&String::from_utf8_lossy(&output.stdout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISKUTIL_GOLDEN: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Snapshots</key>
	<array>
		<dict>
			<key>LimitingContainerShrink</key>
			<true/>
			<key>Purgeable</key>
			<false/>
			<key>RevertTo</key>
			<false/>
			<key>RootTo</key>
			<false/>
			<key>SnapshotName</key>
			<string>com.apple.os.update-5EAEB3CC027918533FF72C50AB959F1FB19B7F17D4D1B9C09329E5C04E193F54</string>
			<key>SnapshotUUID</key>
			<string>C721AE9F-BE5F-461B-B7A6-99EC9C165821</string>
			<key>SnapshotXID</key>
			<integer>15097689</integer>
		</dict>
		<dict>
			<key>Purgeable</key>
			<false/>
			<key>SnapshotName</key>
			<string>com.apple.TimeMachine.2026-11-23-184512.local</string>
			<key>SnapshotUUID</key>
			<string>0F1D9E2A-0000-0000-0000-000000000001</string>
			<key>SnapshotXID</key>
			<integer>15097861</integer>
		</dict>
	</array>
</dict>
</plist>
"#;

    const TMUTIL_OUTPUT: &str = "Snapshots for disk /:\n\
com.apple.os.update-5EAEB3CC027918533FF72C50AB959F1FB19B7F17D4D1B9C09329E5C04E193F54\n\
com.apple.TimeMachine.2026-11-23-184512.local\n\
com.apple.TimeMachine.2026-11-24-010203.local\n";

    fn snapshot(name: &str) -> LocalSnapshotInfo {
        snapshot_info(name, None, None, "/")
    }

    #[test]
    fn golden_diskutil_capture_keeps_the_system_snapshot_undeletable() {
        let snapshots = parse_diskutil_snapshots(DISKUTIL_GOLDEN, "/");
        assert_eq!(snapshots.len(), 2);
        assert_eq!(
            snapshots[0].name,
            "com.apple.os.update-5EAEB3CC027918533FF72C50AB959F1FB19B7F17D4D1B9C09329E5C04E193F54"
        );
        assert!(!snapshots[0].deletable);
        assert_eq!(snapshots[0].created_at, None);
        assert_eq!(snapshots[0].id, "C721AE9F-BE5F-461B-B7A6-99EC9C165821");

        assert!(snapshots[1].deletable);
        assert_eq!(snapshots[1].id, "2026-11-23-184512");
        assert_eq!(
            snapshots[1].created_at.as_deref(),
            Some("2026-11-23T18:45:12")
        );
        assert_eq!(snapshots[1].volume, "/");
        assert_eq!(snapshots[1].bytes, None);
    }

    #[test]
    fn diskutil_entries_and_tmutil_names_merge_by_name() {
        let diskutil = parse_diskutil_snapshots(DISKUTIL_GOLDEN, "/");
        let names = parse_tmutil_names(TMUTIL_OUTPUT);
        assert_eq!(names.len(), 3);
        let merged = merge_snapshots(diskutil, &names, "/");
        assert_eq!(merged.len(), 3);
        let tm: Vec<&LocalSnapshotInfo> = merged.iter().filter(|entry| entry.deletable).collect();
        assert_eq!(tm.len(), 2);
        assert_eq!(tm[0].id, "2026-11-23-184512");
        assert_eq!(tm[1].id, "2026-11-24-010203");
    }

    #[test]
    fn tmutil_parser_ignores_headers_and_blank_lines() {
        let names = parse_tmutil_names(
            "Snapshots for disk /:\n\n  com.apple.TimeMachine.2026-11-23-184512.local  \nnot a snapshot\n",
        );
        assert_eq!(
            names,
            ["com.apple.TimeMachine.2026-11-23-184512.local".to_owned()]
        );
    }

    #[test]
    fn snapshot_sizes_only_come_from_reported_numbers() {
        let plist = r#"<plist version="1.0"><dict><key>Snapshots</key><array>
            <dict>
                <key>SnapshotName</key><string>com.apple.TimeMachine.2026-11-23-184512.local</string>
                <key>SnapshotSize</key><integer>1048576</integer>
            </dict>
        </array></dict></plist>"#;
        let snapshots = parse_diskutil_snapshots(plist, "/");
        assert_eq!(snapshots[0].bytes, Some(1_048_576));
        assert_eq!(sum_snapshot_bytes(&snapshots), Some(1_048_576));

        let unreported = snapshot("com.apple.TimeMachine.2026-11-23-184512.local");
        assert_eq!(sum_snapshot_bytes(&[unreported]), None);
    }

    #[test]
    fn extract_tm_date_accepts_only_timestamp_names() {
        assert_eq!(
            extract_tm_date("com.apple.TimeMachine.2026-11-23-184512"),
            Some((
                "2026-11-23-184512".to_owned(),
                Some("2026-11-23T18:45:12".to_owned())
            ))
        );
        assert_eq!(
            extract_tm_date("com.apple.TimeMachine.2026-11-23-184512.local"),
            Some((
                "2026-11-23-184512".to_owned(),
                Some("2026-11-23T18:45:12".to_owned())
            ))
        );
        for rejected in [
            "com.apple.TimeMachine.2026-11-23-1845",
            "com.apple.TimeMachine.2026-11-23-184512.extra",
            "com.apple.TimeMachine.2026-11-23-184512.local/../x",
            "com.apple.TimeMachine.2026-13-23-184512",
            "com.apple.TimeMachine.2026-11-32-184512",
            "com.apple.TimeMachine.2026-11-23-246512",
            "com.apple.os.update-5EAEB3CC",
            "TimeMachine.2026-11-23-184512",
            "",
        ] {
            assert!(extract_tm_date(rejected).is_none(), "{rejected}");
        }
    }

    #[test]
    fn snapshot_ids_reject_injection_and_malformed_dates() {
        assert!(validate_snapshot_id("2026-11-23-184512").is_ok());
        for rejected in [
            "",
            "2026-11-23",
            "2026-11-23-184512.local",
            "2026-11-23-184512 ",
            " 2026-11-23-184512",
            "2026-11-23-184512\n",
            "2026-11-23-184512; rm -rf /",
            "$(rm -rf /)",
            "`rm -rf /`",
            "../../etc/passwd",
            "/dev/null",
            "2026-99-23-184512",
            "2026-11-00-184512",
            "2026-11-23-240000",
            "2026-11-23-186000",
            "2026-11-23-184560",
            "2026-1-23-184512",
            "abcd-ef-gh-ijklmn",
        ] {
            assert!(validate_snapshot_id(rejected).is_err(), "{rejected:?}");
        }
    }

    #[test]
    fn deletions_and_thinning_validate_before_touching_tmutil() {
        assert!(delete_local_snapshot("/", "not-a-date").is_err());
        assert!(delete_local_snapshot("/", "2026-11-23-184512; rm -rf /").is_err());
        assert!(delete_local_snapshot("relative/mount", "2026-11-23-184512").is_err());
        assert!(delete_local_snapshot("/dustbunny/no-such-mount", "2026-11-23-184512").is_err());
        assert!(thin_local_snapshots("/", 0).is_err());
        assert!(thin_local_snapshots("/", 1_099_511_627_777).is_err());
        assert!(thin_local_snapshots("", 1024).is_err());
    }

    #[test]
    fn zfs_rows_parse_real_sizes_and_leave_unknown_ones_empty() {
        let output = "pool/data@snap-1\t1.5G\npool/data@snap-2\t512M\npool/data@snap-3\t-\n";
        let snapshots = parse_zfs_snapshots(output, "/data");
        assert_eq!(snapshots.len(), 3);
        assert_eq!(snapshots[0].bytes, Some(1_610_612_736));
        assert_eq!(snapshots[1].bytes, Some(536_870_912));
        assert_eq!(snapshots[2].bytes, None);
        assert!(!snapshots[0].deletable);
        assert_eq!(snapshots[0].volume, "/data");
        assert_eq!(sum_snapshot_bytes(&snapshots), Some(2_147_483_648));
    }

    #[test]
    fn btrfs_rows_report_read_only_subvolume_paths() {
        let output = "ID 256 gen 30 top level 5 path @\n\
ID 257 gen 31 top level 256 path @/snapshots/home\n";
        let snapshots = parse_btrfs_subvolumes(output, "/mnt/data");
        assert_eq!(snapshots.len(), 2);
        assert_eq!(snapshots[0].id, "256");
        assert_eq!(snapshots[0].name, "@");
        assert_eq!(snapshots[1].name, "@/snapshots/home");
        assert_eq!(snapshots[0].bytes, None);
        assert!(!snapshots[0].deletable);
    }

    #[test]
    fn proc_mounts_lookup_decodes_escaped_mounts() {
        let contents = "/dev/sda1 /mnt/data btrfs rw,relatime 0 0\n\
/dev/sdb1 /Volumes/My\\040Disk zfs rw 0 0\n";
        assert_eq!(
            fs_type_from_mounts(contents, "/mnt/data").as_deref(),
            Some("btrfs")
        );
        assert_eq!(
            fs_type_from_mounts(contents, "/Volumes/My Disk").as_deref(),
            Some("zfs")
        );
        assert_eq!(fs_type_from_mounts(contents, "/not-mounted"), None);
    }

    #[test]
    fn vssadmin_parser_reads_used_shadow_storage() {
        let output = "vssadmin 1.1 - Volume Shadow Copy Service administrative tool\n\n\
   Used Shadow Copy Storage space: 1.50 GB (5%)\n\
   Allocated Shadow Copy Storage space: 9.00 GB (30%)\n\
   Maximum Shadow Copy Storage space: 30.0 GB (10%)\n";
        assert_eq!(
            parse_vssadmin_used_shadow_storage(output),
            Some(1_610_612_736)
        );
    }

    #[test]
    fn vssadmin_parser_returns_none_when_denied_or_unparsed() {
        assert_eq!(
            parse_vssadmin_used_shadow_storage(
                "Error: Access denied. You need elevated permissions to run this command."
            ),
            None
        );
        assert_eq!(parse_vssadmin_used_shadow_storage(""), None);
        assert_eq!(
            parse_vssadmin_used_shadow_storage("   Used Shadow Copy Storage space: \n"),
            None
        );
    }

    #[test]
    fn wmi_shadow_storage_json_handles_single_object_and_array() {
        assert_eq!(
            parse_wmi_shadow_storage_json(
                r#"{"UsedSpace":1073741824,"AllocatedSpace":2147483648}"#
            ),
            Some(1_073_741_824)
        );
        assert_eq!(
            parse_wmi_shadow_storage_json(
                r#"[{"UsedSpace":500,"AllocatedSpace":1000},{"AllocatedSpace":250}]"#
            ),
            Some(750)
        );
        assert_eq!(parse_wmi_shadow_storage_json(""), None);
        assert_eq!(parse_wmi_shadow_storage_json("null"), None);
    }

    #[test]
    fn space_details_default_to_empty() {
        let details = VolumeSpaceDetails::default();
        assert_eq!(details.purgeable_bytes, None);
        assert_eq!(details.snapshots_bytes, None);
        assert!(details.snapshots.is_empty());
    }
}
