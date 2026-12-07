//! Directory listing through `getattrlistbulk(2)`.
//!
//! One call returns a batch of entries with every attribute the scanner needs,
//! where `readdir` plus `lstat` costs a system call and a path lookup per
//! entry.

use crate::platform::{EntryKind, EntryMeta, FileIdentity, SF_DATALESS, hidden_flag_for_name};
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub const BUFFER_BYTES: usize = 256 * 1024;

const ATTR_CMN_ERROR: libc::attrgroup_t = 0x2000_0000;
const VREG: u32 = 1;
const VDIR: u32 = 2;
const VLNK: u32 = 5;

const COMMON: libc::attrgroup_t = libc::ATTR_CMN_RETURNED_ATTRS
    | ATTR_CMN_ERROR
    | libc::ATTR_CMN_NAME
    | libc::ATTR_CMN_DEVID
    | libc::ATTR_CMN_OBJTYPE
    | libc::ATTR_CMN_MODTIME
    | libc::ATTR_CMN_FLAGS
    | libc::ATTR_CMN_FILEID;
const DIR: libc::attrgroup_t = libc::ATTR_DIR_MOUNTSTATUS;
const FILE: libc::attrgroup_t =
    libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_ALLOCSIZE | libc::ATTR_FILE_DATALENGTH;
const COMMON_EXTENDED: libc::attrgroup_t = libc::ATTR_CMNEXT_CLONEID | libc::ATTR_CMNEXT_EXT_FLAGS;
const EF_MAY_SHARE_BLOCKS: u64 = 0x1;

pub enum BulkItem {
    Entry {
        name: Vec<u8>,
        meta: EntryMeta,
        /// The kernel reports the covered directory for a mount point, so its
        /// metadata has to come from `lstat` instead.
        mount_point: bool,
    },
    Failed {
        name: Vec<u8>,
        error: io::Error,
    },
}

#[derive(Debug)]
pub enum BulkError {
    /// The directory could not be opened.
    Open(io::Error),
    /// The filesystem cannot list in bulk; nothing was reported yet.
    Unsupported,
    /// Listing stopped part way; the entries before it were reported.
    Read(io::Error),
}

/// List `dir`, calling `on_item` for every entry. `on_item` returns `false` to
/// stop early.
pub fn read_dir_bulk(
    dir: &Path,
    buffer: &mut Vec<u8>,
    mut on_item: impl FnMut(BulkItem) -> bool,
) -> Result<(), BulkError> {
    let raw = CString::new(dir.as_os_str().as_bytes())
        .map_err(|_| BulkError::Open(io::Error::from(io::ErrorKind::InvalidInput)))?;
    // SAFETY: `raw` is NUL-terminated; the descriptor is closed by `Fd`.
    let fd = unsafe {
        libc::open(
            raw.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(BulkError::Open(io::Error::last_os_error()));
    }
    let fd = Fd(fd);

    let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
    list.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    list.commonattr = COMMON;
    list.dirattr = DIR;
    list.fileattr = FILE;
    list.forkattr = COMMON_EXTENDED;
    if buffer.len() < BUFFER_BYTES {
        buffer.resize(BUFFER_BYTES, 0);
    }

    let mut reported = false;
    loop {
        // SAFETY: the kernel writes at most `buffer.len()` bytes into `buffer`.
        let count = unsafe {
            libc::getattrlistbulk(
                fd.0,
                (&raw mut list).cast(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                u64::from(libc::FSOPT_ATTR_CMN_EXTENDED),
            )
        };
        if count < 0 {
            let error = io::Error::last_os_error();
            let unsupported = matches!(
                error.raw_os_error(),
                Some(libc::ENOTSUP) | Some(libc::EINVAL)
            );
            return Err(if unsupported && !reported {
                BulkError::Unsupported
            } else {
                BulkError::Read(error)
            });
        }
        if count == 0 {
            return Ok(());
        }
        let mut offset = 0usize;
        for _ in 0..count {
            let Some(record) = buffer.get(offset..) else {
                return Err(BulkError::Read(io::Error::from(io::ErrorKind::InvalidData)));
            };
            let length = read_u32(record, 0) as usize;
            if length == 0 || length > record.len() {
                return Err(BulkError::Read(io::Error::from(io::ErrorKind::InvalidData)));
            }
            reported = true;
            if let Some(item) = parse_record(&record[..length])
                && !on_item(item)
            {
                return Ok(());
            }
            offset += length;
        }
    }
}

struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: the descriptor is owned and closed once.
        unsafe {
            libc::close(self.0);
        }
    }
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .map(|slice| u32::from_ne_bytes(slice.try_into().unwrap_or_default()))
        .unwrap_or(0)
}

fn read_i32(bytes: &[u8], at: usize) -> i32 {
    read_u32(bytes, at) as i32
}

fn read_u64(bytes: &[u8], at: usize) -> u64 {
    bytes
        .get(at..at + 8)
        .map(|slice| u64::from_ne_bytes(slice.try_into().unwrap_or_default()))
        .unwrap_or(0)
}

/// Attributes are packed in bitmap order, and an attribute the kernel did not
/// return takes no space, so every field is read only when its bit is set.
fn parse_record(record: &[u8]) -> Option<BulkItem> {
    let mut at = 4usize;
    let returned_common = read_u32(record, at);
    let returned_dir = read_u32(record, at + 8);
    let returned_file = read_u32(record, at + 12);
    let returned_extended = read_u32(record, at + 16);
    at += std::mem::size_of::<libc::attribute_set_t>();

    let mut error = 0u32;
    if returned_common & ATTR_CMN_ERROR != 0 {
        error = read_u32(record, at);
        at += 4;
    }
    let mut name = Vec::new();
    if returned_common & libc::ATTR_CMN_NAME != 0 {
        let reference = at;
        let data_offset = read_i32(record, at);
        let data_length = read_u32(record, at + 4) as usize;
        at += 8;
        let start = usize::try_from(reference as i64 + data_offset as i64).ok()?;
        let bytes = record.get(start..start + data_length)?;
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        name.extend_from_slice(&bytes[..end]);
    }
    if name.is_empty() {
        return None;
    }
    if error != 0 {
        return Some(BulkItem::Failed {
            name,
            error: io::Error::from_raw_os_error(error as i32),
        });
    }

    let mut device = 0u64;
    if returned_common & libc::ATTR_CMN_DEVID != 0 {
        device = read_i32(record, at) as u64;
        at += 4;
    }
    let mut object_type = 0u32;
    if returned_common & libc::ATTR_CMN_OBJTYPE != 0 {
        object_type = read_u32(record, at);
        at += 4;
    }
    let mut mtime = 0i64;
    if returned_common & libc::ATTR_CMN_MODTIME != 0 {
        mtime = read_u64(record, at) as i64;
        at += std::mem::size_of::<libc::timespec>();
    }
    let mut st_flags = 0u32;
    if returned_common & libc::ATTR_CMN_FLAGS != 0 {
        st_flags = read_u32(record, at);
        at += 4;
    }
    let mut inode = 0u64;
    if returned_common & libc::ATTR_CMN_FILEID != 0 {
        inode = read_u64(record, at);
        at += 8;
    }

    let mut mount_point = false;
    if returned_dir & libc::ATTR_DIR_MOUNTSTATUS != 0 {
        mount_point = read_u32(record, at) & libc::DIR_MNTSTATUS_MNTPOINT != 0;
        at += 4;
    }

    let mut nlink = 1u64;
    let mut allocated = 0u64;
    let mut size = 0u64;
    if returned_file & libc::ATTR_FILE_LINKCOUNT != 0 {
        nlink = u64::from(read_u32(record, at));
        at += 4;
    }
    if returned_file & libc::ATTR_FILE_ALLOCSIZE != 0 {
        allocated = read_u64(record, at);
        at += 8;
    }
    if returned_file & libc::ATTR_FILE_DATALENGTH != 0 {
        size = read_u64(record, at);
        at += 8;
    }
    let mut clone_id = None;
    if returned_extended & libc::ATTR_CMNEXT_CLONEID != 0 {
        clone_id = Some(read_u64(record, at));
        at += 8;
    }
    let mut may_share_blocks = None;
    if returned_extended & libc::ATTR_CMNEXT_EXT_FLAGS != 0 {
        may_share_blocks = Some(read_u64(record, at) & EF_MAY_SHARE_BLOCKS != 0);
    }

    let kind = match object_type {
        VDIR => EntryKind::Directory,
        VREG => EntryKind::File,
        VLNK => EntryKind::Symlink,
        _ => EntryKind::Other,
    };
    if kind == EntryKind::Directory {
        nlink = 1;
    }
    let meta = EntryMeta {
        kind,
        size,
        allocated,
        nlink,
        identity: (kind != EntryKind::Directory).then_some(FileIdentity { device, inode }),
        device,
        flags: hidden_flag_for_name(&name),
        placeholder: kind == EntryKind::File && st_flags & SF_DATALESS != 0,
        mtime: mtime.max(0),
        may_share_blocks,
        clone_id,
    };
    Some(BulkItem::Entry {
        name,
        meta,
        mount_point,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "dustbunny-bulk-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn list(dir: &Path) -> BTreeMap<Vec<u8>, EntryMeta> {
        let mut buffer = Vec::new();
        let mut out = BTreeMap::new();
        read_dir_bulk(dir, &mut buffer, |item| {
            match item {
                BulkItem::Entry { name, meta, .. } => {
                    out.insert(name, meta);
                }
                BulkItem::Failed { name, error } => panic!("{name:?}: {error}"),
            }
            true
        })
        .unwrap();
        out
    }

    #[test]
    fn matches_lstat_for_every_entry_kind() {
        let dir = temp_dir("kinds");
        fs::write(dir.join("small.txt"), b"hello").unwrap();
        fs::write(dir.join("big.bin"), vec![7u8; 300_000]).unwrap();
        fs::write(dir.join(".hidden"), b"x").unwrap();
        fs::write(dir.join("caf\u{e9} \u{1f600}.md"), b"unicode").unwrap();
        fs::create_dir(dir.join("sub")).unwrap();
        std::os::unix::fs::symlink("small.txt", dir.join("link")).unwrap();
        fs::hard_link(dir.join("small.txt"), dir.join("hard")).unwrap();
        let fifo = CString::new(dir.join("pipe").as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);

        let bulk = list(&dir);
        let mut expected = BTreeMap::new();
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().as_bytes().to_vec();
            let meta = EntryMeta::from_metadata(&name, &entry.metadata().unwrap());
            expected.insert(name, meta);
        }
        assert_eq!(bulk.len(), 8);
        let comparable: BTreeMap<_, _> = bulk
            .iter()
            .map(|(name, meta)| {
                let mut meta = *meta;
                meta.may_share_blocks = None;
                meta.clone_id = None;
                (name.clone(), meta)
            })
            .collect();
        assert_eq!(comparable, expected);
        let hard = &bulk[b"hard".as_slice()];
        assert_eq!(hard.nlink, 2);
        assert_eq!(hard.identity, bulk[b"small.txt".as_slice()].identity);
        assert!(bulk[b".hidden".as_slice()].flags != 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reports_apfs_clones_as_sharing_blocks() {
        let dir = temp_dir("clones");
        fs::write(dir.join("plain.bin"), vec![3u8; 65_536]).unwrap();
        fs::write(dir.join("orig.bin"), vec![5u8; 65_536]).unwrap();
        let src = CString::new(dir.join("orig.bin").as_os_str().as_bytes()).unwrap();
        let dst = CString::new(dir.join("clone.bin").as_os_str().as_bytes()).unwrap();
        if unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) } == 0 {
            let bulk = list(&dir);
            assert_eq!(bulk[b"clone.bin".as_slice()].may_share_blocks, Some(true));
            assert_eq!(bulk[b"orig.bin".as_slice()].may_share_blocks, Some(true));
            assert_eq!(bulk[b"plain.bin".as_slice()].may_share_blocks, Some(false));
            let clone_id = bulk[b"clone.bin".as_slice()].clone_id;
            assert!(clone_id.is_some());
            assert_eq!(bulk[b"orig.bin".as_slice()].clone_id, clone_id);
            assert_ne!(bulk[b"plain.bin".as_slice()].clone_id, clone_id);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lists_directories_larger_than_one_buffer() {
        let dir = temp_dir("many");
        for index in 0..5000 {
            fs::write(
                dir.join(format!("file-with-a-long-name-{index:05}.dat")),
                b"",
            )
            .unwrap();
        }
        let bulk = list(&dir);
        assert_eq!(bulk.len(), 5000);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reports_open_failures() {
        let dir = temp_dir("missing");
        let mut buffer = Vec::new();
        let result = read_dir_bulk(&dir.join("nope"), &mut buffer, |_| true);
        assert!(
            matches!(result, Err(BulkError::Open(error)) if error.kind() == io::ErrorKind::NotFound)
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
