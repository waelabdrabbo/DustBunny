//! Platform-specific file metadata.
//!
//! Everything that needs OS details lives here so the rest of the scanner is
//! portable. Linux/macOS use `stat`-style metadata; Windows currently falls
//! back to logical sizes and reports hardlink identities when available.

use std::fs::{FileType, Metadata};
use std::path::Path;

pub const FLAG_HIDDEN: u16 = 1 << 0;
pub const FLAG_DENIED: u16 = 1 << 1;
pub const FLAG_ERROR: u16 = 1 << 2;
pub const FLAG_PARTIAL: u16 = 1 << 3;
pub const FLAG_SYMLINK: u16 = 1 << 4;
pub const FLAG_HARDLINK_DUP: u16 = 1 << 5;
pub const FLAG_PLACEHOLDER: u16 = 1 << 6;
pub const FLAG_MOUNT_SKIPPED: u16 = 1 << 7;
pub const FLAG_SPECIAL: u16 = 1 << 8;
pub const FLAG_SCAN_ROOT: u16 = 1 << 9;
/// A folder whose listing withheld entries from the tree (hidden, excluded,
/// mount-skipped, or unreadable), so a childless node is not proof it is empty.
pub const FLAG_EXCLUDED: u16 = 1 << 10;
pub const FLAG_COW_CLONE: u16 = 1 << 11;

/// Physical extent location for copy-on-write clone / reflink accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalExtent {
    pub physical_offset: u64,
    pub length: u64,
    pub shared: bool,
}

/// A file's identity on its volume, used to deduplicate hard links and
/// followed symlink targets without opening every file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    pub device: u64,
    pub inode: u64,
}

/// A link count the listing does not report. The entry's identity still tells
/// its links apart from other files.
pub const NLINK_UNKNOWN: u64 = 0;

/// A file-kind classification that is stable across platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

pub fn entry_kind(file_type: FileType) -> EntryKind {
    if file_type.is_symlink() {
        return EntryKind::Symlink;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if file_type.is_symlink_dir() || file_type.is_symlink_file() {
            return EntryKind::Symlink;
        }
    }
    if file_type.is_dir() {
        EntryKind::Directory
    } else if file_type.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

const WIN_ATTR_DIRECTORY: u32 = 0x0010;
const WIN_ATTR_OFFLINE: u32 = 0x1000;
const WIN_ATTR_REPARSE_POINT: u32 = 0x0400;
const WIN_ATTR_UNPINNED: u32 = 0x0010_0000;
const WIN_ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
const WIN_ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

pub fn is_windows_reparse_dir(attrs: u32) -> bool {
    attrs & WIN_ATTR_REPARSE_POINT != 0 && attrs & WIN_ATTR_DIRECTORY != 0
}

pub fn is_windows_cloud_placeholder(attrs: u32) -> bool {
    attrs & (WIN_ATTR_RECALL_ON_DATA_ACCESS | WIN_ATTR_RECALL_ON_OPEN | WIN_ATTR_OFFLINE) != 0
        || (attrs & WIN_ATTR_REPARSE_POINT != 0 && attrs & WIN_ATTR_UNPINNED != 0)
}

pub fn entry_kind_from_metadata(metadata: &Metadata) -> EntryKind {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if is_windows_reparse_dir(metadata.file_attributes()) {
            return EntryKind::Symlink;
        }
    }
    entry_kind(metadata.file_type())
}

/// Logical and allocated bytes, plus the platform identity.
#[derive(Debug, Clone, Copy, Default)]
pub struct SizedMeta {
    pub size: u64,
    pub allocated: u64,
    pub identity: Option<FileIdentity>,
    pub nlink: u64,
    pub flags: u16,
}

#[cfg(unix)]
pub fn sized_meta(metadata: &Metadata, _path: &Path) -> SizedMeta {
    use std::os::unix::fs::MetadataExt;

    let blocks = metadata.blocks().saturating_mul(512);
    let nlink = metadata.nlink();
    SizedMeta {
        size: metadata.size(),
        allocated: blocks,
        identity: Some(FileIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        }),
        nlink,
        flags: 0,
    }
}

#[cfg(windows)]
pub(crate) fn windows_file_accounting(
    path: &Path,
    logical: u64,
) -> (u64, u64, Option<FileIdentity>) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_STANDARD_INFO, FileStandardInfo, GetCompressedFileSizeW, GetFileInformationByHandle,
        GetFileInformationByHandleEx, INVALID_FILE_SIZE, OPEN_EXISTING,
    };

    if path.as_os_str().is_empty() {
        return (logical, 1, None);
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    let mut allocated = logical;
    let mut nlink = 1u64;
    let mut identity = None;
    if handle != INVALID_HANDLE_VALUE {
        let mut std_info: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileStandardInfo,
                (&raw mut std_info).cast(),
                std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
            )
        };
        if ok != 0 {
            if std_info.AllocationSize >= 0 {
                allocated = std_info.AllocationSize as u64;
            }
            nlink = u64::from(std_info.NumberOfLinks).max(1);
        }
        let mut bhfi: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &raw mut bhfi) } != 0 {
            nlink = u64::from(bhfi.nNumberOfLinks).max(nlink);
            let inode = ((u64::from(bhfi.nFileIndexHigh)) << 32) | u64::from(bhfi.nFileIndexLow);
            identity = Some(FileIdentity {
                device: u64::from(bhfi.dwVolumeSerialNumber),
                inode,
            });
        }
        unsafe {
            CloseHandle(handle);
        }
    } else {
        let mut high = 0u32;
        let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &raw mut high) };
        if low != INVALID_FILE_SIZE || std::io::Error::last_os_error().raw_os_error() == Some(0) {
            allocated = ((u64::from(high)) << 32) | u64::from(low);
        }
    }
    (allocated, nlink, identity)
}

#[cfg(windows)]
pub fn sized_meta(metadata: &Metadata, path: &Path) -> SizedMeta {
    use std::os::windows::fs::MetadataExt;

    let size = metadata.file_size();
    let (allocated, nlink, identity) = if is_windows_cloud_placeholder(metadata.file_attributes()) {
        (0, 1, None)
    } else {
        windows_file_accounting(path, size)
    };
    SizedMeta {
        size,
        allocated,
        identity,
        nlink,
        flags: 0,
    }
}

/// What the scanner needs from one directory entry, whichever call produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryMeta {
    pub kind: EntryKind,
    pub size: u64,
    pub allocated: u64,
    pub nlink: u64,
    pub identity: Option<FileIdentity>,
    pub device: u64,
    pub flags: u16,
    pub placeholder: bool,
    pub mtime: i64,
    /// Whether the file may share blocks with another (an APFS clone), when
    /// the listing reports it; `None` means unknown.
    pub may_share_blocks: Option<bool>,
    /// The APFS clone ID: clones that still share every block report the same
    /// ID. Only listings that report `may_share_blocks` fill it.
    pub clone_id: Option<u64>,
}

impl EntryMeta {
    pub fn from_metadata(name: &[u8], metadata: &Metadata) -> Self {
        Self::from_metadata_at(name, Path::new(""), metadata)
    }

    pub fn from_metadata_at(name: &[u8], path: &Path, metadata: &Metadata) -> Self {
        let kind = entry_kind_from_metadata(metadata);
        let sized = sized_meta(metadata, path);
        let directory = kind == EntryKind::Directory;
        Self {
            kind,
            size: if directory { 0 } else { sized.size },
            allocated: if directory { 0 } else { sized.allocated },
            nlink: if directory { 1 } else { sized.nlink },
            identity: if directory { None } else { sized.identity },
            device: device_id(metadata),
            flags: hidden_flag(name, metadata),
            placeholder: kind == EntryKind::File && is_cloud_placeholder(metadata),
            mtime: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0),
            may_share_blocks: None,
            clone_id: None,
        }
    }
}

pub fn hidden_flag_for_name(name: &[u8]) -> u16 {
    if name.first() == Some(&b'.') {
        FLAG_HIDDEN
    } else {
        0
    }
}

pub fn hidden_flag(name: &[u8], metadata: &Metadata) -> u16 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x2 != 0 {
            return FLAG_HIDDEN;
        }
    }
    #[cfg(not(windows))]
    let _ = metadata;
    hidden_flag_for_name(name)
}

/// The macOS flag for a file whose contents live only in the cloud.
#[cfg(target_os = "macos")]
pub const SF_DATALESS: u32 = 0x4000_0000;

#[cfg(target_os = "macos")]
pub fn is_cloud_placeholder(metadata: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    metadata.st_flags() & SF_DATALESS != 0
}

#[cfg(windows)]
pub fn is_cloud_placeholder(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    is_windows_cloud_placeholder(metadata.file_attributes())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn is_cloud_placeholder(_metadata: &Metadata) -> bool {
    false
}

/// Capacity and allocation of the filesystem mounted at a path.
#[derive(Debug, Clone, Copy, Default)]
pub struct MountUsage {
    pub total_bytes: u64,
    pub used_bytes: u64,
}

/// Capacity and used bytes of the filesystem mounted at `path`.
#[cfg(unix)]
pub fn mount_usage(path: &Path) -> Option<MountUsage> {
    use std::os::unix::ffi::OsStrExt;
    let raw = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `raw` is a NUL-terminated path and the kernel fills the buffer.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(raw.as_ptr(), &mut fs) } != 0 {
        return None;
    }
    let block = fs.f_bsize as u64;
    let total = (fs.f_blocks as u64).saturating_mul(block);
    let free = (fs.f_bavail as u64).saturating_mul(block);
    #[cfg(target_os = "macos")]
    let used = volume_used(&raw).unwrap_or_else(|| total.saturating_sub(free));
    #[cfg(not(target_os = "macos"))]
    let used = total.saturating_sub(free);
    Some(MountUsage {
        total_bytes: total,
        used_bytes: used,
    })
}

#[cfg(windows)]
pub fn mount_usage(path: &Path) -> Option<MountUsage> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_available = 0u64;
    let mut total_bytes = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut free_available,
            &raw mut total_bytes,
            &raw mut total_free,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(MountUsage {
        total_bytes,
        used_bytes: total_bytes.saturating_sub(total_free),
    })
}

/// Bytes one APFS volume has allocated.
///
/// `statfs` answers with the container's figures for every volume in it, so the
/// per-volume number comes from `ATTR_VOL_SPACEUSED` instead.
#[cfg(target_os = "macos")]
fn volume_used(path: &std::ffi::CStr) -> Option<u64> {
    const ATTR_BIT_MAP_COUNT: u16 = 5;
    const ATTR_VOL_INFO: libc::attrgroup_t = 0x8000_0000;
    const ATTR_VOL_SPACEUSED: libc::attrgroup_t = 0x0080_0000;

    let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
    list.bitmapcount = ATTR_BIT_MAP_COUNT;
    list.volattr = ATTR_VOL_INFO | ATTR_VOL_SPACEUSED;
    let mut buffer = [0u8; 32];
    // SAFETY: the buffer length is passed to the kernel, which writes no more.
    let result = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            (&raw mut list).cast(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            0,
        )
    };
    if result != 0 {
        return None;
    }
    let length = u32::from_ne_bytes(buffer[0..4].try_into().ok()?);
    if length < 12 {
        return None;
    }
    Some(u64::from_ne_bytes(buffer[4..12].try_into().ok()?))
}

/// Device identity for mount-boundary detection. Returns 0 when unavailable.
#[cfg(unix)]
pub fn device_id(metadata: &Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    metadata.dev()
}

#[cfg(windows)]
pub fn device_id(_metadata: &Metadata) -> u64 {
    0
}

/// Whether an entry on `device` sits on a different filesystem than the root.
pub fn crosses_device(root_device: u64, device: u64) -> bool {
    cfg!(unix) && root_device != 0 && device != root_device
}

/// Whether a mount/device should be treated as a separate filesystem.
pub fn crosses_filesystem(root_device: u64, metadata: &Metadata) -> bool {
    #[cfg(unix)]
    {
        root_device != 0 && device_id(metadata) != root_device
    }
    #[cfg(windows)]
    {
        let _ = (root_device, metadata);
        false
    }
}

/// Query the first physical extent of a regular file for APFS clone / Btrfs & XFS
/// reflink deduplication. Returns `None` on filesystems or platforms without
/// physical extent reporting.
#[cfg(target_os = "macos")]
pub fn file_physical_extent(path: &Path, logical_size: u64) -> Option<PhysicalExtent> {
    use std::os::unix::ffi::OsStrExt;

    #[repr(C, packed(4))]
    struct Log2Phys {
        l2p_flags: u32,
        l2p_contigbytes: libc::off_t,
        l2p_devoffset: libc::off_t,
    }

    const F_LOG2PHYS_EXT: libc::c_int = 65;

    let raw = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe {
        libc::open(
            raw.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return None;
    }
    let mut info = Log2Phys {
        l2p_flags: 0,
        l2p_contigbytes: i64::try_from(logical_size).unwrap_or(i64::MAX),
        l2p_devoffset: 0,
    };
    let rc = unsafe { libc::fcntl(fd, F_LOG2PHYS_EXT, &raw mut info) };
    unsafe {
        libc::close(fd);
    }
    if rc != 0 || info.l2p_devoffset <= 0 {
        return None;
    }
    let length = u64::try_from(info.l2p_contigbytes).unwrap_or(0);
    if length == 0 {
        return None;
    }
    Some(PhysicalExtent {
        physical_offset: info.l2p_devoffset as u64,
        length,
        shared: false,
    })
}

#[cfg(target_os = "linux")]
pub fn file_physical_extent(path: &Path, logical_size: u64) -> Option<PhysicalExtent> {
    use std::os::unix::ffi::OsStrExt;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FiemapExtent {
        fe_logical: u64,
        fe_physical: u64,
        fe_length: u64,
        fe_reserved64: [u64; 2],
        fe_flags: u32,
        fe_reserved: [u32; 3],
    }

    #[repr(C)]
    struct FiemapSingle {
        fm_start: u64,
        fm_length: u64,
        fm_flags: u32,
        fm_mapped_extents: u32,
        fm_extent_count: u32,
        fm_reserved: u32,
        extent: FiemapExtent,
    }

    const FS_IOC_FIEMAP: libc::c_ulong = 0xC020_660B;
    const FIEMAP_EXTENT_SHARED: u32 = 0x0000_2000;

    let raw = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe {
        libc::open(
            raw.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return None;
    }
    let mut query = FiemapSingle {
        fm_start: 0,
        fm_length: logical_size.max(1),
        fm_flags: 0,
        fm_mapped_extents: 0,
        fm_extent_count: 1,
        fm_reserved: 0,
        extent: FiemapExtent::default(),
    };
    let rc = unsafe { libc::ioctl(fd, FS_IOC_FIEMAP as _, &raw mut query) };
    unsafe {
        libc::close(fd);
    }
    if rc != 0 || query.fm_mapped_extents == 0 || query.extent.fe_physical == 0 {
        return None;
    }
    Some(PhysicalExtent {
        physical_offset: query.extent.fe_physical,
        length: query.extent.fe_length,
        shared: query.extent.fe_flags & FIEMAP_EXTENT_SHARED != 0,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn file_physical_extent(_path: &Path, _logical_size: u64) -> Option<PhysicalExtent> {
    None
}

/// Run the calling thread, and the threads it starts, at background-utility
/// priority, so unattended work yields to whatever the user is doing.
pub fn lower_thread_priority() {
    #[cfg(target_os = "macos")]
    // SAFETY: only changes the calling thread's own scheduling class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
    #[cfg(target_os = "linux")]
    // SAFETY: only raises the calling thread's own nice value.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn classifies_files() {
        let dir = tempdir();
        let file = dir.join("a.txt");
        fs::write(&file, b"hello").unwrap();
        let meta = fs::symlink_metadata(&file).unwrap();
        let sized = sized_meta(&meta, &file);
        assert_eq!(sized.size, 5);
        assert_eq!(entry_kind(meta.file_type()), EntryKind::File);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn detects_apfs_clone_shared_physical_extent() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempdir().join(format!(
            "cow-extent-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("orig.bin");
        let clone = dir.join("clone.bin");
        let separate = dir.join("separate.bin");
        let payload = vec![0xA5u8; 65_536];
        fs::write(&src, &payload).unwrap();
        fs::write(&separate, &payload).unwrap();

        let src_c = std::ffi::CString::new(src.as_os_str().as_bytes()).unwrap();
        let clone_c = std::ffi::CString::new(clone.as_os_str().as_bytes()).unwrap();
        let cloned = unsafe { libc::clonefile(src_c.as_ptr(), clone_c.as_ptr(), 0) } == 0;
        if cloned {
            let ext_src = file_physical_extent(&src, payload.len() as u64);
            let ext_clone = file_physical_extent(&clone, payload.len() as u64);
            let ext_sep = file_physical_extent(&separate, payload.len() as u64);
            assert!(ext_src.is_some());
            assert_eq!(ext_src, ext_clone);
            assert_ne!(ext_src, ext_sep);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_windows_placeholder_and_reparse_attributes() {
        assert!(is_windows_cloud_placeholder(WIN_ATTR_RECALL_ON_DATA_ACCESS));
        assert!(is_windows_cloud_placeholder(WIN_ATTR_RECALL_ON_OPEN));
        assert!(is_windows_cloud_placeholder(WIN_ATTR_OFFLINE));
        assert!(is_windows_cloud_placeholder(
            WIN_ATTR_REPARSE_POINT | WIN_ATTR_UNPINNED
        ));
        assert!(!is_windows_cloud_placeholder(0x0020));
        assert!(is_windows_reparse_dir(
            WIN_ATTR_REPARSE_POINT | WIN_ATTR_DIRECTORY
        ));
        assert!(!is_windows_reparse_dir(WIN_ATTR_DIRECTORY));
    }

    fn tempdir() -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("dustbunny-test-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }
}
