//! Windows NTFS `$MFT` parser and fast `FindFirstFileExW` directory listing.
//!
//! The MFT record parser and tree builder are pure and cross-platform so they
//! are unit-tested on every OS. The live volume reader and `FindFirstFileExW`
//! enumeration compile on Windows only.

use crate::platform::{
    EntryKind, FLAG_EXCLUDED, FLAG_HARDLINK_DUP, FLAG_HIDDEN, FLAG_PLACEHOLDER, FLAG_SYMLINK,
    is_windows_cloud_placeholder,
};
use crate::tree::{NewEntry, NodeId, Tree};
use std::collections::{HashMap, HashSet};

const MFT_MAGIC: &[u8; 4] = b"FILE";
const MFT_FLAG_IN_USE: u16 = 0x0001;
const MFT_FLAG_DIRECTORY: u16 = 0x0002;

const ATTR_STANDARD_INFO: u32 = 0x10;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_REPARSE_POINT: u32 = 0xC0;
const ATTR_END: u32 = 0xFFFF_FFFF;

const FILE_ATTR_HIDDEN: u32 = 0x0002;
const FILE_ATTR_REPARSE_POINT: u32 = 0x0400;

const NTFS_ROOT_RECORD: u64 = 5;
const NTFS_FIRST_USER_RECORD: u64 = 24;
const WINDOWS_TO_UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MftFileName {
    pub parent_record: u64,
    /// 0 = POSIX, 1 = Win32, 2 = DOS (8.3), 3 = Win32 & DOS.
    pub namespace: u8,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MftRecord {
    pub record_number: u64,
    pub is_dir: bool,
    pub is_reparse: bool,
    pub is_hidden: bool,
    pub is_placeholder: bool,
    pub hard_link_count: u16,
    pub mtime: i64,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub names: Vec<MftFileName>,
}

impl MftRecord {
    /// Preferred display names for this record. When a directory entry has both
    /// a Win32 name and a legacy DOS 8.3 alias under the same parent, keep only
    /// the long name.
    pub fn preferred_names(&self) -> Vec<&MftFileName> {
        let mut by_parent: HashMap<u64, Vec<&MftFileName>> = HashMap::new();
        for name in &self.names {
            by_parent.entry(name.parent_record).or_default().push(name);
        }
        let mut out = Vec::new();
        let mut parents: Vec<u64> = by_parent.keys().copied().collect();
        parents.sort_unstable();
        for parent in parents {
            let group = &by_parent[&parent];
            let has_non_dos = group.iter().any(|item| item.namespace != 2);
            for item in group {
                if has_non_dos && item.namespace == 2 {
                    continue;
                }
                out.push(*item);
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MftPopulateStats {
    pub files: u64,
    pub dirs: u64,
    pub symlinks: u64,
    pub hardlinks: u64,
    pub placeholders: u64,
    pub excluded_entries: u64,
}

pub fn filetime_to_unix_secs(filetime: u64) -> i64 {
    if filetime < WINDOWS_TO_UNIX_EPOCH_100NS {
        return 0;
    }
    ((filetime - WINDOWS_TO_UNIX_EPOCH_100NS) / 10_000_000) as i64
}

/// Verify and reverse the NTFS Update Sequence Array (USA) fixup on a single
/// FILE record buffer so every 512-byte sector tail holds its real data bytes.
pub fn apply_usa_fixup(record: &mut [u8], sector_size: usize) -> bool {
    if record.len() < 48 || sector_size < 2 || !record.len().is_multiple_of(sector_size) {
        return false;
    }
    let usa_offset = u16::from_le_bytes([record[4], record[5]]) as usize;
    let usa_count = u16::from_le_bytes([record[6], record[7]]) as usize;
    if usa_count < 2 {
        return false;
    }
    let sectors = record.len() / sector_size;
    if usa_count - 1 != sectors {
        return false;
    }
    let usa_end = usa_offset.saturating_add(usa_count.saturating_mul(2));
    if usa_end > record.len() {
        return false;
    }
    let usn = [record[usa_offset], record[usa_offset + 1]];
    for sector in 0..sectors {
        let tail = (sector + 1) * sector_size - 2;
        if record[tail] != usn[0] || record[tail + 1] != usn[1] {
            return false;
        }
        let replacement = usa_offset + (sector + 1) * 2;
        record[tail] = record[replacement];
        record[tail + 1] = record[replacement + 1];
    }
    true
}

/// Parse one raw NTFS `FILE` record (typically 1024 bytes). Returns `None` for
/// unused, invalid, or non-base (extension) records.
pub fn parse_mft_record(raw: &[u8], record_number: u64) -> Option<MftRecord> {
    if raw.len() < 48 || &raw[0..4] != MFT_MAGIC {
        return None;
    }
    let mut buf = raw.to_vec();
    if !apply_usa_fixup(&mut buf, 512) {
        return None;
    }
    let flags = read_u16(&buf, 22)?;
    if flags & MFT_FLAG_IN_USE == 0 {
        return None;
    }
    let base_ref = read_u64(&buf, 32)? & 0x0000_FFFF_FFFF_FFFF;
    if base_ref != 0 {
        return None;
    }
    let is_dir = flags & MFT_FLAG_DIRECTORY != 0;
    let hard_link_count = read_u16(&buf, 18)?.max(1);
    let first_attr = read_u16(&buf, 20)? as usize;
    let used_size = (read_u32(&buf, 24)? as usize).min(buf.len());
    if first_attr < 42 || first_attr >= used_size {
        return None;
    }

    let mut is_reparse = false;
    let mut is_hidden = false;
    let mut is_placeholder = false;
    let mut mtime = 0i64;
    let mut logical_size = 0u64;
    let mut allocated_size = 0u64;
    let mut names = Vec::new();

    let mut offset = first_attr;
    while offset + 8 <= used_size {
        let attr_type = read_u32(&buf, offset)?;
        if attr_type == ATTR_END {
            break;
        }
        let attr_len = read_u32(&buf, offset + 4)? as usize;
        if attr_len < 16 || offset.saturating_add(attr_len) > used_size {
            break;
        }
        let non_resident = buf[offset + 8] != 0;
        let name_len = buf[offset + 9] as usize;
        match attr_type {
            ATTR_STANDARD_INFO if !non_resident => {
                if let Some(content) = resident_content(&buf, offset, attr_len)
                    && content.len() >= 36
                {
                    let modified = read_u64(content, 8).unwrap_or(0);
                    mtime = filetime_to_unix_secs(modified);
                    let dos_attrs = read_u32(content, 32).unwrap_or(0);
                    is_hidden |= dos_attrs & FILE_ATTR_HIDDEN != 0;
                    is_reparse |= dos_attrs & FILE_ATTR_REPARSE_POINT != 0;
                    is_placeholder |= is_windows_cloud_placeholder(dos_attrs);
                }
            }
            ATTR_FILE_NAME if !non_resident => {
                if let Some(content) = resident_content(&buf, offset, attr_len)
                    && let Some(parsed) = parse_file_name_attr(content)
                {
                    if parsed.dos_attrs & FILE_ATTR_HIDDEN != 0 {
                        is_hidden = true;
                    }
                    if parsed.dos_attrs & FILE_ATTR_REPARSE_POINT != 0 {
                        is_reparse = true;
                    }
                    if is_windows_cloud_placeholder(parsed.dos_attrs) {
                        is_placeholder = true;
                    }
                    if mtime == 0 {
                        mtime = parsed.mtime;
                    }
                    names.push(parsed.file_name);
                }
            }
            ATTR_DATA if name_len == 0 => {
                if non_resident {
                    if offset + 56 <= used_size {
                        let lowest_vcn = read_u64(&buf, offset + 16).unwrap_or(0);
                        if lowest_vcn == 0 {
                            allocated_size = read_u64(&buf, offset + 40).unwrap_or(0);
                            logical_size = read_u64(&buf, offset + 48).unwrap_or(0);
                        }
                    }
                } else if let Some(value_len) = read_u32(&buf, offset + 16) {
                    let len = u64::from(value_len);
                    logical_size = len;
                    allocated_size = len;
                }
            }
            ATTR_REPARSE_POINT => {
                is_reparse = true;
            }
            _ => {}
        }
        offset += attr_len;
    }

    Some(MftRecord {
        record_number,
        is_dir,
        is_reparse,
        is_hidden,
        is_placeholder,
        hard_link_count,
        mtime,
        logical_size,
        allocated_size,
        names,
    })
}

struct ParsedFileName {
    file_name: MftFileName,
    dos_attrs: u32,
    mtime: i64,
}

fn parse_file_name_attr(content: &[u8]) -> Option<ParsedFileName> {
    if content.len() < 66 {
        return None;
    }
    let parent_record = read_u64(content, 0)? & 0x0000_FFFF_FFFF_FFFF;
    let modified = read_u64(content, 16)?;
    let dos_attrs = read_u32(content, 56)?;
    let name_chars = content[64] as usize;
    let namespace = content[65];
    let name_bytes = name_chars.checked_mul(2)?;
    if 66 + name_bytes > content.len() {
        return None;
    }
    let units: Vec<u16> = content[66..66 + name_bytes]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    let name = String::from_utf16_lossy(&units);
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    Some(ParsedFileName {
        file_name: MftFileName {
            parent_record,
            namespace,
            name,
        },
        dos_attrs,
        mtime: filetime_to_unix_secs(modified),
    })
}

fn resident_content(buf: &[u8], attr_offset: usize, attr_len: usize) -> Option<&[u8]> {
    let content_len = read_u32(buf, attr_offset + 16)? as usize;
    let content_offset = read_u16(buf, attr_offset + 20)? as usize;
    let start = attr_offset.checked_add(content_offset)?;
    let end = start.checked_add(content_len)?;
    if end > attr_offset + attr_len || end > buf.len() {
        return None;
    }
    Some(&buf[start..end])
}

fn read_u16(buf: &[u8], offset: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64(buf: &[u8], offset: usize) -> Option<u64> {
    let bytes: [u8; 8] = buf.get(offset..offset + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

/// Populate `tree` under `root_id` from parsed NTFS `$MFT` records.
pub fn populate_tree_from_mft(
    tree: &mut Tree,
    root_id: NodeId,
    records: &[MftRecord],
    volume_serial: u64,
    include_hidden: bool,
) -> MftPopulateStats {
    let mut children_by_parent: HashMap<u64, Vec<(&MftRecord, &str)>> = HashMap::new();
    for record in records {
        if record.record_number < NTFS_FIRST_USER_RECORD {
            continue;
        }
        for name in record.preferred_names() {
            if name.parent_record == record.record_number {
                continue;
            }
            children_by_parent
                .entry(name.parent_record)
                .or_default()
                .push((record, name.name.as_str()));
        }
    }

    let mut stats = MftPopulateStats::default();
    let mut hardlinks_seen: HashSet<(u64, u64)> = HashSet::new();
    let mut visited_dirs: HashSet<u64> = HashSet::new();
    visited_dirs.insert(NTFS_ROOT_RECORD);
    let mut queue: std::collections::VecDeque<(u64, NodeId)> = std::collections::VecDeque::new();
    queue.push_back((NTFS_ROOT_RECORD, root_id));

    while let Some((parent_rec, parent_node)) = queue.pop_front() {
        let Some(children) = children_by_parent.get(&parent_rec) else {
            continue;
        };
        let mut batch: Vec<NewEntry> = Vec::with_capacity(children.len());
        let mut next_dirs: Vec<(usize, u64)> = Vec::new();
        let mut hardlink_indices: Vec<(usize, (u64, u64), u64)> = Vec::new();

        for &(record, name) in children {
            let hidden = record.is_hidden || name.starts_with('.');
            if !include_hidden && hidden {
                stats.excluded_entries += 1;
                tree.mark_flag(parent_node, FLAG_EXCLUDED);
                continue;
            }
            let mut flags = if hidden { FLAG_HIDDEN } else { 0 };
            let (kind, logical, mut allocated) = if record.is_reparse {
                flags |= FLAG_SYMLINK;
                stats.symlinks += 1;
                (EntryKind::Symlink, 0, 0)
            } else if record.is_dir {
                stats.dirs += 1;
                (EntryKind::Directory, 0, 0)
            } else {
                stats.files += 1;
                if record.is_placeholder {
                    flags |= FLAG_PLACEHOLDER;
                    stats.placeholders += 1;
                    (EntryKind::File, record.logical_size, 0)
                } else {
                    (EntryKind::File, record.logical_size, record.allocated_size)
                }
            };

            if kind == EntryKind::File && record.hard_link_count > 1 {
                let identity = (volume_serial, record.record_number);
                hardlink_indices.push((batch.len(), identity, allocated));
                if !hardlinks_seen.insert(identity) {
                    allocated = 0;
                    flags |= FLAG_HARDLINK_DUP;
                    stats.hardlinks += 1;
                }
            }

            if kind == EntryKind::Directory && visited_dirs.insert(record.record_number) {
                next_dirs.push((batch.len(), record.record_number));
            }

            batch.push(NewEntry {
                name: name.as_bytes().to_vec(),
                kind,
                flags,
                size: logical,
                allocated,
                mtime: record.mtime,
            });
        }

        if batch.is_empty() {
            continue;
        }
        let ids = tree.insert_entries_batch(parent_node, batch);
        for (idx, identity, real_allocated) in hardlink_indices {
            if let Some(&node_id) = ids.get(idx) {
                tree.register_hardlink(identity, node_id, real_allocated);
            }
        }
        for (idx, child_rec) in next_dirs {
            if let Some(&node_id) = ids.get(idx) {
                queue.push_back((child_rec, node_id));
            }
        }
    }

    stats
}

#[cfg(windows)]
pub(crate) fn read_dir_win_fast(
    dir: &std::path::Path,
    mut on_entry: impl FnMut(Vec<u8>, crate::platform::EntryMeta) -> bool,
) -> std::io::Result<()> {
    use crate::platform::{EntryMeta, FLAG_HIDDEN, is_windows_reparse_dir};
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Foundation::{ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FIND_FIRST_EX_LARGE_FETCH, FindClose,
        FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW,
    };

    let mut pattern: Vec<u16> = dir.as_os_str().encode_wide().collect();
    if !pattern.ends_with(&[b'\\' as u16]) && !pattern.ends_with(&[b'/' as u16]) {
        pattern.push(b'\\' as u16);
    }
    pattern.push(b'*' as u16);
    pattern.push(0);

    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            (&raw mut data).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }

    struct FindGuard(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for FindGuard {
        fn drop(&mut self) {
            unsafe {
                FindClose(self.0);
            }
        }
    }
    let _guard = FindGuard(handle);

    loop {
        let len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        let name_os = OsString::from_wide(&data.cFileName[..len]);
        if name_os != "." && name_os != ".." {
            use os_str_bytes::OsStringBytes;
            let raw_name = name_os.clone().into_raw_vec();
            let attrs = data.dwFileAttributes;
            let is_reparse =
                is_windows_reparse_dir(attrs) || (attrs & FILE_ATTR_REPARSE_POINT != 0);
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) && !is_reparse;
            let kind = if is_reparse {
                EntryKind::Symlink
            } else if is_dir {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            let logical = ((u64::from(data.nFileSizeHigh)) << 32) | u64::from(data.nFileSizeLow);
            let placeholder = kind == EntryKind::File && is_windows_cloud_placeholder(attrs);
            let mut flags = if attrs & FILE_ATTRIBUTE_HIDDEN != 0 || raw_name.starts_with(b".") {
                FLAG_HIDDEN
            } else {
                0
            };
            let (allocated, nlink, identity) = if kind == EntryKind::File && !placeholder {
                let child_path = dir.join(&name_os);
                crate::platform::windows_file_accounting(&child_path, logical)
            } else {
                (0, 1, None)
            };
            if is_reparse {
                flags |= FLAG_SYMLINK;
            }
            let mtime_raw = ((u64::from(data.ftLastWriteTime.dwHighDateTime)) << 32)
                | u64::from(data.ftLastWriteTime.dwLowDateTime);
            let meta = EntryMeta {
                kind,
                size: if is_dir { 0 } else { logical },
                allocated: if is_dir { 0 } else { allocated },
                nlink: if is_dir { 1 } else { nlink },
                identity: if is_dir { None } else { identity },
                device: 0,
                flags,
                placeholder,
                mtime: filetime_to_unix_secs(mtime_raw),
                may_share_blocks: None,
                clone_id: None,
            };
            if !on_entry(raw_name, meta) {
                break;
            }
        }
        let ok = unsafe { FindNextFileW(handle, &raw mut data) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_NO_MORE_FILES {
                return Err(std::io::Error::from_raw_os_error(err as i32));
            }
            break;
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn try_scan_mft(
    prepared: &crate::scan::PreparedScan,
    on_progress: &mut dyn FnMut(&crate::scan::ScanProgress),
) -> Option<crate::scan::ScanOutcome> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_DATA, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile, SetFilePointerEx,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_GET_NTFS_VOLUME_DATA;

    if prepared.roots.len() != 1 || !prepared.roots[0].is_volume_root {
        return None;
    }
    let root = &prepared.roots[0];
    let root_text = root.path.to_string_lossy();
    let drive_letter = root_text.as_bytes().first().copied()?;
    if !drive_letter.is_ascii_alphabetic() || root_text.as_bytes().get(1) != Some(&b':') {
        return None;
    }
    let device_path = format!("\\\\.\\{}:", drive_letter as char);
    let wide: Vec<u16> = OsStr::new(&device_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_DATA,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    struct HandleGuard(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(handle);

    #[repr(C)]
    #[derive(Default)]
    struct NtfsVolumeDataBuffer {
        volume_serial_number: i64,
        number_sectors: i64,
        total_clusters: i64,
        free_clusters: i64,
        total_reserved: i64,
        bytes_per_sector: u32,
        bytes_per_cluster: u32,
        bytes_per_file_record_segment: u32,
        clusters_per_file_record_segment: u32,
        mft_valid_data_length: i64,
        mft_start_lcn: i64,
        mft2_start_lcn: i64,
        mft_zone_start: i64,
        mft_zone_end: i64,
    }

    let mut vol_data = NtfsVolumeDataBuffer::default();
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            (&raw mut vol_data).cast(),
            std::mem::size_of::<NtfsVolumeDataBuffer>() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let record_size = vol_data.bytes_per_file_record_segment as usize;
    let cluster_size = vol_data.bytes_per_cluster as u64;
    let mft_len = u64::try_from(vol_data.mft_valid_data_length).ok()?;
    let mft_start = u64::try_from(vol_data.mft_start_lcn)
        .ok()?
        .checked_mul(cluster_size)?;
    if record_size < 512 || record_size > 16384 || mft_len == 0 {
        return None;
    }

    let started = Instant::now();
    let mut new_pos = 0i64;
    let seek_ok = unsafe { SetFilePointerEx(handle, mft_start as i64, &raw mut new_pos, 0) };
    if seek_ok == 0 {
        return None;
    }

    let chunk_records = (1024 * 1024 / record_size).max(1);
    let chunk_bytes = chunk_records * record_size;
    let mut buf = vec![0u8; chunk_bytes];
    let mut records = Vec::new();
    let mut read_total = 0u64;
    let mut rec_num = 0u64;

    while read_total < mft_len {
        if prepared.is_canceled() {
            return None;
        }
        let remaining = (mft_len - read_total) as usize;
        let to_read = remaining.min(chunk_bytes);
        let mut bytes_read = 0u32;
        let ok = unsafe {
            ReadFile(
                handle,
                buf.as_mut_ptr().cast(),
                to_read as u32,
                &raw mut bytes_read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || bytes_read == 0 {
            break;
        }
        let usable = (bytes_read as usize) / record_size * record_size;
        for slice in buf[..usable].chunks_exact(record_size) {
            if let Some(parsed) = parse_mft_record(slice, rec_num) {
                records.push(parsed);
            }
            rec_num += 1;
        }
        read_total += bytes_read as u64;
    }

    if records.is_empty() {
        return None;
    }

    let mut tree = prepared.tree.write().ok()?;
    let stats = populate_tree_from_mft(
        &mut tree,
        root.node_id,
        &records,
        vol_data.volume_serial_number as u64,
        prepared.options.include_hidden,
    );
    let total_files = tree.total_files;
    let total_dirs = tree.total_dirs;
    let total_logical = tree.total_logical;
    let total_allocated = tree.total_allocated;
    drop(tree);

    let duration_ms = started.elapsed().as_millis() as u64;
    let progress = crate::scan::ScanProgress {
        status: crate::scan::ScanStatus::Complete,
        dirs_visited: stats.dirs.saturating_add(1),
        dirs_denied: 0,
        dirs_errored: 0,
        files: stats.files,
        symlinks: stats.symlinks,
        special: 0,
        hardlinks: stats.hardlinks,
        placeholders: stats.placeholders,
        excluded_entries: stats.excluded_entries,
        skipped_mounts: 0,
        errors: 0,
        logical: total_logical,
        allocated: total_allocated,
        total_files,
        total_dirs,
        elapsed_ms: duration_ms,
        files_per_sec: if duration_ms > 0 {
            stats.files as f64 / (duration_ms as f64 / 1000.0)
        } else {
            0.0
        },
        current_path: String::new(),
        ..Default::default()
    };
    if let Ok(mut slot) = prepared.progress.lock() {
        *slot = progress.clone();
    }
    on_progress(&progress);

    let volume_used = prepared.volumes.first().map(|v| v.used_bytes);
    let volume_coverage =
        volume_used.and_then(|used| crate::coverage::volume_share(total_allocated, used));
    let coverage = crate::coverage::CoverageReport {
        scan_id: prepared.id.to_string(),
        origin: prepared.origin.clone(),
        scope: crate::coverage::ScanScope::FullVolume,
        roots: vec![crate::coverage::RootCoverage {
            path: root.path.display().to_string(),
            is_volume_root: true,
            volume_id: root.volume_id.clone(),
            mounted: true,
        }],
        volumes: prepared.volumes.clone(),
        bytes: crate::coverage::CoverageBytes {
            allocated_bytes: total_allocated,
            logical_bytes: total_logical,
            volume_used_bytes: volume_used,
            unaccounted_bytes: volume_used.map(|used| used.saturating_sub(total_allocated)),
        },
        counts: crate::coverage::CoverageCounts {
            dirs_visited: progress.dirs_visited,
            dirs_denied: 0,
            dirs_errored: 0,
            files: progress.files,
            symlinks: progress.symlinks,
            special: 0,
            hardlinks: progress.hardlinks,
            placeholders: progress.placeholders,
            excluded_entries: progress.excluded_entries,
            skipped_mounts: 0,
            mount_aliases: 0,
        },
        scope_completeness: 1.0,
        volume_coverage,
        confidence: crate::coverage::Confidence::High,
        platform_space: crate::coverage::PlatformSpace::default(),
        hidden_space: Vec::new(),
        issues: Vec::new(),
        issue_count: 0,
        canceled: false,
        live: crate::coverage::LiveCoverage::default(),
    };

    Some(crate::scan::ScanOutcome {
        scan_id: prepared.id.to_string(),
        status: crate::scan::ScanStatus::Complete,
        progress,
        coverage,
        duration_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_mft_record(flags: u16, hard_links: u16, attrs: &[Vec<u8>], usn: u16) -> Vec<u8> {
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(MFT_MAGIC);
        let usa_offset: u16 = 48;
        let usa_count: u16 = 3;
        buf[4..6].copy_from_slice(&usa_offset.to_le_bytes());
        buf[6..8].copy_from_slice(&usa_count.to_le_bytes());
        buf[18..20].copy_from_slice(&hard_links.to_le_bytes());
        let first_attr: u16 = 56;
        buf[20..22].copy_from_slice(&first_attr.to_le_bytes());
        buf[22..24].copy_from_slice(&flags.to_le_bytes());

        let mut cursor = first_attr as usize;
        for attr in attrs {
            buf[cursor..cursor + attr.len()].copy_from_slice(attr);
            cursor += attr.len();
        }
        buf[cursor..cursor + 4].copy_from_slice(&ATTR_END.to_le_bytes());
        cursor += 4;
        buf[24..28].copy_from_slice(&(cursor as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&(1024u32).to_le_bytes());

        let usn_bytes = usn.to_le_bytes();
        let tail1 = [buf[510], buf[511]];
        let tail2 = [buf[1022], buf[1023]];
        buf[48..50].copy_from_slice(&usn_bytes);
        buf[50..52].copy_from_slice(&tail1);
        buf[52..54].copy_from_slice(&tail2);
        buf[510..512].copy_from_slice(&usn_bytes);
        buf[1022..1024].copy_from_slice(&usn_bytes);
        buf
    }

    fn resident_attr(attr_type: u32, payload: &[u8]) -> Vec<u8> {
        let header_len = 24usize;
        let total = (header_len + payload.len()).div_ceil(8) * 8;
        let mut out = vec![0u8; total];
        out[0..4].copy_from_slice(&attr_type.to_le_bytes());
        out[4..8].copy_from_slice(&(total as u32).to_le_bytes());
        out[8] = 0;
        out[16..20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        out[20..22].copy_from_slice(&(header_len as u16).to_le_bytes());
        out[header_len..header_len + payload.len()].copy_from_slice(payload);
        out
    }

    fn non_resident_data_attr(allocated: u64, logical: u64) -> Vec<u8> {
        let mut out = vec![0u8; 64];
        out[0..4].copy_from_slice(&ATTR_DATA.to_le_bytes());
        out[4..8].copy_from_slice(&(64u32).to_le_bytes());
        out[8] = 1;
        out[16..24].copy_from_slice(&0u64.to_le_bytes());
        out[40..48].copy_from_slice(&allocated.to_le_bytes());
        out[48..56].copy_from_slice(&logical.to_le_bytes());
        out
    }

    fn standard_info_payload(mtime_unix: u64, dos_attrs: u32) -> Vec<u8> {
        let mut out = vec![0u8; 48];
        let ft = WINDOWS_TO_UNIX_EPOCH_100NS + mtime_unix * 10_000_000;
        out[8..16].copy_from_slice(&ft.to_le_bytes());
        out[32..36].copy_from_slice(&dos_attrs.to_le_bytes());
        out
    }

    fn file_name_payload(parent: u64, namespace: u8, name: &str, dos_attrs: u32) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut out = vec![0u8; 66 + units.len() * 2];
        out[0..8].copy_from_slice(&parent.to_le_bytes());
        out[56..60].copy_from_slice(&dos_attrs.to_le_bytes());
        out[64] = units.len() as u8;
        out[65] = namespace;
        for (i, unit) in units.iter().enumerate() {
            out[66 + i * 2..68 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        out
    }

    #[test]
    fn parses_mft_records_and_builds_deduplicated_tree() {
        let dir_raw = build_mft_record(
            MFT_FLAG_IN_USE | MFT_FLAG_DIRECTORY,
            1,
            &[
                resident_attr(ATTR_STANDARD_INFO, &standard_info_payload(1_700_000_000, 0)),
                resident_attr(ATTR_FILE_NAME, &file_name_payload(5, 1, "Projects", 0)),
                resident_attr(ATTR_FILE_NAME, &file_name_payload(5, 2, "PROJEC~1", 0)),
            ],
            0x0042,
        );
        let dir_rec = parse_mft_record(&dir_raw, 30).expect("dir record");
        assert!(dir_rec.is_dir);
        assert_eq!(dir_rec.preferred_names().len(), 1);
        assert_eq!(dir_rec.preferred_names()[0].name, "Projects");

        let file_raw = build_mft_record(
            MFT_FLAG_IN_USE,
            2,
            &[
                resident_attr(ATTR_STANDARD_INFO, &standard_info_payload(1_700_000_100, 0)),
                resident_attr(ATTR_FILE_NAME, &file_name_payload(30, 1, "win32.dll", 0)),
                resident_attr(
                    ATTR_FILE_NAME,
                    &file_name_payload(5, 1, "win32-link.dll", 0),
                ),
                non_resident_data_attr(65536, 50000),
            ],
            0x0043,
        );
        let file_rec = parse_mft_record(&file_raw, 31).expect("file record");
        assert!(!file_rec.is_dir);
        assert_eq!(file_rec.logical_size, 50000);
        assert_eq!(file_rec.allocated_size, 65536);
        assert_eq!(file_rec.hard_link_count, 2);

        let cloud_raw = build_mft_record(
            MFT_FLAG_IN_USE,
            1,
            &[
                resident_attr(
                    ATTR_STANDARD_INFO,
                    &standard_info_payload(1_700_000_200, 0x0040_0000),
                ),
                resident_attr(ATTR_FILE_NAME, &file_name_payload(30, 1, "cloud.mkv", 0)),
                non_resident_data_attr(1_000_000, 1_000_000),
            ],
            0x0044,
        );
        let cloud_rec = parse_mft_record(&cloud_raw, 32).expect("cloud record");
        assert!(cloud_rec.is_placeholder);

        let junction_raw = build_mft_record(
            MFT_FLAG_IN_USE | MFT_FLAG_DIRECTORY,
            1,
            &[
                resident_attr(
                    ATTR_STANDARD_INFO,
                    &standard_info_payload(1_700_000_300, FILE_ATTR_REPARSE_POINT),
                ),
                resident_attr(
                    ATTR_FILE_NAME,
                    &file_name_payload(5, 1, "Documents and Settings", 0),
                ),
            ],
            0x0045,
        );
        let junction_rec = parse_mft_record(&junction_raw, 33).expect("junction record");
        assert!(junction_rec.is_reparse);

        let mut tree = Tree::new();
        let root_id = tree.root_id;
        let stats = populate_tree_from_mft(
            &mut tree,
            root_id,
            &[dir_rec, file_rec, cloud_rec, junction_rec],
            0xAABB_CCDD,
            true,
        );
        assert_eq!(stats.dirs, 1);
        assert_eq!(stats.files, 3);
        assert_eq!(stats.hardlinks, 1);
        assert_eq!(stats.placeholders, 1);
        assert_eq!(stats.symlinks, 1);
        assert_eq!(tree.total_allocated, 65536);
        assert_eq!(tree.total_logical, 1_100_000);
    }

    #[test]
    fn rejects_corrupt_usa_fixup() {
        let mut raw = build_mft_record(MFT_FLAG_IN_USE, 1, &[], 0x0007);
        raw[510] = 0xFF;
        assert!(parse_mft_record(&raw, 40).is_none());
    }
}
