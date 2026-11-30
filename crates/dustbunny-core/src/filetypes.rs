//! File-type classification.
//!
//! A history record keeps no tree, so the only way a comparison can say where
//! the space sits is a per-type total recorded with the run. Classification is
//! by extension: it has to be cheap enough to run over every entry of a whole
//! volume scan.

use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileType {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Code,
    Binary,
    Other,
}

impl FileType {
    pub const ALL: [FileType; 8] = [
        FileType::Image,
        FileType::Video,
        FileType::Audio,
        FileType::Document,
        FileType::Archive,
        FileType::Code,
        FileType::Binary,
        FileType::Other,
    ];

    pub fn index(self) -> usize {
        match self {
            FileType::Image => 0,
            FileType::Video => 1,
            FileType::Audio => 2,
            FileType::Document => 3,
            FileType::Archive => 4,
            FileType::Code => 5,
            FileType::Binary => 6,
            FileType::Other => 7,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FileType::Image => "image",
            FileType::Video => "video",
            FileType::Audio => "audio",
            FileType::Document => "document",
            FileType::Archive => "archive",
            FileType::Code => "code",
            FileType::Binary => "binary",
            FileType::Other => "other",
        }
    }
}

/// Longer than any extension below; anything longer is not classified.
const MAX_EXTENSION: usize = 12;

/// Classify a lowercase (or mixed-case) extension without a leading dot.
pub fn classify_extension(extension: &str) -> FileType {
    if extension.is_empty() || extension.len() > MAX_EXTENSION || !extension.is_ascii() {
        return FileType::Other;
    }
    let mut lowered = [0u8; MAX_EXTENSION];
    for (slot, byte) in lowered.iter_mut().zip(extension.bytes()) {
        *slot = byte.to_ascii_lowercase();
    }
    let Ok(extension) = std::str::from_utf8(&lowered[..extension.len()]) else {
        return FileType::Other;
    };
    match extension {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "webp"
        | "avif" | "svg" | "ico" | "raw" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf"
        | "orf" | "rw2" | "srw" | "pef" | "psd" | "ai" | "sketch" => FileType::Image,
        "mp4" | "m4v" | "mov" | "avi" | "mkv" | "webm" | "wmv" | "flv" | "mpg" | "mpeg"
        | "m2ts" | "mts" | "3gp" | "ogv" => FileType::Video,
        "mp3" | "wav" | "m4a" | "m4b" | "aac" | "flac" | "ogg" | "opus" | "aiff" | "aif"
        | "wma" | "alac" | "mid" | "midi" => FileType::Audio,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" | "csv"
        | "tsv" | "pages" | "numbers" | "key" | "epub" | "mobi" | "odt" | "ods" | "odp" => {
            FileType::Document
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "tbz" | "txz"
        | "dmg" | "iso" | "pkg" | "deb" | "rpm" | "cab" => FileType::Archive,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "py" | "pyc" | "rs" | "go" | "java"
        | "kt" | "kts" | "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" | "rb" | "php" | "cs" | "csx"
        | "swift" | "sql" | "json" | "json5" | "yaml" | "yml" | "toml" | "xml" | "html" | "htm"
        | "css" | "scss" | "sass" | "less" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat"
        | "lua" | "pl" | "jl" | "dart" | "vue" | "svelte" | "ipynb" | "lock" | "gradle" => {
            FileType::Code
        }
        "exe" | "dll" | "so" | "dylib" | "a" | "lib" | "o" | "obj" | "bin" | "wasm" | "jar"
        | "class" | "appx" | "msi" | "apk" | "app" | "rlib" | "node" => FileType::Binary,
        _ => FileType::Other,
    }
}

/// Classify an entry name by its extension, ignoring case.
pub fn classify(name: &[u8]) -> FileType {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return FileType::Other;
    };
    let Ok(extension) = std::str::from_utf8(&name[dot + 1..]) else {
        return FileType::Other;
    };
    classify_extension(extension)
}

const MAX_EXTRACTED_EXTENSION: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ExtKey {
    len: u8,
    bytes: [u8; MAX_EXTRACTED_EXTENSION],
}

impl ExtKey {
    const EMPTY: Self = Self {
        len: 0,
        bytes: [0u8; MAX_EXTRACTED_EXTENSION],
    };

    fn from_name(name: &[u8]) -> Self {
        let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
            return Self::EMPTY;
        };
        if dot == 0 {
            return Self::EMPTY;
        }
        let ext = &name[dot + 1..];
        if ext.is_empty() || ext.len() > MAX_EXTRACTED_EXTENSION || !ext.is_ascii() {
            return Self::EMPTY;
        }
        let mut bytes = [0u8; MAX_EXTRACTED_EXTENSION];
        for (slot, &b) in bytes.iter_mut().zip(ext.iter()) {
            *slot = b.to_ascii_lowercase();
        }
        Self {
            len: ext.len() as u8,
            bytes,
        }
    }

    fn as_str(&self) -> &str {
        // SAFETY: `from_name` only populates ASCII bytes.
        std::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

impl std::hash::Hash for ExtKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write(&self.bytes[..self.len as usize]);
    }
}

#[derive(Default)]
struct FnvHasher(u64);

impl std::hash::Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut hash = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325
        } else {
            self.0
        };
        for &byte in bytes {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }
}

#[derive(Default, Clone, Copy)]
struct FnvBuildHasher;

impl std::hash::BuildHasher for FnvBuildHasher {
    type Hasher = FnvHasher;

    fn build_hasher(&self) -> Self::Hasher {
        FnvHasher(0xcbf2_9ce4_8422_2325)
    }
}

/// Extract a lowercase extension without its leading dot. Dotfiles without a
/// secondary extension (such as `.gitignore`) and extensionless names return
/// `None`.
pub fn extract_extension(name: &[u8]) -> Option<String> {
    let key = ExtKey::from_name(name);
    if key.len == 0 {
        None
    } else {
        Some(key.as_str().to_owned())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtensionStat {
    /// Lowercase extension without leading dot, or empty string for
    /// extensionless files.
    pub ext: String,
    pub file_type: FileType,
    pub allocated: u64,
    pub logical: u64,
    pub files: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtensionBreakdown {
    pub focus_id: NodeId,
    pub total_allocated: u64,
    pub total_logical: u64,
    pub total_files: u64,
    pub entries: Vec<ExtensionStat>,
    pub truncated: bool,
}

/// Aggregate file bytes and counts by extension inside `focus_id`'s live
/// subtree.
pub fn summarize_extensions(
    tree: &Tree,
    focus_id: NodeId,
    by_logical: bool,
    limit: usize,
) -> ExtensionBreakdown {
    let mut totals: HashMap<ExtKey, (FileType, u64, u64, u64), FnvBuildHasher> =
        HashMap::with_capacity_and_hasher(128, FnvBuildHasher);
    let mut total_allocated = 0u64;
    let mut total_logical = 0u64;
    let mut total_files = 0u64;

    let mut stack = vec![focus_id];
    while let Some(id) = stack.pop() {
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        if node.kind == EntryKind::Directory {
            for &child in tree.children(id) {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
            continue;
        }
        total_allocated = total_allocated.saturating_add(node.allocated);
        total_logical = total_logical.saturating_add(node.size);
        total_files = total_files.saturating_add(1);
        let name = tree.name_bytes(id);
        let ext = ExtKey::from_name(name);
        let entry = totals
            .entry(ext)
            .or_insert_with(|| (classify_extension(ext.as_str()), 0, 0, 0));
        entry.1 = entry.1.saturating_add(node.allocated);
        entry.2 = entry.2.saturating_add(node.size);
        entry.3 = entry.3.saturating_add(1);
    }

    let mut entries: Vec<ExtensionStat> = totals
        .into_iter()
        .map(
            |(ext, (file_type, allocated, logical, files))| ExtensionStat {
                ext: ext.as_str().to_owned(),
                file_type,
                allocated,
                logical,
                files,
            },
        )
        .collect();

    entries.sort_by(|left, right| {
        let left_key = if by_logical {
            left.logical
        } else {
            left.allocated
        };
        let right_key = if by_logical {
            right.logical
        } else {
            right.allocated
        };
        right_key
            .cmp(&left_key)
            .then_with(|| right.files.cmp(&left.files))
            .then_with(|| left.ext.cmp(&right.ext))
    });

    let limit = limit.clamp(1, 500);
    let truncated = entries.len() > limit;
    entries.truncate(limit);

    ExtensionBreakdown {
        focus_id,
        total_allocated,
        total_logical,
        total_files,
        entries,
        truncated,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ExtSubtreeTotals {
    pub allocated: u64,
    pub logical: u64,
    pub files: u32,
    pub dirs: u32,
}

/// Compute matching byte and count roll-ups per node inside `focus_id`'s
/// subtree for a single extension (`""` matches extensionless files).
/// Only nodes that match or contain at least one matching file appear in the
/// returned map.
pub fn compute_ext_subtree_totals(
    tree: &Tree,
    focus_id: NodeId,
    target_ext: &str,
) -> HashMap<NodeId, ExtSubtreeTotals> {
    let target = target_ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let mut order: Vec<NodeId> = Vec::new();
    let mut stack = vec![focus_id];
    while let Some(id) = stack.pop() {
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        order.push(id);
        if node.kind == EntryKind::Directory {
            for &child in tree.children(id) {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
        }
    }

    let mut matched: HashMap<NodeId, ExtSubtreeTotals> = HashMap::new();
    for id in order.into_iter().rev() {
        let node = &tree.nodes[id as usize];
        if node.kind == EntryKind::Directory {
            let mut totals = ExtSubtreeTotals::default();
            for &child in tree.children(id) {
                if let Some(&child_totals) = matched.get(&child) {
                    totals.allocated = totals.allocated.saturating_add(child_totals.allocated);
                    totals.logical = totals.logical.saturating_add(child_totals.logical);
                    totals.files = totals.files.saturating_add(child_totals.files);
                    if tree.nodes[child as usize].kind == EntryKind::Directory {
                        totals.dirs = totals
                            .dirs
                            .saturating_add(1)
                            .saturating_add(child_totals.dirs);
                    }
                }
            }
            if totals.files > 0 {
                matched.insert(id, totals);
            }
        } else {
            let ext = ExtKey::from_name(tree.name_bytes(id));
            if ext.as_str() == target {
                matched.insert(
                    id,
                    ExtSubtreeTotals {
                        allocated: node.allocated,
                        logical: node.size,
                        files: 1,
                        dirs: 0,
                    },
                );
            }
        }
    }
    matched
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtensionFileRow {
    pub id: NodeId,
    pub parent_id: NodeId,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub file_type: FileType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtensionFilesPage {
    pub focus_id: NodeId,
    pub ext: String,
    pub total: usize,
    pub total_allocated: u64,
    pub total_logical: u64,
    pub offset: usize,
    pub has_more: bool,
    pub rows: Vec<ExtensionFileRow>,
}

/// Every matching file of one extension in display order, with the totals of
/// the whole match. Computed once per query so later pages only slice it.
#[derive(Clone, Debug, Default)]
pub struct ExtensionFileIds {
    pub ext: String,
    pub ids: Vec<NodeId>,
    pub total_allocated: u64,
    pub total_logical: u64,
}

/// Collect and order the files for `target_ext` inside `focus_id`'s live
/// subtree (`""` matches extensionless files).
pub fn extension_file_ids(
    tree: &Tree,
    focus_id: NodeId,
    target_ext: &str,
    sort: &str,
    by_logical: bool,
    filter: Option<&str>,
    posix: bool,
) -> ExtensionFileIds {
    let target = target_ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let needle = filter
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase());

    let mut matched: Vec<NodeId> = Vec::new();
    let mut total_allocated = 0u64;
    let mut total_logical = 0u64;
    let mut stack = vec![focus_id];
    while let Some(id) = stack.pop() {
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        if node.kind == EntryKind::Directory {
            for &child in tree.children(id) {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
            continue;
        }
        if ExtKey::from_name(tree.name_bytes(id)).as_str() != target {
            continue;
        }
        if let Some(ref needle) = needle {
            let path_lower = tree.display_path_for(id, posix).to_ascii_lowercase();
            if !path_lower.contains(needle) {
                continue;
            }
        }
        total_allocated = total_allocated.saturating_add(node.allocated);
        total_logical = total_logical.saturating_add(node.size);
        matched.push(id);
    }

    let bytes = |id: NodeId| {
        let node = &tree.nodes[id as usize];
        if by_logical {
            node.size
        } else {
            node.allocated
        }
    };
    match sort {
        "name" => matched.sort_by_cached_key(|&id| {
            (
                tree.name_bytes(id).to_ascii_lowercase(),
                std::cmp::Reverse(bytes(id)),
            )
        }),
        "mtime" => matched.sort_unstable_by(|&left, &right| {
            let a = &tree.nodes[left as usize];
            let b = &tree.nodes[right as usize];
            b.mtime
                .cmp(&a.mtime)
                .then_with(|| b.allocated.cmp(&a.allocated))
                .then_with(|| left.cmp(&right))
        }),
        _ => matched.sort_unstable_by(|&left, &right| {
            bytes(right)
                .cmp(&bytes(left))
                .then_with(|| tree.name_bytes(left).cmp(tree.name_bytes(right)))
                .then_with(|| left.cmp(&right))
        }),
    }

    ExtensionFileIds {
        ext: target,
        ids: matched,
        total_allocated,
        total_logical,
    }
}

/// One page of an ordered match, with the rows built for that page only.
pub fn extension_files_page(
    tree: &Tree,
    focus_id: NodeId,
    matched: &ExtensionFileIds,
    offset: usize,
    limit: usize,
    posix: bool,
) -> ExtensionFilesPage {
    let total = matched.ids.len();
    let limit = limit.clamp(1, 500);
    let end = offset.saturating_add(limit).min(total);
    let rows = if offset >= total {
        Vec::new()
    } else {
        matched.ids[offset..end]
            .iter()
            .filter(|&&id| tree.nodes.get(id as usize).is_some_and(|node| !node.dead))
            .map(|&id| {
                let node = &tree.nodes[id as usize];
                ExtensionFileRow {
                    id,
                    parent_id: node.parent,
                    name: tree.name(id),
                    path: tree.display_path_for(id, posix),
                    size: node.size,
                    allocated: node.allocated,
                    mtime: node.mtime,
                    file_type: classify(tree.name_bytes(id)),
                }
            })
            .collect()
    };

    ExtensionFilesPage {
        focus_id,
        ext: matched.ext.clone(),
        total,
        total_allocated: matched.total_allocated,
        total_logical: matched.total_logical,
        offset,
        has_more: end < total,
        rows,
    }
}

/// List matching files for `target_ext` inside `focus_id`'s live subtree,
/// sorted and paginated for the extension inspector.
#[allow(clippy::too_many_arguments)]
pub fn list_extension_files(
    tree: &Tree,
    focus_id: NodeId,
    target_ext: &str,
    sort: &str,
    by_logical: bool,
    offset: usize,
    limit: usize,
    filter: Option<&str>,
    posix: bool,
) -> ExtensionFilesPage {
    let matched = extension_file_ids(tree, focus_id, target_ext, sort, by_logical, filter, posix);
    extension_files_page(tree, focus_id, &matched, offset, limit, posix)
}

#[derive(Clone, Debug)]
pub struct ExtensionGroupFiles {
    pub ext: String,
    pub file_type: FileType,
    pub allocated: u64,
    pub logical: u64,
    /// Every file in the group, whether or not it is in `files`.
    pub file_count: u64,
    /// The group's largest files, largest first, at most `top` of them.
    pub files: Vec<NodeId>,
}

struct GroupBuilder {
    file_type: FileType,
    allocated: u64,
    logical: u64,
    file_count: u64,
    candidates: Vec<(u64, NodeId)>,
    /// Once the candidates have been cut to `top`, nothing smaller can enter.
    floor: Option<u64>,
}

fn largest_first(tree: &Tree, left: &(u64, NodeId), right: &(u64, NodeId)) -> std::cmp::Ordering {
    right
        .0
        .cmp(&left.0)
        .then_with(|| tree.name_bytes(left.1).cmp(tree.name_bytes(right.1)))
        .then_with(|| left.1.cmp(&right.1))
}

impl GroupBuilder {
    fn keep_top(&mut self, tree: &Tree, top: usize) {
        self.candidates
            .sort_unstable_by(|left, right| largest_first(tree, left, right));
        self.candidates.truncate(top);
        if self.candidates.len() == top {
            self.floor = self.candidates.last().map(|(bytes, _)| *bytes);
        }
    }
}

/// Group all live files under `focus_id` by lowercase extension (empty string
/// for extensionless files), largest group first, keeping each group's `top`
/// largest files (ties by name).
pub fn group_files_by_extension(
    tree: &Tree,
    focus_id: NodeId,
    by_logical: bool,
    top: usize,
) -> Vec<ExtensionGroupFiles> {
    let spill = top.saturating_mul(2).max(64);
    let mut by_ext: HashMap<ExtKey, GroupBuilder, FnvBuildHasher> =
        HashMap::with_capacity_and_hasher(128, FnvBuildHasher);
    let mut stack = vec![focus_id];
    while let Some(id) = stack.pop() {
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        if node.kind == EntryKind::Directory {
            for &child in tree.children(id) {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
            continue;
        }
        let ext = ExtKey::from_name(tree.name_bytes(id));
        let group = by_ext.entry(ext).or_insert_with(|| GroupBuilder {
            file_type: classify_extension(ext.as_str()),
            allocated: 0,
            logical: 0,
            file_count: 0,
            candidates: Vec::new(),
            floor: None,
        });
        group.allocated = group.allocated.saturating_add(node.allocated);
        group.logical = group.logical.saturating_add(node.size);
        group.file_count += 1;
        if top == 0 {
            continue;
        }
        let bytes = if by_logical {
            node.size
        } else {
            node.allocated
        };
        if group.floor.is_some_and(|floor| bytes < floor) {
            continue;
        }
        group.candidates.push((bytes, id));
        if group.candidates.len() >= spill {
            group.keep_top(tree, top);
        }
    }

    let mut groups: Vec<ExtensionGroupFiles> = by_ext
        .into_iter()
        .map(|(ext, mut group)| {
            group.keep_top(tree, top);
            ExtensionGroupFiles {
                ext: ext.as_str().to_owned(),
                file_type: group.file_type,
                allocated: group.allocated,
                logical: group.logical,
                file_count: group.file_count,
                files: group.candidates.into_iter().map(|(_, id)| id).collect(),
            }
        })
        .collect();
    groups.sort_by(|left, right| {
        let left_key = if by_logical {
            left.logical
        } else {
            left.allocated
        };
        let right_key = if by_logical {
            right.logical
        } else {
            right.allocated
        };
        right_key
            .cmp(&left_key)
            .then_with(|| right.file_count.cmp(&left.file_count))
            .then_with(|| left.ext.cmp(&right.ext))
    });
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension_ignoring_case() {
        assert_eq!(classify(b"holiday.JPG"), FileType::Image);
        assert_eq!(classify(b"clip.Mp4"), FileType::Video);
        assert_eq!(classify(b"report.tar.gz"), FileType::Archive);
        assert_eq!(classify(b"main.rs"), FileType::Code);
        assert_eq!(classify(b"setup.dmg"), FileType::Archive);
        assert_eq!(classify(b"libsqlite.dylib"), FileType::Binary);
    }

    #[test]
    fn leaves_ambiguous_names_alone() {
        assert_eq!(classify(b"README"), FileType::Other);
        assert_eq!(classify(b".gitignore"), FileType::Other);
        assert_eq!(classify(b"trailing."), FileType::Other);
        assert_eq!(classify(b"weird.\xFF\xFE"), FileType::Other);
        assert_eq!(classify(b"long.abcdefghijklmnop"), FileType::Other);
        // The last dot wins, as file managers show it.
        assert_eq!(classify(b"archive.zip.txt"), FileType::Document);
    }

    #[test]
    fn summarizes_extensions_and_computes_subtree_matches() {
        use crate::tree::NewEntry;
        use std::path::Path;

        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/ext-test"), 0, 0, 0);
        let videos = tree
            .insert_entry(
                root,
                NewEntry {
                    name: b"Videos".to_vec(),
                    kind: EntryKind::Directory,
                    size: 0,
                    allocated: 0,
                    mtime: 0,
                    flags: 0,
                },
            )
            .unwrap();
        let clip = tree
            .insert_entry(
                videos,
                NewEntry {
                    name: b"movie.MP4".to_vec(),
                    kind: EntryKind::File,
                    size: 1000,
                    allocated: 4096,
                    mtime: 0,
                    flags: 0,
                },
            )
            .unwrap();
        tree.insert_entry(
            root,
            NewEntry {
                name: b".gitignore".to_vec(),
                kind: EntryKind::File,
                size: 50,
                allocated: 512,
                mtime: 0,
                flags: 0,
            },
        );
        tree.insert_entry(
            root,
            NewEntry {
                name: b"README".to_vec(),
                kind: EntryKind::File,
                size: 100,
                allocated: 512,
                mtime: 0,
                flags: 0,
            },
        );

        let breakdown = summarize_extensions(&tree, root, false, 100);
        assert_eq!(breakdown.total_files, 3);
        assert_eq!(breakdown.total_allocated, 4096 + 512 + 512);
        assert_eq!(breakdown.entries.len(), 2);
        assert_eq!(breakdown.entries[0].ext, "mp4");
        assert_eq!(breakdown.entries[0].file_type, FileType::Video);
        assert_eq!(breakdown.entries[0].allocated, 4096);
        assert_eq!(breakdown.entries[1].ext, "");
        assert_eq!(breakdown.entries[1].files, 2);

        let matches = compute_ext_subtree_totals(&tree, root, ".mp4");
        assert_eq!(matches.get(&clip).map(|t| t.allocated), Some(4096));
        assert_eq!(matches.get(&videos).map(|t| t.files), Some(1));
        assert_eq!(matches.get(&root).map(|t| t.allocated), Some(4096));

        let page = list_extension_files(&tree, root, "mp4", "size", false, 0, 50, None, false);
        assert_eq!(page.total, 1);
        assert_eq!(page.rows[0].id, clip);
        assert_eq!(page.rows[0].parent_id, videos);

        let groups = group_files_by_extension(&tree, root, false, 10);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].ext, "mp4");
        assert_eq!(groups[0].allocated, 4096);
        assert_eq!(groups[0].files, vec![clip]);
        assert_eq!(groups[1].ext, "");
        assert_eq!(groups[1].files.len(), 2);
        assert_eq!(groups[1].file_count, 2);
    }

    #[test]
    fn extension_groups_keep_the_largest_files_with_full_totals() {
        use crate::tree::NewEntry;
        let mut tree = Tree::new();
        let root = tree.add_scan_root(std::path::Path::new("/data"), 0, 0, 0);
        let mut expected = Vec::new();
        for index in 0..500u64 {
            let allocated = (index % 97) * 4096;
            let id = tree
                .insert_entry(
                    root,
                    NewEntry {
                        name: format!("file-{index:03}.log").into_bytes(),
                        kind: EntryKind::File,
                        size: allocated,
                        allocated,
                        mtime: 0,
                        flags: 0,
                    },
                )
                .unwrap();
            expected.push((allocated, format!("file-{index:03}.log"), id));
        }
        expected.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

        let groups = group_files_by_extension(&tree, root, false, 7);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(group.file_count, 500);
        assert_eq!(
            group.allocated,
            expected.iter().map(|(bytes, _, _)| bytes).sum::<u64>()
        );
        let top: Vec<NodeId> = expected.iter().take(7).map(|(_, _, id)| *id).collect();
        assert_eq!(group.files, top);

        let totals_only = group_files_by_extension(&tree, root, false, 0);
        assert!(totals_only[0].files.is_empty());
        assert_eq!(totals_only[0].file_count, 500);
    }
}
