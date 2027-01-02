//! Windows NTFS `$MFT` parser and bulk directory listing.
//!
//! The MFT record parser and tree builder are pure and cross-platform so they
//! are unit-tested on every OS. The live volume reader and the
//! bulk listing compile on Windows only.

use crate::platform::{
    EntryKind, FLAG_EXCLUDED, FLAG_HARDLINK_DUP, FLAG_HIDDEN, FLAG_PLACEHOLDER, FLAG_SYMLINK,
    is_windows_cloud_placeholder,
};
use crate::tree::{NewEntry, NodeId, Tree};
use std::collections::{BTreeMap, HashMap};

const MFT_MAGIC: &[u8; 4] = b"FILE";
const MFT_MAGIC_BAD: &[u8; 4] = b"BAAD";
const MFT_FLAG_IN_USE: u16 = 0x0001;
const MFT_FLAG_DIRECTORY: u16 = 0x0002;

const ATTR_STANDARD_INFO: u32 = 0x10;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_REPARSE_POINT: u32 = 0xC0;
const ATTR_FLAGS_COMPRESSED_OR_SPARSE: u16 = 0x80FF;

const REPARSE_TAG_WOF: u32 = 0x8000_0017;
const REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
const REPARSE_TAG_CLOUD_MASK: u32 = 0xFFFF_0FFF;
const WOF_STREAM: &str = "WofCompressedData";
const ATTR_END: u32 = 0xFFFF_FFFF;

const FILE_ATTR_HIDDEN: u32 = 0x0002;
const FILE_ATTR_REPARSE_POINT: u32 = 0x0400;

/// On disk `0x40000` says the file has extended attributes; a listing uses the
/// bit for recall-on-open. The reparse tag tells more than the reparse bit.
const ATTRS_WITH_ANOTHER_MEANING_ON_DISK: u32 = 0x0004_0000 | FILE_ATTR_REPARSE_POINT;

const NTFS_ROOT_RECORD: u64 = 5;
const NTFS_FIRST_USER_RECORD: u64 = 24;
const WINDOWS_TO_UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;

const MFT_REFERENCE_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const MFT_BATCH_BYTES: u64 = 32 * 1024 * 1024;
const MFT_READ_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MftFileName {
    pub parent_record: u64,
    /// 0 = POSIX, 1 = Win32, 2 = DOS (8.3), 3 = Win32 & DOS.
    pub namespace: u8,
    /// The name in the encoding the tree stores (WTF-8).
    pub name: Vec<u8>,
}

/// Clusters of a stream: `lcn` is `None` for a hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub vcn: u64,
    pub clusters: u64,
    pub lcn: Option<u64>,
}

/// A file as the `$MFT` describes it. An extension record holds the attributes
/// its base record had no room for; `merge_extensions` folds it in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MftRecord {
    pub record_number: u64,
    pub sequence: u16,
    /// The record this one extends.
    pub base: Option<u64>,
    pub is_dir: bool,
    pub dos_attrs: u32,
    pub reparse_tag: Option<u32>,
    /// The cluster the reparse data starts at when it lies outside the record;
    /// `read_mft` fetches the tag from there.
    pub reparse_cluster: Option<u64>,
    pub mtime: i64,
    /// Logical and allocated size of the unnamed data stream.
    pub data: Option<(u64, u64)>,
    /// Allocation of the stream that holds a file Windows compressed itself.
    pub wof_allocated: Option<u64>,
    pub names: Vec<MftFileName>,
    /// Where the unnamed data stream lies, kept for the `$MFT` itself.
    pub extents: Vec<Extent>,
}

impl MftRecord {
    /// Whether Windows shows the entry as a link. It hides the reparse points
    /// of compressed system files and of cloud folders and files.
    pub fn is_link(&self) -> bool {
        match self.reparse_tag {
            Some(tag) => !self.is_cloud() && tag != REPARSE_TAG_WOF,
            None => self.dos_attrs & FILE_ATTR_REPARSE_POINT != 0,
        }
    }

    fn is_cloud(&self) -> bool {
        self.reparse_tag
            .is_some_and(|tag| tag & REPARSE_TAG_CLOUD_MASK == REPARSE_TAG_CLOUD)
    }

    pub fn is_hidden(&self) -> bool {
        self.dos_attrs & FILE_ATTR_HIDDEN != 0
    }

    pub fn logical_size(&self) -> u64 {
        self.data.map_or(0, |(logical, _)| logical)
    }

    pub fn allocated_size(&self) -> u64 {
        self.wof_allocated
            .or(self.data.map(|(_, allocated)| allocated))
            .unwrap_or(0)
    }

    pub fn is_placeholder(&self) -> bool {
        is_windows_cloud_placeholder(self.dos_attrs & !ATTRS_WITH_ANOTHER_MEANING_ON_DISK)
            || (self.is_cloud() && self.logical_size() > 0 && self.allocated_size() == 0)
    }

    /// The names the entry is listed under: an 8.3 alias of a long name in the
    /// same folder is not another link.
    pub fn listed_names(&self) -> impl Iterator<Item = &MftFileName> {
        self.names.iter().filter(|name| {
            name.namespace != 2
                || !self
                    .names
                    .iter()
                    .any(|other| other.namespace != 2 && other.parent_record == name.parent_record)
        })
    }
}

/// What one record slot of the `$MFT` holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MftSlot {
    Unused,
    Unreadable,
    Record(MftRecord),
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

/// Parse one raw NTFS `FILE` record, reversing its fixup in place.
pub fn parse_mft_record(buf: &mut [u8], record_number: u64) -> MftSlot {
    if buf.len() < 48 {
        return MftSlot::Unreadable;
    }
    if &buf[0..4] != MFT_MAGIC {
        return if &buf[0..4] == MFT_MAGIC_BAD {
            MftSlot::Unreadable
        } else {
            MftSlot::Unused
        };
    }
    let flags = read_u16(buf, 22).unwrap_or(0);
    if flags & MFT_FLAG_IN_USE == 0 {
        return MftSlot::Unused;
    }
    if !apply_usa_fixup(buf, 512) {
        return MftSlot::Unreadable;
    }
    match parse_attributes(buf, record_number, flags) {
        Some(record) => MftSlot::Record(record),
        None => MftSlot::Unreadable,
    }
}

fn parse_attributes(buf: &[u8], record_number: u64, flags: u16) -> Option<MftRecord> {
    let base_ref = read_u64(buf, 32)? & MFT_REFERENCE_MASK;
    let sequence = read_u16(buf, 16)?;
    let mut record = MftRecord {
        record_number,
        sequence,
        // The base reference of the `$MFT`'s own extension records is record 0
        // with its sequence number, so only an all-zero field means none.
        base: (read_u64(buf, 32)? != 0).then_some(base_ref),
        is_dir: flags & MFT_FLAG_DIRECTORY != 0,
        ..MftRecord::default()
    };
    let first_attr = read_u16(buf, 20)? as usize;
    let used_size = (read_u32(buf, 24)? as usize).min(buf.len());
    if first_attr < 42 || first_attr >= used_size {
        return None;
    }

    let mut offset = first_attr;
    while offset + 8 <= used_size {
        let attr_type = read_u32(buf, offset)?;
        if attr_type == ATTR_END {
            break;
        }
        let attr_len = read_u32(buf, offset + 4)? as usize;
        if attr_len < 24 || offset.saturating_add(attr_len) > used_size {
            return None;
        }
        let attr = &buf[offset..offset + attr_len];
        let resident = attr[8] == 0;
        match attr_type {
            ATTR_STANDARD_INFO if resident => {
                let content = resident_content(attr)?;
                record.mtime = filetime_to_unix_secs(read_u64(content, 8)?);
                record.dos_attrs = read_u32(content, 32)?;
            }
            ATTR_FILE_NAME if resident => {
                record
                    .names
                    .extend(parse_file_name(resident_content(attr)?));
            }
            ATTR_DATA if attr[9] == 0 => {
                if resident || read_u64(attr, 16)? == 0 {
                    record.data = Some(stream_sizes(attr, resident)?);
                }
                if !resident && (record_number == 0 || record.base == Some(0)) {
                    record.extents.extend(decode_extents(attr)?);
                }
            }
            ATTR_DATA if is_wof_stream(attr) => {
                if resident || read_u64(attr, 16)? == 0 {
                    record.wof_allocated = Some(stream_sizes(attr, resident)?.1);
                }
            }
            ATTR_REPARSE_POINT if resident => {
                record.reparse_tag = read_u32(resident_content(attr)?, 0);
            }
            ATTR_REPARSE_POINT if read_u64(attr, 16)? == 0 => {
                record.reparse_cluster = decode_extents(attr)?.first()?.lcn;
            }
            _ => {}
        }
        offset += attr_len;
    }
    Some(record)
}

/// Logical and allocated size from the first piece of a data attribute. A
/// compressed or sparse stream keeps what it really occupies in a field of its
/// own.
fn stream_sizes(attr: &[u8], resident: bool) -> Option<(u64, u64)> {
    if resident {
        let len = u64::from(read_u32(attr, 16)?);
        return Some((len, len.div_ceil(8) * 8));
    }
    let squeezed = read_u16(attr, 12)? & ATTR_FLAGS_COMPRESSED_OR_SPARSE != 0;
    let runs_at = read_u16(attr, 32)? as usize;
    let allocated = if squeezed && runs_at >= 72 {
        read_u64(attr, 64)?
    } else {
        read_u64(attr, 40)?
    };
    Some((read_u64(attr, 48)?, allocated))
}

fn is_wof_stream(attr: &[u8]) -> bool {
    let chars = attr[9] as usize;
    let at = read_u16(attr, 10).unwrap_or(0) as usize;
    chars == WOF_STREAM.len()
        && attr.get(at..at + chars * 2).is_some_and(|raw| {
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair))
                .eq(WOF_STREAM.encode_utf16())
        })
}

/// Decode the mapping pairs of a non-resident attribute.
fn decode_extents(attr: &[u8]) -> Option<Vec<Extent>> {
    let mut vcn = read_u64(attr, 16)?;
    let mut at = read_u16(attr, 32)? as usize;
    let mut lcn = 0i64;
    let mut out = Vec::new();
    loop {
        let header = *attr.get(at)?;
        if header == 0 {
            return Some(out);
        }
        let (length_bytes, offset_bytes) = ((header & 0x0F) as usize, (header >> 4) as usize);
        if length_bytes == 0 || length_bytes > 8 || offset_bytes > 8 {
            return None;
        }
        at += 1;
        let clusters = u64::try_from(read_signed(attr.get(at..at + length_bytes)?)).ok()?;
        at += length_bytes;
        let start = if offset_bytes == 0 {
            None
        } else {
            lcn = lcn.checked_add(read_signed(attr.get(at..at + offset_bytes)?))?;
            Some(u64::try_from(lcn).ok()?)
        };
        at += offset_bytes;
        out.push(Extent {
            vcn,
            clusters,
            lcn: start,
        });
        vcn = vcn.checked_add(clusters)?;
    }
}

fn read_signed(bytes: &[u8]) -> i64 {
    let negative = bytes.last().is_some_and(|byte| byte & 0x80 != 0);
    let mut out = [if negative { 0xFF } else { 0 }; 8];
    out[..bytes.len()].copy_from_slice(bytes);
    i64::from_le_bytes(out)
}

fn parse_file_name(content: &[u8]) -> Option<MftFileName> {
    let parent_record = read_u64(content, 0)? & MFT_REFERENCE_MASK;
    let name_chars = *content.get(64)? as usize;
    let namespace = *content.get(65)?;
    let units = content.get(66..66 + name_chars * 2)?;
    let name = wtf8(units.as_chunks::<2>().0);
    (!name.is_empty() && name != b".").then_some(MftFileName {
        parent_record,
        namespace,
        name,
    })
}

/// UTF-16 to the bytes `OsString` uses on Windows, which keep a lone surrogate.
fn wtf8(units: &[[u8; 2]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len());
    for unit in char::decode_utf16(units.iter().map(|&pair| u16::from_le_bytes(pair))) {
        match unit {
            Ok(ch) => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(lone) => {
                let code = lone.unpaired_surrogate();
                out.extend([
                    0xE0 | (code >> 12) as u8,
                    0x80 | (code >> 6 & 0x3F) as u8,
                    0x80 | (code & 0x3F) as u8,
                ]);
            }
        }
    }
    out
}

/// Fold every extension record into the record it extends. `records` is in
/// record order and stays so.
pub fn merge_extensions(records: Vec<MftRecord>) -> Vec<MftRecord> {
    let (extensions, mut bases): (Vec<_>, Vec<_>) = records
        .into_iter()
        .partition(|record| record.base.is_some());
    for extension in extensions {
        let Ok(at) =
            bases.binary_search_by_key(&extension.base, |record| Some(record.record_number))
        else {
            continue;
        };
        let base = &mut bases[at];
        base.names.extend(extension.names);
        base.data = base.data.or(extension.data);
        base.wof_allocated = base.wof_allocated.or(extension.wof_allocated);
        base.reparse_tag = base.reparse_tag.or(extension.reparse_tag);
        base.reparse_cluster = base.reparse_cluster.or(extension.reparse_cluster);
    }
    bases
}

#[derive(Clone, Copy, Debug)]
pub struct MftGeometry {
    pub record_size: usize,
    pub cluster_size: u64,
    pub start: u64,
    pub len: u64,
}

/// Read the whole `$MFT`, following the pieces it is stored in. `None` when a
/// piece cannot be located or read, when `canceled` says to stop, or when a
/// record is unreadable: it may be a folder, whose contents would go missing.
pub fn read_mft(
    geometry: MftGeometry,
    read_at: &mut dyn FnMut(u64, &mut [u8]) -> std::io::Result<()>,
    canceled: &dyn Fn() -> bool,
) -> Option<Vec<MftRecord>> {
    let MftGeometry {
        record_size,
        cluster_size,
        start,
        len,
    } = geometry;
    if !record_size.is_power_of_two()
        || !(512..=16384).contains(&record_size)
        || !cluster_size.is_power_of_two()
        || len == 0
    {
        return None;
    }
    let mut first = vec![0u8; record_size.max(cluster_size as usize)];
    read_at(start, &mut first).ok()?;
    let MftSlot::Record(own) = parse_mft_record(&mut first[..record_size], 0) else {
        return None;
    };
    let mut extents: BTreeMap<u64, Extent> = own
        .extents
        .into_iter()
        .map(|extent| (extent.vcn, extent))
        .collect();

    let end = len.div_ceil(cluster_size);
    let mut next = 0u64;
    let mut batch = Vec::new();
    let mut records = Vec::new();
    while next < end {
        let batch_start = next;
        batch.clear();
        while next < end && (batch.len() as u64) < MFT_BATCH_BYTES {
            let Some((_, extent)) = extents.range(..=next).next_back() else {
                break;
            };
            let Some(left) = (extent.vcn + extent.clusters)
                .checked_sub(next)
                .filter(|&left| left > 0)
            else {
                break;
            };
            if canceled() {
                return None;
            }
            let clusters = left
                .min(end - next)
                .min((MFT_READ_BYTES as u64 / cluster_size).max(1));
            let at = (extent.lcn? + (next - extent.vcn)).checked_mul(cluster_size)?;
            let filled = batch.len();
            batch.resize(filled + (clusters * cluster_size) as usize, 0);
            read_at(at, &mut batch[filled..]).ok()?;
            next += clusters;
        }
        // An extension record already read names the next piece, or nothing does.
        if next == batch_start || !(batch_start * cluster_size).is_multiple_of(record_size as u64) {
            return None;
        }
        let whole = batch.len() / record_size * record_size;
        if whole != batch.len() && next < end {
            return None;
        }
        let first_record = batch_start * cluster_size / record_size as u64;
        let parsed = parse_batch(&mut batch[..whole], record_size, first_record)?;
        for record in &parsed {
            if record.base == Some(0) {
                extents.extend(record.extents.iter().map(|&extent| (extent.vcn, extent)));
            }
        }
        records.extend(parsed);
    }
    let mut records = merge_extensions(records);
    let mut cluster = vec![0u8; cluster_size as usize];
    for record in &mut records {
        if let Some(lcn) = record.reparse_cluster {
            read_at(lcn.checked_mul(cluster_size)?, &mut cluster).ok()?;
            record.reparse_tag = read_u32(&cluster, 0);
        }
    }
    Some(records)
}

fn parse_batch(batch: &mut [u8], record_size: usize, first_record: u64) -> Option<Vec<MftRecord>> {
    let threads = crate::scan::default_workers();
    let per_thread = (batch.len() / record_size).div_ceil(threads).max(1);
    let parts: Option<Vec<Vec<MftRecord>>> = std::thread::scope(|scope| {
        let handles: Vec<_> = batch
            .chunks_mut(per_thread * record_size)
            .enumerate()
            .map(|(part, chunk)| {
                scope.spawn(move || {
                    let first = first_record + (part * per_thread) as u64;
                    chunk
                        .chunks_exact_mut(record_size)
                        .zip(first..)
                        .filter_map(|(raw, number)| match parse_mft_record(raw, number) {
                            MftSlot::Record(record) => Some(Some(record)),
                            MftSlot::Unreadable => Some(None),
                            MftSlot::Unused => None,
                        })
                        .collect()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("parsing a record does not panic"))
            .collect()
    });
    Some(parts?.into_iter().flatten().collect())
}

fn resident_content(attr: &[u8]) -> Option<&[u8]> {
    let len = read_u32(attr, 16)? as usize;
    let start = read_u16(attr, 20)? as usize;
    attr.get(start..start.checked_add(len)?)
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

/// Decides whether a folder's entry is left out. `None` as the entry asks
/// whether anything below the folder can be.
pub type Excluder<'a> = dyn Fn(&std::path::Path, Option<&[u8]>) -> bool + 'a;

/// Populate `tree` under `root_id` from parsed NTFS `$MFT` records.
pub fn populate_tree_from_mft(
    tree: &mut Tree,
    (root_id, root_path): (NodeId, &std::path::Path),
    records: &[MftRecord],
    volume_serial: u64,
    include_hidden: bool,
    excluded: &Excluder<'_>,
) -> MftPopulateStats {
    use os_str_bytes::OsStrBytes;

    let mut entries: Vec<(u64, u32, &MftFileName)> = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        if record.record_number < NTFS_FIRST_USER_RECORD {
            continue;
        }
        entries.extend(
            record
                .listed_names()
                .filter(|name| name.parent_record != record.record_number)
                .map(|name| (name.parent_record, index as u32, name)),
        );
    }
    entries.sort_by_key(|&(parent, index, _)| (parent, index));

    let mut stats = MftPopulateStats::default();
    let mut links: HashMap<u64, u64> = HashMap::new();
    let mut visited = vec![false; records.len()];
    let watched = |path: std::path::PathBuf| excluded(&path, None).then_some(path);
    let mut queue = std::collections::VecDeque::from([(
        NTFS_ROOT_RECORD,
        root_id,
        watched(root_path.to_path_buf()),
    )]);

    while let Some((parent, parent_node, path)) = queue.pop_front() {
        let first = entries.partition_point(|entry| entry.0 < parent);
        let children = entries[first..]
            .iter()
            .take_while(|entry| entry.0 == parent);
        let mut batch: Vec<NewEntry> = Vec::new();
        let mut folders = Vec::new();
        let mut linked = Vec::new();

        for &(_, index, name) in children {
            let record = &records[index as usize];
            let name = &name.name;
            let hidden = record.is_hidden() || name.starts_with(b".");
            if (!include_hidden && hidden)
                || path.as_ref().is_some_and(|path| excluded(path, Some(name)))
            {
                stats.excluded_entries += 1;
                tree.mark_flag(parent_node, FLAG_EXCLUDED);
                continue;
            }
            let mut flags = if hidden { FLAG_HIDDEN } else { 0 };
            let (mut size, mut allocated) = (0, 0);
            let kind = if record.is_link() {
                flags |= FLAG_SYMLINK;
                stats.symlinks += 1;
                EntryKind::Symlink
            } else if record.is_dir {
                stats.dirs += 1;
                if !std::mem::replace(&mut visited[index as usize], true) {
                    let path = path.as_ref().and_then(|path| {
                        watched(path.join(std::ffi::OsStr::assert_from_raw_bytes(name.as_slice())))
                    });
                    folders.push((batch.len(), record.record_number, path));
                }
                EntryKind::Directory
            } else {
                stats.files += 1;
                size = record.logical_size();
                if record.is_placeholder() {
                    flags |= FLAG_PLACEHOLDER;
                    stats.placeholders += 1;
                } else {
                    allocated = record.allocated_size();
                    if record.listed_names().nth(1).is_some() {
                        let file_id = u64::from(record.sequence) << 48 | record.record_number;
                        linked.push((batch.len(), (volume_serial, file_id), allocated));
                        let seen = links.entry(record.record_number).or_default();
                        *seen += 1;
                        if *seen > 1 {
                            allocated = 0;
                            flags |= FLAG_HARDLINK_DUP;
                            stats.hardlinks += 1;
                        }
                    }
                }
                EntryKind::File
            };
            batch.push(NewEntry {
                name: name.clone(),
                kind,
                flags,
                size,
                allocated,
                mtime: record.mtime,
            });
        }

        if batch.is_empty() {
            continue;
        }
        let ids = tree.insert_entries_batch(parent_node, batch);
        for (at, identity, allocated) in linked {
            tree.register_hardlink(identity, ids[at], allocated);
        }
        queue.extend(
            folders
                .into_iter()
                .map(|(at, record, path)| (record, ids[at], path)),
        );
    }

    stats
}

/// Whether an open file lies on a network share or a WSL distribution.
#[cfg(windows)]
fn is_remote(handle: windows_sys::Win32::Foundation::HANDLE) -> bool {
    use windows_sys::Wdk::Storage::FileSystem::{
        FileFsDeviceInformation, NtQueryVolumeInformationFile,
    };
    use windows_sys::Wdk::System::SystemServices::{
        FILE_FS_DEVICE_INFORMATION, FILE_REMOTE_DEVICE,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let mut device: FILE_FS_DEVICE_INFORMATION = unsafe { std::mem::zeroed() };
    let result = unsafe {
        NtQueryVolumeInformationFile(
            handle,
            &raw mut status,
            (&raw mut device).cast(),
            std::mem::size_of::<FILE_FS_DEVICE_INFORMATION>() as u32,
            FileFsDeviceInformation,
        )
    };
    result < 0 || device.Characteristics & FILE_REMOTE_DEVICE != 0
}

#[cfg(windows)]
const BULK_BUFFER_BYTES: usize = 64 * 1024;

/// List a directory with sizes, allocations and file IDs, without opening the
/// files in it. An entry whose allocation or ID the listing cannot vouch for is
/// opened for it, and so is every file on a share: one share can span several
/// file systems that reuse each other's IDs. Fails with the file system's own error when it cannot list
/// this way.
#[cfg(windows)]
pub(crate) fn read_dir_win_bulk(
    dir: &std::path::Path,
    buffer: &mut Vec<u8>,
    mut on_entry: impl FnMut(Vec<u8>, crate::platform::EntryMeta) -> bool,
) -> std::io::Result<()> {
    use crate::platform::{EntryMeta, FileIdentity, NLINK_UNKNOWN, windows_file_accounting};
    use os_str_bytes::OsStringBytes;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FileIdBothDirectoryInfo,
        GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    };
    use windows_sys::Win32::System::SystemServices::FILE_SUPPORTS_HARD_LINKS;

    let directory = std::fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)?;
    let handle = directory.as_raw_handle();

    let mut serial = 0u32;
    let mut volume_flags = 0u32;
    let known_volume = unsafe {
        GetVolumeInformationByHandleW(
            handle,
            std::ptr::null_mut(),
            0,
            &raw mut serial,
            std::ptr::null_mut(),
            &raw mut volume_flags,
            std::ptr::null_mut(),
            0,
        )
    } != 0;
    let trusted = known_volume && !is_remote(handle);
    let hard_links = !known_volume || volume_flags & FILE_SUPPORTS_HARD_LINKS != 0;

    if buffer.len() < BULK_BUFFER_BYTES + 8 {
        buffer.resize(BULK_BUFFER_BYTES + 8, 0);
    }
    let (_, aligned, _) = unsafe { buffer.align_to_mut::<u64>() };
    let capacity = std::mem::size_of_val(aligned);
    let base = aligned.as_mut_ptr().cast::<u8>();

    loop {
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileIdBothDirectoryInfo,
                base.cast(),
                capacity as u32,
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                return Ok(());
            }
            return Err(err);
        }
        let mut offset = 0usize;
        loop {
            let info = unsafe { base.add(offset) }.cast::<FILE_ID_BOTH_DIR_INFO>();
            let (next, attrs, logical, listed, file_id, modified, name) = unsafe {
                (
                    (*info).NextEntryOffset as usize,
                    (*info).FileAttributes,
                    (*info).EndOfFile.max(0) as u64,
                    (*info).AllocationSize.max(0) as u64,
                    (*info).FileId as u64,
                    (*info).LastWriteTime.max(0) as u64,
                    std::slice::from_raw_parts(
                        (&raw const (*info).FileName).cast::<u16>(),
                        (*info).FileNameLength as usize / 2,
                    ),
                )
            };
            if name != [b'.' as u16] && name != [b'.' as u16; 2] {
                let name = OsString::from_wide(name);
                let is_reparse = attrs & FILE_ATTR_REPARSE_POINT != 0;
                let kind = if is_reparse {
                    EntryKind::Symlink
                } else if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                };
                let placeholder = kind == EntryKind::File && is_windows_cloud_placeholder(attrs);
                let (allocated, nlink, identity) = if kind != EntryKind::File || placeholder {
                    (0, 1, None)
                } else if !trusted
                    || (listed == 0 && logical > 0)
                    || (hard_links && matches!(file_id, 0 | u64::MAX))
                {
                    windows_file_accounting(&dir.join(&name), logical)
                } else if hard_links {
                    let identity = FileIdentity {
                        device: u64::from(serial),
                        inode: file_id,
                    };
                    (listed, NLINK_UNKNOWN, Some(identity))
                } else {
                    (listed, 1, None)
                };
                let name = name.into_raw_vec();
                let mut flags = 0;
                if attrs & FILE_ATTRIBUTE_HIDDEN != 0 || name.starts_with(b".") {
                    flags |= FLAG_HIDDEN;
                }
                if is_reparse {
                    flags |= FLAG_SYMLINK;
                }
                let meta = EntryMeta {
                    kind,
                    size: if kind == EntryKind::Directory {
                        0
                    } else {
                        logical
                    },
                    allocated,
                    nlink,
                    identity,
                    device: 0,
                    flags,
                    placeholder,
                    mtime: filetime_to_unix_secs(modified),
                    may_share_blocks: None,
                    clone_id: None,
                };
                if !on_entry(name, meta) {
                    return Ok(());
                }
            }
            if next == 0 {
                break;
            }
            offset += next;
        }
    }
}

/// The letter of a drive's root folder (`C:\\`).
pub(crate) fn drive_letter(root: &std::path::Path) -> Option<char> {
    match root.to_str()?.as_bytes() {
        [letter, b':', b'\\'] => Some(*letter as char),
        _ => None,
    }
}

/// Read the `$MFT` of the NTFS volume mounted at `root` (`C:\\`), with the
/// volume's serial number. `None` without administrator rights, on another file
/// system, or when the table cannot be read whole.
///
/// shortcut: reads the disk, not the file system's cache, so a change from the
/// last few seconds can be missing; flush the volume first if that matters.
#[cfg(windows)]
pub(crate) fn read_volume_mft(
    root: &std::path::Path,
    canceled: &dyn Fn() -> bool,
) -> Option<(Vec<MftRecord>, u64)> {
    use std::os::windows::fs::FileExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};

    let volume = std::fs::File::open(format!(r"\\.\{}:", drive_letter(root)?)).ok()?;
    let mut data: NTFS_VOLUME_DATA_BUFFER = unsafe { std::mem::zeroed() };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            (&raw mut data).cast(),
            std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let cluster_size = u64::from(data.BytesPerCluster);
    let geometry = MftGeometry {
        record_size: data.BytesPerFileRecordSegment as usize,
        cluster_size,
        start: u64::try_from(data.MftStartLcn)
            .ok()?
            .checked_mul(cluster_size)?,
        len: u64::try_from(data.MftValidDataLength).ok()?,
    };
    let mut read_at = |mut at: u64, mut buf: &mut [u8]| {
        while !buf.is_empty() {
            let read = volume.seek_read(buf, at)?;
            if read == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            at += read as u64;
            buf = &mut buf[read..];
        }
        Ok(())
    };
    let records = read_mft(geometry, &mut read_at, canceled)?;
    Some((records, data.VolumeSerialNumber as u64 & 0xFFFF_FFFF))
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

    fn file_name_payload(parent: u64, namespace: u8, name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut out = vec![0u8; 66 + units.len() * 2];
        out[0..8].copy_from_slice(&parent.to_le_bytes());
        out[64] = units.len() as u8;
        out[65] = namespace;
        for (i, unit) in units.iter().enumerate() {
            out[66 + i * 2..68 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        out
    }

    const ROOT: u64 = NTFS_ROOT_RECORD;

    fn std_info(dos_attrs: u32) -> Vec<u8> {
        resident_attr(
            ATTR_STANDARD_INFO,
            &standard_info_payload(1_700_000_000, dos_attrs),
        )
    }

    fn named(parent: u64, namespace: u8, name: &str) -> Vec<u8> {
        resident_attr(ATTR_FILE_NAME, &file_name_payload(parent, namespace, name))
    }

    fn reparse(tag: u32) -> Vec<u8> {
        let mut payload = tag.to_le_bytes().to_vec();
        payload.resize(16, 0);
        resident_attr(ATTR_REPARSE_POINT, &payload)
    }

    fn extents_attr(vcn: u64, runs: &[u8]) -> Vec<u8> {
        let mut out = non_resident_data_attr(0, 0);
        out.resize((64 + runs.len() + 1).div_ceil(8) * 8, 0);
        let len = out.len() as u32;
        out[4..8].copy_from_slice(&len.to_le_bytes());
        out[16..24].copy_from_slice(&vcn.to_le_bytes());
        out[32..34].copy_from_slice(&64u16.to_le_bytes());
        out[64..64 + runs.len()].copy_from_slice(runs);
        out
    }

    fn extends(mut raw: Vec<u8>, base: u64) -> Vec<u8> {
        raw[32..40].copy_from_slice(&(base | 1 << 48).to_le_bytes());
        raw
    }

    fn record(number: u64, flags: u16, attrs: &[Vec<u8>]) -> MftRecord {
        slot(number, build_mft_record(flags, 1, attrs, 7))
    }

    fn slot(number: u64, mut raw: Vec<u8>) -> MftRecord {
        match parse_mft_record(&mut raw, number) {
            MftSlot::Record(record) => record,
            other => panic!("record {number}: {other:?}"),
        }
    }

    fn populate(records: &[MftRecord], excluded: &Excluder<'_>) -> (Tree, MftPopulateStats) {
        let mut tree = Tree::new();
        let root = tree.root_id;
        let stats = populate_tree_from_mft(
            &mut tree,
            (root, std::path::Path::new("root")),
            records,
            0xAABB_CCDD,
            true,
            excluded,
        );
        (tree, stats)
    }

    const FILE: u16 = MFT_FLAG_IN_USE;
    const DIR: u16 = MFT_FLAG_IN_USE | MFT_FLAG_DIRECTORY;

    #[test]
    fn a_tree_holds_folders_links_and_each_hard_link_once() {
        let records = [
            record(
                30,
                DIR,
                &[
                    std_info(0),
                    named(ROOT, 1, "Projects"),
                    named(ROOT, 2, "PROJEC~1"),
                ],
            ),
            record(
                31,
                FILE,
                &[
                    std_info(0),
                    named(30, 1, "win32.dll"),
                    named(ROOT, 1, "win32-link.dll"),
                    non_resident_data_attr(65536, 50000),
                ],
            ),
            record(
                33,
                DIR,
                &[
                    std_info(FILE_ATTR_REPARSE_POINT),
                    named(ROOT, 1, "Documents and Settings"),
                    reparse(0xA000_0003),
                ],
            ),
        ];

        let (tree, stats) = populate(&records, &|_, _| false);

        assert_eq!(
            (stats.dirs, stats.files, stats.hardlinks, stats.symlinks),
            (1, 2, 1, 1)
        );
        assert_eq!(tree.total_allocated, 65536);
        assert_eq!(tree.total_logical, 100_000);
    }

    #[test]
    fn a_short_name_alias_is_not_a_hard_link() {
        let file = record(
            31,
            FILE,
            &[
                std_info(0),
                named(ROOT, 1, "long name.txt"),
                named(ROOT, 2, "LONGNA~1.TXT"),
                non_resident_data_attr(4096, 10),
            ],
        );

        let (_, stats) = populate(&[file], &|_, _| false);

        assert_eq!((stats.files, stats.hardlinks), (1, 0));
    }

    #[test]
    fn a_compressed_stream_reports_what_it_occupies() {
        let mut data = non_resident_data_attr(1 << 20, 1_000_000);
        data.resize(80, 0);
        data[4..8].copy_from_slice(&80u32.to_le_bytes());
        data[12..14].copy_from_slice(&0x8000u16.to_le_bytes());
        data[32..34].copy_from_slice(&72u16.to_le_bytes());
        data[64..72].copy_from_slice(&8192u64.to_le_bytes());

        let file = record(31, FILE, &[std_info(0), named(ROOT, 1, "sparse"), data]);

        assert_eq!(
            (file.logical_size(), file.allocated_size()),
            (1_000_000, 8192)
        );
    }

    #[test]
    fn a_file_windows_compressed_is_a_file_sized_by_its_hidden_stream() {
        let name: Vec<u8> = WOF_STREAM
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut stream = non_resident_data_attr(12288, 11000);
        stream[9] = WOF_STREAM.len() as u8;
        stream[10..12].copy_from_slice(&64u16.to_le_bytes());
        stream.extend(name);
        stream.resize(stream.len().div_ceil(8) * 8, 0);
        let len = stream.len() as u32;
        stream[4..8].copy_from_slice(&len.to_le_bytes());

        let file = record(
            31,
            FILE,
            &[
                std_info(FILE_ATTR_REPARSE_POINT),
                named(ROOT, 1, "notepad.exe"),
                non_resident_data_attr(0, 200_000),
                stream,
                reparse(REPARSE_TAG_WOF),
            ],
        );

        assert!(!file.is_link() && !file.is_placeholder());
        assert_eq!(
            (file.logical_size(), file.allocated_size()),
            (200_000, 12288)
        );
    }

    #[test]
    fn cloud_folders_are_entered_and_online_only_files_take_no_space() {
        let folder = record(
            30,
            DIR,
            &[
                std_info(FILE_ATTR_REPARSE_POINT),
                named(ROOT, 1, "OneDrive"),
                reparse(0x9000_601A),
            ],
        );
        let online = record(
            31,
            FILE,
            &[
                std_info(FILE_ATTR_REPARSE_POINT),
                named(30, 1, "cloud.mkv"),
                non_resident_data_attr(0, 1_000_000),
                reparse(0x9000_701A),
            ],
        );

        let (tree, stats) = populate(&[folder, online], &|_, _| false);

        assert_eq!((stats.dirs, stats.placeholders, stats.symlinks), (1, 1, 0));
        assert_eq!((tree.total_logical, tree.total_allocated), (1_000_000, 0));
    }

    #[test]
    fn a_file_with_extended_attributes_is_not_online_only() {
        let file = record(
            31,
            FILE,
            &[
                std_info(0x0004_0020),
                named(ROOT, 1, "ntdll.dll"),
                non_resident_data_attr(8192, 5000),
            ],
        );

        assert!(!file.is_placeholder());
    }

    #[test]
    fn attributes_in_extension_records_reach_their_file() {
        let merged = merge_extensions(vec![
            record(31, FILE, &[std_info(0), named(ROOT, 1, "disk.vhdx")]),
            slot(
                40,
                extends(
                    build_mft_record(FILE, 0, &[non_resident_data_attr(8192, 5000)], 7),
                    31,
                ),
            ),
            slot(
                41,
                extends(build_mft_record(FILE, 0, &[named(ROOT, 1, "link")], 7), 31),
            ),
        ]);

        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].allocated_size(), 8192);
        assert_eq!(merged[0].listed_names().count(), 2);
    }

    #[test]
    fn names_keep_lone_surrogates() {
        assert_eq!(wtf8(&[[0x41, 0], [0x00, 0xD8]]), b"A\xED\xA0\x80");
        assert_eq!(wtf8(&[[0x3D, 0xD8], [0x00, 0xDE]]), "\u{1F600}".as_bytes());
    }

    #[test]
    fn excluded_folders_are_left_out_with_their_contents() {
        let records = [
            record(30, DIR, &[std_info(0), named(ROOT, 1, "keep")]),
            record(31, DIR, &[std_info(0), named(30, 1, "skip")]),
            record(32, FILE, &[std_info(0), named(31, 1, "inside.bin")]),
            record(33, FILE, &[std_info(0), named(30, 1, "beside.bin")]),
        ];
        let skipped = std::path::Path::new("root").join("keep").join("skip");

        let (_, stats) = populate(&records, &|folder, name| match name {
            None => true,
            Some(name) => folder.join(std::str::from_utf8(name).unwrap()) == skipped,
        });

        assert_eq!((stats.dirs, stats.files, stats.excluded_entries), (1, 1, 1));
    }

    const CLUSTER: usize = 4096;

    /// An MFT of 12 records in three pieces. Record 0 locates the first two;
    /// the third is only named by an extension record in the second piece.
    fn fragmented_disk(third_piece_is_named: bool) -> Vec<u8> {
        let mut table = vec![vec![0u8; 1024]; 12];
        table[0] = build_mft_record(
            FILE,
            1,
            &[std_info(0), extents_attr(0, &[0x11, 1, 2, 0x11, 1, 5])],
            7,
        );
        if third_piece_is_named {
            table[5] = extends(
                build_mft_record(FILE, 0, &[extents_attr(2, &[0x11, 1, 4])], 7),
                0,
            );
        }
        for (number, name) in [(1, "first"), (6, "second"), (11, "third")] {
            table[number] = build_mft_record(FILE, 1, &[std_info(0), named(ROOT, 1, name)], 7);
        }
        let mut disk = vec![0u8; CLUSTER * 8];
        for (piece, cluster) in [2, 7, 4].into_iter().enumerate() {
            let bytes = table[piece * 4..piece * 4 + 4].concat();
            disk[cluster * CLUSTER..(cluster + 1) * CLUSTER].copy_from_slice(&bytes);
        }
        disk
    }

    fn read_disk(disk: &[u8]) -> Option<Vec<MftRecord>> {
        let geometry = MftGeometry {
            record_size: 1024,
            cluster_size: CLUSTER as u64,
            start: 2 * CLUSTER as u64,
            len: 12 * 1024,
        };
        read_mft(
            geometry,
            &mut |at, buf| {
                let at = at as usize;
                buf.copy_from_slice(&disk[at..at + buf.len()]);
                Ok(())
            },
            &|| false,
        )
    }

    #[test]
    fn a_table_in_pieces_is_read_whole_and_numbered_in_order() {
        let records = read_disk(&fragmented_disk(true)).expect("every piece is located");

        let found: Vec<(u64, &[u8])> = records
            .iter()
            .flat_map(|record| {
                record
                    .listed_names()
                    .map(|name| (record.record_number, name.name.as_slice()))
            })
            .collect();
        assert_eq!(
            found,
            [
                (1, b"first".as_slice()),
                (6, b"second".as_slice()),
                (11, b"third".as_slice())
            ]
        );
    }

    #[test]
    fn a_cloud_folder_whose_reparse_data_lies_outside_its_record_is_entered() {
        let mut outside = extents_attr(0, &[0x11, 1, 6]);
        outside[0..4].copy_from_slice(&ATTR_REPARSE_POINT.to_le_bytes());
        let folder = build_mft_record(
            DIR,
            1,
            &[
                std_info(FILE_ATTR_REPARSE_POINT),
                named(ROOT, 1, "OneDrive"),
                outside,
            ],
            7,
        );
        let mut disk = fragmented_disk(true);
        disk[2 * CLUSTER + 1024..2 * CLUSTER + 2048].copy_from_slice(&folder);
        disk[6 * CLUSTER..6 * CLUSTER + 4].copy_from_slice(&0x9000_601Au32.to_le_bytes());

        let records = read_disk(&disk).unwrap();

        let folder = records.iter().find(|record| record.record_number == 1);
        assert!(!folder.unwrap().is_link());
    }

    #[test]
    fn a_table_with_an_unlocated_piece_is_refused() {
        assert!(read_disk(&fragmented_disk(false)).is_none());
    }

    #[test]
    fn a_table_with_a_torn_record_is_refused() {
        let mut disk = fragmented_disk(true);
        disk[2 * CLUSTER + 1024 + 510] ^= 0xFF;

        assert!(read_disk(&disk).is_none());
    }
}
