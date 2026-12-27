//! Volume discovery and mount relationships.

use crate::paths::{OsBytes, path_key};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use sysinfo::{Disk, DiskKind, DiskRefreshKind, Disks};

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
    pub read_only: bool,
    pub kind: String,
    pub is_home: bool,
    /// The physical disk the volume lives on. Empty when the platform cannot
    /// tell, or when the volume is not backed by a local disk.
    #[serde(default)]
    pub disk_id: String,
    /// The disk's media or model name, when the platform reports one.
    #[serde(default)]
    pub disk_name: String,
    /// The platform's disk number, for systems that name disks by number.
    #[serde(default)]
    pub disk_index: Option<u32>,
    /// Capacity the platform reports it can reclaim on demand. `None` when the
    /// platform does not report it or reports none.
    #[serde(default)]
    pub purgeable_bytes: Option<u64>,
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
#[derive(Clone, Debug)]
struct DiskIdentity {
    id: String,
    name: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    index: Option<u32>,
}

/// A volume that appeared on or left the system between two listings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeChange {
    pub id: String,
    pub name: String,
    pub mount: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeChanges {
    pub added: Vec<VolumeChange>,
    pub removed: Vec<VolumeChange>,
}

impl VolumeChanges {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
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

/// A well-known folder the home screen can scan without a folder picker.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommonDir {
    pub kind: String,
    pub path: String,
}

/// Well-known folders that exist on this machine.
///
/// A folder the platform reports but that is absent from disk is dropped: a
/// one-click scan target that fails on click is worse than no target at all.
pub fn common_dirs() -> Vec<CommonDir> {
    let Some(dirs) = directories::UserDirs::new() else {
        return Vec::new();
    };
    keep_existing([
        ("downloads", dirs.download_dir().map(Path::to_path_buf)),
        ("desktop", dirs.desktop_dir().map(Path::to_path_buf)),
        ("documents", dirs.document_dir().map(Path::to_path_buf)),
    ])
}

fn keep_existing(candidates: [(&str, Option<PathBuf>); 3]) -> Vec<CommonDir> {
    candidates
        .into_iter()
        .filter_map(|(kind, path)| {
            let path = path.filter(|path| path.is_dir())?;
            Some(CommonDir {
                kind: kind.to_owned(),
                path: path.display().to_string(),
            })
        })
        .collect()
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    list_volumes_measuring(true)
}

/// The volume list with capacity only: no purgeable-space query, for callers
/// that read free space on a timer.
pub fn list_volume_capacity() -> Vec<VolumeInfo> {
    list_volumes_measuring(false)
}

fn list_volumes_measuring(purgeable: bool) -> Vec<VolumeInfo> {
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
            let purgeable_bytes = if purgeable {
                volume_purgeable_bytes(disk.mount_point(), network)
            } else {
                None
            };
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
                read_only: is_read_only_mount(disk.mount_point()),
                kind: match disk.kind() {
                    DiskKind::HDD => "hdd",
                    DiskKind::SSD => "ssd",
                    _ => "unknown",
                }
                .to_owned(),
                is_home: home_key
                    .as_ref()
                    .is_some_and(|key| is_within(&mount_key, key)),
                disk_id: String::new(),
                disk_name: String::new(),
                disk_index: None,
                purgeable_bytes,
            }
        })
        .collect();
    volumes.sort_by(|a, b| a.mount.cmp(&b.mount));
    volumes.dedup_by(|a, b| a.mount == b.mount);
    volumes
}

#[cfg(target_os = "macos")]
fn volume_purgeable_bytes(mount: &Path, network: bool) -> Option<u64> {
    if network {
        return None;
    }
    crate::storage_hidden::purgeable_bytes(&mount.display().to_string())
}

#[cfg(not(target_os = "macos"))]
fn volume_purgeable_bytes(_mount: &Path, _network: bool) -> Option<u64> {
    None
}

/// The mounted volumes with the physical disk each one belongs to.
///
/// Grouping asks the platform (`diskutil` on macOS), so scans keep using the
/// cheap [`list_volumes`].
pub fn list_volumes_with_disks() -> Vec<VolumeInfo> {
    let mut volumes = list_volumes();
    disk_identity::assign(&mut volumes);
    volumes
}

/// Forget the per-disk identities, so a mount event re-reads them.
pub fn invalidate_disk_identity_cache() {
    #[cfg(target_os = "macos")]
    disk_identity::invalidate();
}

/// Mounts that appeared or disappeared between two listings.
///
/// Identity is the mount path, so a volume whose usage moved is not a change
/// and a re-listed mount keeps its id.
pub fn volume_changes(previous: &[VolumeInfo], current: &[VolumeInfo]) -> VolumeChanges {
    let mount_keys = |volumes: &[VolumeInfo]| -> HashSet<Vec<u8>> {
        volumes
            .iter()
            .map(|volume| path_key(Path::new(&volume.mount)))
            .collect()
    };
    let previous_keys = mount_keys(previous);
    let current_keys = mount_keys(current);
    let change = |volume: &VolumeInfo| VolumeChange {
        id: volume.id.clone(),
        name: volume.name.clone(),
        mount: volume.mount.clone(),
    };
    let keyed = |volumes: &[VolumeInfo]| -> Vec<(Vec<u8>, VolumeChange)> {
        volumes
            .iter()
            .map(|volume| (path_key(Path::new(&volume.mount)), change(volume)))
            .collect()
    };
    let added = keyed(current)
        .into_iter()
        .filter(|(key, _)| !previous_keys.contains(key))
        .map(|(_, change)| change)
        .collect();
    let removed = keyed(previous)
        .into_iter()
        .filter(|(key, _)| !current_keys.contains(key))
        .map(|(_, change)| change)
        .collect();
    VolumeChanges { added, removed }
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

/// The disk behind the home folder, without its capacity.
pub(crate) fn home_disk() -> Option<Disk> {
    let home = path_key(&home_dir()?);
    let disks = Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing());
    Vec::from(disks)
        .into_iter()
        .filter(|disk| {
            let mount = path_key(disk.mount_point());
            mount == home || is_within(&mount, &home)
        })
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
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

/// Whether the filesystem holding `path` is mounted read-only.
pub fn is_read_only_mount(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        if cfg!(target_os = "macos") && path == Path::new("/") {
            return false;
        }
        let Ok(raw) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        let mut stats = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
        if unsafe { libc::statvfs(raw.as_ptr(), stats.as_mut_ptr()) } != 0 {
            return false;
        }
        unsafe { stats.assume_init() }.f_flag & libc::ST_RDONLY != 0
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
        use windows_sys::Win32::System::SystemServices::FILE_READ_ONLY_VOLUME;

        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut volume = [0u16; 261];
        let mut name = [0u16; 64];
        let mut file_system = [0u16; 64];
        let mut flags = 0u32;
        unsafe {
            if GetVolumePathNameW(path.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) == 0 {
                return false;
            }
            if GetVolumeInformationW(
                volume.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut flags,
                file_system.as_mut_ptr(),
                file_system.len() as u32,
            ) == 0
            {
                return false;
            }
        }
        flags & FILE_READ_ONLY_VOLUME != 0
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        false
    }
}

/// Recompute the read-only mount flag on roots that still exist, leaving
/// unmounted media as recorded.
pub fn stamp_read_only_mounts(roots: &mut [crate::coverage::RootCoverage]) {
    for root in roots {
        let path = Path::new(&root.display_path);
        if path.exists() {
            root.read_only_mount = is_read_only_mount(path);
        }
    }
}

pub fn stamp_read_only_mounts_cached(
    roots: &mut [crate::coverage::RootCoverage],
    cache: &mut std::collections::HashMap<String, Option<bool>>,
) {
    for root in roots {
        let cached = if let Some(entry) = cache.get(&root.display_path) {
            *entry
        } else {
            let path = Path::new(&root.display_path);
            let value = if path.exists() {
                Some(is_read_only_mount(path))
            } else {
                None
            };
            cache.insert(root.display_path.clone(), value);
            value
        };
        if let Some(read_only) = cached {
            root.read_only_mount = read_only;
        }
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

#[cfg(target_os = "macos")]
pub(crate) mod disk_identity {
    use super::{DiskIdentity, VolumeInfo};
    use plist::Value;
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    /// `diskutil list` costs about 30 ms and `diskutil info` about 100 ms per
    /// physical disk; both answers only change on a mount event.
    struct Disks {
        /// A volume, snapshot, or partition device and the physical disk that
        /// carries it: `disk3s1s1` and `disk3s5` both belong to `disk0`.
        whole: HashMap<String, String>,
        identities: HashMap<String, Option<DiskIdentity>>,
    }

    static DISKS: Mutex<Option<Disks>> = Mutex::new(None);
    /// Bumped by every invalidation, so an answer computed across a mount
    /// change is not stored over the newer state.
    static GENERATION: AtomicU64 = AtomicU64::new(0);

    /// How long one `diskutil` call may take; a stuck disk gives up its
    /// identity instead of stalling every volume listing.
    const DISKUTIL_TIMEOUT: Duration = Duration::from_secs(10);

    pub(super) fn invalidate() {
        let mut disks = DISKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        GENERATION.fetch_add(1, Ordering::AcqRel);
        *disks = None;
    }

    /// Fill each local volume's physical disk. `diskutil` runs with no lock
    /// held; the cache is read before and updated after.
    pub(super) fn assign(volumes: &mut [VolumeInfo]) {
        let (generation, cached_whole, mut identities) = {
            let disks = DISKS
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                GENERATION.load(Ordering::Acquire),
                disks.as_ref().map(|disks| disks.whole.clone()),
                disks
                    .as_ref()
                    .map(|disks| disks.identities.clone())
                    .unwrap_or_default(),
            )
        };
        let listed = cached_whole.is_none();
        let whole = cached_whole.unwrap_or_else(list_whole_disks);

        let mut targets: Vec<(usize, String)> = Vec::new();
        for (index, volume) in volumes.iter().enumerate() {
            if volume.network {
                continue;
            }
            let Some(device) = mount_device(&volume.mount) else {
                continue;
            };
            let Some(name) = device.strip_prefix("/dev/") else {
                continue;
            };
            let Some(disk) = whole
                .get(name)
                .cloned()
                .or_else(|| whole_disk_identifier(name))
            else {
                continue;
            };
            targets.push((index, disk));
        }

        let mut missing: Vec<String> = Vec::new();
        for (_, disk) in &targets {
            if !identities.contains_key(disk) && !missing.contains(disk) {
                missing.push(disk.clone());
            }
        }
        let identified: Vec<(String, Option<DiskIdentity>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missing
                .iter()
                .map(|disk| (disk.clone(), scope.spawn(move || identify(disk))))
                .collect();
            handles
                .into_iter()
                .map(|(disk, handle)| (disk, handle.join().unwrap_or(None)))
                .collect()
        });

        if listed || !identified.is_empty() {
            let mut disks = DISKS
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if GENERATION.load(Ordering::Acquire) == generation {
                let slot = disks.get_or_insert_with(|| Disks {
                    whole: whole.clone(),
                    identities: HashMap::new(),
                });
                for (disk, identity) in &identified {
                    slot.identities.insert(disk.clone(), identity.clone());
                }
            }
        }
        identities.extend(identified);

        for (index, disk) in targets {
            let Some(Some(identity)) = identities.get(&disk) else {
                continue;
            };
            volumes[index].disk_id.clone_from(&identity.id);
            volumes[index].disk_name.clone_from(&identity.name);
            volumes[index].disk_index = identity.index;
        }
    }

    /// Run `diskutil` with `args`, giving up after [`DISKUTIL_TIMEOUT`].
    fn diskutil(args: &[&str]) -> Option<Value> {
        use crate::runtimes::runner::{SystemTimedRunner, TimedRunner};
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let output = SystemTimedRunner
            .run(Path::new("/usr/sbin/diskutil"), &args, DISKUTIL_TIMEOUT)
            .ok()
            .filter(|output| output.success)?;
        plist::from_bytes::<Value>(output.stdout.as_bytes()).ok()
    }

    /// The platform's device tree: every volume, snapshot, and partition with
    /// the physical disk it lives on.
    fn list_whole_disks() -> HashMap<String, String> {
        diskutil(&["list", "-plist"])
            .map(|root| parse_whole_disks(&root))
            .unwrap_or_default()
    }

    fn parse_whole_disks(root: &Value) -> HashMap<String, String> {
        let mut whole = HashMap::new();
        let Some(entries) = field(root, "AllDisksAndPartitions").and_then(Value::as_array) else {
            return whole;
        };
        for entry in entries {
            let Some(device) = field(entry, "DeviceIdentifier").and_then(Value::as_string) else {
                continue;
            };
            if let Some(stores) = field(entry, "APFSPhysicalStores").and_then(Value::as_array) {
                let physical = stores
                    .iter()
                    .filter_map(|store| field(store, "DeviceIdentifier").and_then(Value::as_string))
                    .find_map(whole_disk_identifier);
                let Some(physical) = physical else {
                    continue;
                };
                whole.insert(device.to_owned(), physical.clone());
                for volume in field(entry, "APFSVolumes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(volume_device) =
                        field(volume, "DeviceIdentifier").and_then(Value::as_string)
                    {
                        whole.insert(volume_device.to_owned(), physical.clone());
                    }
                    for snapshot in field(volume, "MountedSnapshots")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if let Some(bsd) = field(snapshot, "SnapshotBSD").and_then(Value::as_string)
                        {
                            whole.insert(bsd.to_owned(), physical.clone());
                        }
                    }
                }
                continue;
            }
            let physical = whole_disk_identifier(device).unwrap_or_else(|| device.to_owned());
            whole.insert(device.to_owned(), physical.clone());
            for partition in field(entry, "Partitions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(partition_device) =
                    field(partition, "DeviceIdentifier").and_then(Value::as_string)
                {
                    whole.insert(partition_device.to_owned(), physical.clone());
                }
            }
        }
        whole
    }

    fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
        value.as_dictionary()?.get(key)
    }

    /// The device backing the filesystem at `mount`, e.g. `/dev/disk3s1s1`.
    pub(crate) fn mount_device(mount: &str) -> Option<String> {
        let raw = std::ffi::CString::new(mount.as_bytes()).ok()?;
        // SAFETY: `raw` is NUL-terminated and the kernel fills the struct.
        let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(raw.as_ptr(), &mut fs) } != 0 {
            return None;
        }
        let bytes: Vec<u8> = fs
            .f_mntfromname
            .iter()
            .map(|&byte| byte as u8)
            .take_while(|&byte| byte != 0)
            .collect();
        String::from_utf8(bytes).ok()
    }

    fn identify(disk: &str) -> Option<DiskIdentity> {
        let info = disk_info(disk)?;
        let physical = info
            .get("APFSPhysicalStores")
            .and_then(Value::as_array)
            .and_then(|stores| stores.first())
            .and_then(Value::as_dictionary)
            .and_then(|store| store.get("APFSPhysicalStore"))
            .and_then(Value::as_string)
            .and_then(whole_disk_identifier);
        let id = physical.unwrap_or_else(|| disk.to_owned());
        let name = info
            .get("MediaName")
            .and_then(Value::as_string)
            .unwrap_or_default()
            .trim()
            .to_owned();
        Some(DiskIdentity {
            index: id
                .strip_prefix("disk")
                .and_then(|number| number.parse().ok()),
            id,
            name,
        })
    }

    fn disk_info(identifier: &str) -> Option<plist::Dictionary> {
        diskutil(&["info", "-plist", identifier])?.into_dictionary()
    }

    /// The whole disk a device identifier belongs to: `disk3s1s1` → `disk3`.
    pub(crate) fn whole_disk_identifier(identifier: &str) -> Option<String> {
        let rest = identifier.strip_prefix("disk")?;
        let digits: String = rest
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            return None;
        }
        Some(format!("disk{digits}"))
    }

    #[cfg(test)]
    mod tests {
        use super::{Value, parse_whole_disks, whole_disk_identifier};

        fn tree() -> Value {
            plist::from_bytes::<Value>(TREE.as_bytes()).unwrap()
        }

        const TREE: &str = r#"<plist version="1.0"><dict>
            <key>AllDisksAndPartitions</key><array>
              <dict>
                <key>DeviceIdentifier</key><string>disk0</string>
                <key>Partitions</key><array>
                  <dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>
                </array>
              </dict>
              <dict>
                <key>DeviceIdentifier</key><string>disk3</string>
                <key>APFSPhysicalStores</key><array>
                  <dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>
                </array>
                <key>APFSVolumes</key><array>
                  <dict>
                    <key>DeviceIdentifier</key><string>disk3s1</string>
                    <key>MountedSnapshots</key><array>
                      <dict><key>SnapshotBSD</key><string>disk3s1s1</string></dict>
                    </array>
                  </dict>
                  <dict><key>DeviceIdentifier</key><string>disk3s5</string></dict>
                </array>
              </dict>
            </array>
        </dict></plist>"#;

        #[test]
        fn maps_volumes_and_snapshots_to_their_physical_disk() {
            let whole = parse_whole_disks(&tree());
            for device in [
                "disk0",
                "disk0s2",
                "disk3",
                "disk3s1",
                "disk3s1s1",
                "disk3s5",
            ] {
                assert_eq!(
                    whole.get(device).map(String::as_str),
                    Some("disk0"),
                    "{device}"
                );
            }
        }

        #[test]
        fn groups_apfs_volumes_by_their_container() {
            assert_eq!(whole_disk_identifier("disk3s1s1").as_deref(), Some("disk3"));
            assert_eq!(whole_disk_identifier("disk0s2").as_deref(), Some("disk0"));
            assert_eq!(whole_disk_identifier("disk4").as_deref(), Some("disk4"));
        }

        #[test]
        fn ignores_non_disk_devices() {
            assert_eq!(whole_disk_identifier("devfs"), None);
            assert_eq!(whole_disk_identifier("disk"), None);
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod disk_identity {
    use super::{DiskIdentity, VolumeInfo};
    use std::collections::HashMap;
    use std::path::Path;

    pub(super) fn assign(volumes: &mut [VolumeInfo]) {
        let sources = mount_sources();
        let mut cache: HashMap<String, DiskIdentity> = HashMap::new();
        for volume in volumes.iter_mut().filter(|volume| !volume.network) {
            let Some(source) = sources.get(volume.mount.as_str()) else {
                continue;
            };
            let Some(device) = source.strip_prefix("/dev/") else {
                continue;
            };
            let Some(disk) = parent_block_device(device) else {
                continue;
            };
            let identity = cache.entry(disk.clone()).or_insert_with(|| DiskIdentity {
                name: block_model(&disk).unwrap_or_else(|| disk.clone()),
                index: None,
                id: disk.clone(),
            });
            volume.disk_id.clone_from(&identity.id);
            volume.disk_name.clone_from(&identity.name);
        }
    }

    fn mount_sources() -> HashMap<String, String> {
        let mut sources = HashMap::new();
        let Ok(contents) = std::fs::read_to_string("/proc/mounts") else {
            return sources;
        };
        for line in contents.lines() {
            let mut fields = line.split_whitespace();
            let (Some(source), Some(mount)) = (fields.next(), fields.next()) else {
                continue;
            };
            sources.insert(decode_mount_field(mount), decode_mount_field(source));
        }
        sources
    }

    /// `/proc/mounts` escapes spaces and other control characters as octal.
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

    /// The disk that carries `device`, below encryption and logical volumes.
    /// One spread over several disks stands for itself.
    pub(crate) fn physical_disk(device: &str) -> Option<String> {
        let mut disk = parent_block_device(device.strip_prefix("/dev/")?)?;
        while let Some(below) = only_slave(&disk) {
            disk = parent_block_device(&below)?;
        }
        Some(disk)
    }

    fn only_slave(disk: &str) -> Option<String> {
        let slaves = Path::new("/sys/class/block").join(disk).join("slaves");
        let mut slaves = std::fs::read_dir(slaves).ok()?.flatten();
        let first = slaves.next()?;
        slaves
            .next()
            .is_none()
            .then(|| first.file_name().to_string_lossy().into_owned())
    }

    fn parent_block_device(device: &str) -> Option<String> {
        let resolved = std::fs::canonicalize(format!("/dev/{device}")).ok()?;
        let name = resolved.file_name()?.to_string_lossy().into_owned();
        let sys = Path::new("/sys/class/block").join(&name);
        if sys.join("partition").exists() {
            let canonical = std::fs::canonicalize(&sys).ok()?;
            return canonical
                .parent()?
                .file_name()
                .map(|parent| parent.to_string_lossy().into_owned());
        }
        Some(whole_block_name(&name).unwrap_or(name))
    }

    /// Strip a partition suffix when sysfs is unavailable: `sda1` → `sda`,
    /// `nvme0n1p2` → `nvme0n1`.
    fn whole_block_name(name: &str) -> Option<String> {
        if let Some((base, partition)) = name.rsplit_once('p')
            && !partition.is_empty()
            && partition
                .chars()
                .all(|character| character.is_ascii_digit())
            && base.ends_with(|character: char| character.is_ascii_digit())
        {
            return Some(base.to_owned());
        }
        let base = name.trim_end_matches(|character: char| character.is_ascii_digit());
        let partitioned = base.len() < name.len()
            && ["sd", "vd", "hd", "xvd"]
                .iter()
                .any(|prefix| base.starts_with(prefix));
        partitioned.then(|| base.to_owned())
    }

    fn block_model(disk: &str) -> Option<String> {
        let model = std::fs::read_to_string(
            Path::new("/sys/class/block")
                .join(disk)
                .join("device/model"),
        )
        .ok()?;
        let model = model.trim();
        (!model.is_empty()).then(|| model.to_owned())
    }

    #[cfg(test)]
    mod tests {
        use super::{decode_mount_field, whole_block_name};

        #[test]
        fn strips_partition_suffixes() {
            assert_eq!(whole_block_name("sda1").as_deref(), Some("sda"));
            assert_eq!(whole_block_name("nvme0n1p2").as_deref(), Some("nvme0n1"));
            assert_eq!(whole_block_name("mmcblk0p1").as_deref(), Some("mmcblk0"));
            assert_eq!(whole_block_name("xvda3").as_deref(), Some("xvda"));
        }

        #[test]
        fn keeps_whole_devices_whole() {
            assert_eq!(whole_block_name("nvme0n1"), None);
            assert_eq!(whole_block_name("sda"), None);
            assert_eq!(whole_block_name("md0"), None);
            assert_eq!(whole_block_name("dm-0"), None);
        }

        #[test]
        fn decodes_escaped_mount_points() {
            assert_eq!(
                decode_mount_field("/Volumes/My\\040Disk"),
                "/Volumes/My Disk"
            );
            assert_eq!(decode_mount_field("/plain"), "/plain");
            assert_eq!(decode_mount_field("/back\\134slash"), "/back\\slash");
        }
    }
}

#[cfg(windows)]
pub(crate) mod disk_identity {
    use super::VolumeInfo;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetVolumeNameForVolumeMountPointW, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER,
    };

    pub(super) fn assign(volumes: &mut [VolumeInfo]) {
        for volume in volumes.iter_mut().filter(|volume| !volume.network) {
            let Some(number) = disk_number(&volume.mount) else {
                continue;
            };
            volume.disk_id = format!("PhysicalDrive{number}");
            volume.disk_index = Some(number);
        }
    }

    pub(crate) fn disk_number(mount: &str) -> Option<u32> {
        let mount = if mount.ends_with('\\') {
            mount.to_owned()
        } else {
            format!("{mount}\\")
        };
        let mount: Vec<u16> = OsStr::new(&mount).encode_wide().chain([0]).collect();
        let mut path = [0u16; 260];
        let named = unsafe {
            GetVolumeNameForVolumeMountPointW(mount.as_ptr(), path.as_mut_ptr(), path.len() as u32)
        };
        if named == 0 {
            return None;
        }
        // With its last separator the path names the root folder, not the volume.
        let end = path.iter().position(|unit| *unit == 0)?;
        path[end.checked_sub(1)?] = 0;
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut number = STORAGE_DEVICE_NUMBER::default();
        let mut returned = 0;
        let queried = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                std::ptr::null(),
                0,
                (&raw mut number).cast(),
                std::mem::size_of::<STORAGE_DEVICE_NUMBER>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        (queried != 0).then_some(number.DeviceNumber)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod disk_identity {
    use super::VolumeInfo;

    pub(super) fn assign(_volumes: &mut [VolumeInfo]) {}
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
            .map(|mut drive| {
                drive.push("\\");
                PathBuf::from(drive)
            })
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
    crate::paths::canonicalize(path)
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
    fn keeps_only_common_dirs_that_exist() {
        let root =
            std::env::temp_dir().join(format!("dustbunny-common-dirs-{}", std::process::id()));
        let downloads = root.join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();

        let found = keep_existing([
            ("downloads", Some(downloads.clone())),
            ("desktop", Some(root.join("Desktop"))),
            ("documents", None),
        ]);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, "downloads");
        assert_eq!(found[0].path, downloads.display().to_string());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn detects_network_filesystems() {
        assert!(is_network_filesystem("nfs4"));
        assert!(is_network_filesystem("SMB3"));
        assert!(!is_network_filesystem("apfs"));
    }

    fn recorded_root(path: &str) -> crate::coverage::RootCoverage {
        crate::coverage::RootCoverage {
            display_path: path.to_owned(),
            path_b64: String::new(),
            volume_id: None,
            is_volume_root: false,
            source: crate::source::RootSource::Local,
            read_only: false,
            read_only_mount: false,
        }
    }

    #[test]
    fn writable_folders_are_not_read_only_mounts() {
        assert!(!is_read_only_mount(&std::env::temp_dir()));
        assert!(!is_read_only_mount(Path::new(
            "/dustbunny/no-such-volume-check"
        )));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_sealed_system_root_counts_as_writable() {
        assert!(!is_read_only_mount(Path::new("/")));
        assert!(is_read_only_mount(Path::new("/System")));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn stamped_roots_follow_the_current_mount_state() {
        let mut roots = vec![recorded_root("/System"), recorded_root("/tmp")];
        // A record stamped by an earlier reading is corrected, not trusted.
        roots[1].read_only_mount = true;

        stamp_read_only_mounts(&mut roots);

        assert!(roots[0].read_only_mount);
        assert!(!roots[1].read_only_mount);
    }

    #[test]
    fn unmounted_roots_keep_the_recorded_flag() {
        let mut roots = vec![recorded_root("/dustbunny/no-such-volume-check")];
        roots[0].read_only_mount = true;

        stamp_read_only_mounts(&mut roots);

        assert!(roots[0].read_only_mount);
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

    fn volume(name: &str, mount: &str, used_bytes: u64) -> VolumeInfo {
        VolumeInfo {
            id: volume_id(&path_key(Path::new(mount))),
            name: name.to_owned(),
            mount: mount.to_owned(),
            file_system: "apfs".to_owned(),
            total_bytes: 100,
            available_bytes: 100 - used_bytes,
            used_bytes,
            removable: true,
            network: false,
            read_only: false,
            kind: "ssd".to_owned(),
            is_home: false,
            disk_id: String::new(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        }
    }

    #[test]
    fn reports_mounted_and_unmounted_volumes() {
        let internal = volume("Macintosh HD", "/", 40);
        let stick = volume("Stick", "/Volumes/Stick", 10);

        let mounted = volume_changes(
            std::slice::from_ref(&internal),
            &[internal.clone(), stick.clone()],
        );
        assert!(!mounted.is_empty());
        assert_eq!(
            mounted.added,
            vec![VolumeChange {
                id: stick.id.clone(),
                name: "Stick".to_owned(),
                mount: "/Volumes/Stick".to_owned(),
            }]
        );
        assert!(mounted.removed.is_empty());

        let unmounted = volume_changes(
            &[internal.clone(), stick.clone()],
            std::slice::from_ref(&internal),
        );
        assert!(unmounted.added.is_empty());
        assert_eq!(unmounted.removed.len(), 1);
        assert_eq!(unmounted.removed[0].mount, "/Volumes/Stick");
    }

    #[test]
    fn ignores_usage_changes_and_listing_order() {
        let before = [
            volume("Macintosh HD", "/", 40),
            volume("Data", "/Volumes/Data", 20),
        ];
        let after = [
            volume("Data", "/Volumes/Data", 25),
            volume("Macintosh HD", "/", 55),
        ];
        assert!(volume_changes(&before, &after).is_empty());
    }

    #[test]
    fn reports_every_volume_of_a_new_disk() {
        let before = [volume("Macintosh HD", "/", 40)];
        let after = [
            volume("Macintosh HD", "/", 40),
            volume("Photos", "/Volumes/Photos", 20),
            volume("Archive", "/Volumes/Archive", 30),
        ];
        let changes = volume_changes(&before, &after);
        let mounts: Vec<&str> = changes
            .added
            .iter()
            .map(|change| change.mount.as_str())
            .collect();
        assert_eq!(mounts, ["/Volumes/Photos", "/Volumes/Archive"]);
        assert!(!changes.is_empty());
    }
}
