//! Cleanup detection, safety checks, and deletion primitives.
//!
//! Category detection runs over a scan tree, so the UI can show exactly where
//! reclaimable space is. Execution always revalidates the real filesystem and
//! refuses paths outside the scan scope or in protected system locations.

use crate::error::{Error, Result};
use crate::filetypes::{FileType, classify as classify_file_type};
use crate::paths::OsBytes;
use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupCategory {
    DeveloperArtifacts,
    Caches,
    Logs,
    Temp,
    OldDownloads,
    OldFiles,
    Duplicates,
    LargeFiles,
    Trash,
}

impl CleanupCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeveloperArtifacts => "developer_artifacts",
            Self::Caches => "caches",
            Self::Logs => "logs",
            Self::Temp => "temp",
            Self::OldDownloads => "old_downloads",
            Self::OldFiles => "old_files",
            Self::Duplicates => "duplicates",
            Self::LargeFiles => "large_files",
            Self::Trash => "trash",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyLevel {
    Safe,
    Review,
    Risky,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupItem {
    pub node_id: NodeId,
    pub scan_id: String,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
    pub name: String,
    pub path: String,
    pub path_b64: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub is_dir: bool,
    pub file_type: FileType,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicate: Option<DuplicateInfo>,
}

/// Why an item is redundant. The kept copy is never listed as a duplicate
/// itself, so removing every reported copy still leaves one file behind.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DuplicateInfo {
    pub kept_name: String,
    pub kept_path: String,
    pub kept_node_id: NodeId,
    pub kept_allocated: u64,
    pub kept_mtime: i64,
    pub kept_file_type: FileType,
    pub copies: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategorySummary {
    pub category: CleanupCategory,
    pub label: String,
    pub count: usize,
    pub bytes: u64,
    pub safe_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupScan {
    pub scan_id: String,
    pub categories: Vec<CategorySummary>,
    pub items: Vec<CleanupItem>,
    pub truncated: bool,
    /// True when duplicate detection stopped at its hash budget or its own
    /// item cap, so the duplicates category is a subset of the real ones.
    #[serde(default)]
    pub duplicates_truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupPlanItem {
    pub node_id: NodeId,
    pub path: String,
    pub path_b64: String,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
    pub allocated: u64,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupPlan {
    pub token: String,
    pub scan_id: String,
    pub items: Vec<CleanupPlanItem>,
    pub total_allocated: u64,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupFailure {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupResult {
    pub token: String,
    pub removed: usize,
    pub failed: usize,
    pub bytes: u64,
    pub errors: Vec<CleanupFailure>,
    pub finished_at: String,
}

const MAX_CLEANUP_ITEMS: usize = 2500;
const LARGE_FILE_BYTES: u64 = 500 * 1024 * 1024;
const OLD_SECONDS: i64 = 30 * 24 * 60 * 60;
const OLD_FILE_SECONDS: i64 = 365 * 24 * 60 * 60;
const OLD_FILE_MIN_BYTES: u64 = 10 * 1024 * 1024;
const DUPLICATE_MIN_BYTES: u64 = 64 * 1024;
const DUPLICATE_MAX_FILES: usize = 4000;
const DUPLICATE_MAX_BYTES: u64 = 512 * 1024 * 1024;
const DUPLICATE_MAX_ITEMS: usize = 1000;
/// Duplicates are merged on top of the structural cap, so a scan that already
/// filled its item budget still surfaces its redundant copies.
const MAX_MERGED_CLEANUP_ITEMS: usize = MAX_CLEANUP_ITEMS + DUPLICATE_MAX_ITEMS;
const DEV_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".next",
    ".nuxt",
    ".gradle",
    ".m2",
    "DerivedData",
];
const CACHE_DIRS: &[&str] = &["Caches", ".cache", "Cache", "cache"];
const TEMP_DIRS: &[&str] = &["Temp", "temp", "tmp", ".tmp"];
const LOG_NAMES: &[&str] = &["log", "log.1", "log.old"];

/// State a directory passes down to its children while scanning.
///
/// A matched directory is never descended into, so only the `Downloads`
/// marker can be inherited; cache and temp markers cannot occur below a
/// visited node.
#[derive(Clone, Copy, Default)]
struct Descend {
    in_downloads: bool,
}

impl Descend {
    fn into_child(self, name: &[u8]) -> Self {
        Self {
            in_downloads: self.in_downloads || name == b"Downloads".as_slice(),
        }
    }
}

/// Detect cleanup candidates. The traversal stops at a matched directory so
/// category totals never double count its children.
pub fn scan_tree_for_cleanup(tree: &Tree, scan_id: &str) -> CleanupScan {
    let mut items = Vec::new();
    let mut categories: Vec<CategorySummary> = Vec::new();
    let mut truncated = false;
    let mut stack: Vec<(NodeId, Descend)> = tree
        .scan_roots()
        .into_iter()
        .map(|id| {
            let in_downloads = is_downloads_root(tree, id);
            (id, Descend { in_downloads })
        })
        .collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);

    while let Some((id, descend)) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            continue;
        }
        let name = tree.name_bytes(id);
        let age = now.saturating_sub(node.mtime);
        if !tree.is_root(id)
            && let Some((category, safety, reason)) =
                classify(name, descend, node.kind, node.allocated, age)
        {
            if items.len() < MAX_CLEANUP_ITEMS {
                items.push(CleanupItem {
                    node_id: id,
                    scan_id: scan_id.to_owned(),
                    category,
                    safety,
                    name: tree.name(id),
                    path_b64: encode_path(&tree.path(id)),
                    path: tree.display_path(id),
                    size: node.size,
                    allocated: node.allocated,
                    mtime: node.mtime,
                    is_dir: node.kind == EntryKind::Directory,
                    file_type: cleanup_file_type(tree.name_bytes(id), node.kind),
                    reason: reason.to_owned(),
                    duplicate: None,
                });
                if let Some(summary) = categories
                    .iter_mut()
                    .find(|summary| summary.category == category)
                {
                    summary.count += 1;
                    summary.bytes = summary.bytes.saturating_add(node.allocated);
                    if safety == SafetyLevel::Safe {
                        summary.safe_bytes = summary.safe_bytes.saturating_add(node.allocated);
                    }
                } else {
                    categories.push(CategorySummary {
                        category,
                        label: category_label(category).to_owned(),
                        count: 1,
                        bytes: node.allocated,
                        safe_bytes: if safety == SafetyLevel::Safe {
                            node.allocated
                        } else {
                            0
                        },
                    });
                }
            } else {
                truncated = true;
            }
            continue;
        }
        if node.kind == EntryKind::Directory {
            let child_descend = descend.into_child(name);
            for child in tree.children(id).iter().copied() {
                if !tree.nodes[child as usize].dead {
                    stack.push((child, child_descend));
                }
            }
        }
    }
    categories.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    CleanupScan {
        scan_id: scan_id.to_owned(),
        categories,
        items,
        truncated,
        duplicates_truncated: false,
    }
}

fn category_label(category: CleanupCategory) -> &'static str {
    match category {
        CleanupCategory::DeveloperArtifacts => "Developer artifacts",
        CleanupCategory::Caches => "Application caches",
        CleanupCategory::Logs => "Old logs",
        CleanupCategory::Temp => "Temporary files",
        CleanupCategory::OldDownloads => "Old downloads",
        CleanupCategory::OldFiles => "Old files",
        CleanupCategory::Duplicates => "Duplicate files",
        CleanupCategory::LargeFiles => "Large files",
        CleanupCategory::Trash => "Trash",
    }
}

fn classify(
    name: &[u8],
    descend: Descend,
    kind: EntryKind,
    allocated: u64,
    age_seconds: i64,
) -> Option<(CleanupCategory, SafetyLevel, &'static str)> {
    if kind == EntryKind::Directory {
        if is_trash_name(name) {
            return Some((
                CleanupCategory::Trash,
                SafetyLevel::Risky,
                "Emptying Trash permanently removes its contents.",
            ));
        }
        if is_named(name, DEV_DIRS) {
            return Some((
                CleanupCategory::DeveloperArtifacts,
                SafetyLevel::Review,
                "Build dependencies can be reinstalled, but this may require network access.",
            ));
        }
        if is_named(name, TEMP_DIRS) {
            return Some((
                CleanupCategory::Temp,
                SafetyLevel::Review,
                "Temporary files are usually safe, but another app may still be using them.",
            ));
        }
        if is_named(name, CACHE_DIRS) {
            return Some((
                CleanupCategory::Caches,
                SafetyLevel::Review,
                "Caches are rebuilt automatically, but app data may be lost if the app is running.",
            ));
        }
    } else {
        if descend.in_downloads && age_seconds > OLD_SECONDS {
            return Some((
                CleanupCategory::OldDownloads,
                SafetyLevel::Review,
                "This download is older than 30 days. Check it before removing.",
            ));
        }
        if age_seconds > OLD_SECONDS && has_log_name(name) {
            return Some((
                CleanupCategory::Logs,
                SafetyLevel::Safe,
                "This log is older than 30 days.",
            ));
        }
        if allocated >= OLD_FILE_MIN_BYTES && age_seconds > OLD_FILE_SECONDS {
            return Some((
                CleanupCategory::OldFiles,
                SafetyLevel::Review,
                "This file has not changed in over a year.",
            ));
        }
        if allocated >= LARGE_FILE_BYTES {
            return Some((
                CleanupCategory::LargeFiles,
                SafetyLevel::Review,
                "This is a large file. Review it before removing.",
            ));
        }
    }
    None
}

/// A scan root stores its whole path as the node name, so the inherited
/// `Downloads` marker has to look at the final path component.
fn is_downloads_root(tree: &Tree, id: NodeId) -> bool {
    tree.path(id)
        .file_name()
        .is_some_and(|name| name == OsStr::new("Downloads"))
}

fn cleanup_file_type(name: &[u8], kind: EntryKind) -> FileType {
    if kind == EntryKind::Directory {
        FileType::Other
    } else {
        classify_file_type(name)
    }
}

fn is_named(name: &[u8], candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| name == candidate.as_bytes())
}

fn is_trash_name(name: &[u8]) -> bool {
    name == b".Trash".as_slice()
        || name == b"Trash".as_slice()
        || name == b"$RECYCLE.BIN".as_slice()
}

/// Matches a `.log` extension or a whole name in `LOG_NAMES`, ignoring ASCII
/// case. The last byte is checked first so most files skip the name scan.
fn has_log_name(name: &[u8]) -> bool {
    let has_log_ext = name
        .last()
        .is_some_and(|last| last.eq_ignore_ascii_case(&b'g'))
        && name.len() >= 3
        && name[name.len() - 3..].eq_ignore_ascii_case(b"log")
        && (name.len() == 3 || name[name.len() - 4] == b'.');
    has_log_ext
        || LOG_NAMES
            .iter()
            .any(|candidate| name.eq_ignore_ascii_case(candidate.as_bytes()))
}

/// A regular file considered for duplicate detection. Collecting candidates
/// does not read file contents, so the caller can release the scan-tree lock
/// before hashing.
#[derive(Clone, Debug)]
pub struct DuplicateCandidate {
    pub node_id: NodeId,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
}

/// Caps for the content pass. Hashing is bounded so opening the cleanup panel
/// never turns into a full-disk read.
#[derive(Clone, Copy, Debug)]
pub struct DuplicateOptions {
    pub min_bytes: u64,
    pub max_files: usize,
    pub max_bytes: u64,
    pub max_items: usize,
}

impl Default for DuplicateOptions {
    fn default() -> Self {
        Self {
            min_bytes: DUPLICATE_MIN_BYTES,
            max_files: DUPLICATE_MAX_FILES,
            max_bytes: DUPLICATE_MAX_BYTES,
            max_items: DUPLICATE_MAX_ITEMS,
        }
    }
}

#[derive(Debug, Default)]
pub struct DuplicateScan {
    pub items: Vec<CleanupItem>,
    pub truncated: bool,
}

/// Files eligible for a content comparison. Matched cleanup directories such
/// as `node_modules` or `Caches` are skipped as a whole, because deleting the
/// directory already covers everything below it.
pub fn collect_duplicate_candidates(tree: &Tree, min_bytes: u64) -> Vec<DuplicateCandidate> {
    let mut candidates = Vec::new();
    let mut stack: Vec<NodeId> = tree.scan_roots();
    while let Some(id) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            continue;
        }
        if node.kind == EntryKind::Directory {
            if !tree.is_root(id)
                && classify(tree.name_bytes(id), Descend::default(), node.kind, 0, 0).is_some()
            {
                continue;
            }
            for child in tree.children(id).iter().copied() {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
            continue;
        }
        if node.kind != EntryKind::File || node.allocated == 0 || node.size < min_bytes {
            continue;
        }
        candidates.push(DuplicateCandidate {
            node_id: id,
            name: tree.name(id),
            path: tree.path(id),
            size: node.size,
            allocated: node.allocated,
            mtime: node.mtime,
        });
    }
    candidates
}

/// Compare file contents and report every copy except the oldest one in each
/// group. Sizes are only the first filter: a CRC pass narrows the candidates,
/// and a byte-for-byte check confirms each reported pair.
pub fn find_duplicates(
    candidates: Vec<DuplicateCandidate>,
    scan_id: &str,
    options: &DuplicateOptions,
) -> DuplicateScan {
    let mut by_size: HashMap<u64, Vec<DuplicateCandidate>> = HashMap::new();
    for candidate in candidates {
        if candidate.size < options.min_bytes || candidate.allocated == 0 {
            continue;
        }
        by_size.entry(candidate.size).or_default().push(candidate);
    }
    let mut groups: Vec<(u64, Vec<DuplicateCandidate>)> = by_size
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .collect();
    for (_, files) in &mut groups {
        files.sort_by(|left, right| left.path.cmp(&right.path));
    }
    groups.sort_by(|(left_size, left), (right_size, right)| {
        let left_savings = (left.len() as u64 - 1).saturating_mul(*left_size);
        let right_savings = (right.len() as u64 - 1).saturating_mul(*right_size);
        right_savings
            .cmp(&left_savings)
            .then_with(|| right.len().cmp(&left.len()))
            .then_with(|| right_size.cmp(left_size))
            .then_with(|| left[0].path.cmp(&right[0].path))
    });

    let mut items = Vec::new();
    let mut truncated = false;
    let mut hashed_files = 0usize;
    let mut hashed_bytes = 0u64;

    'groups: for (_, files) in groups {
        if items.len() >= options.max_items {
            truncated = true;
            break;
        }
        let remaining_bytes = options.max_bytes.saturating_sub(hashed_bytes);
        let remaining_files = options.max_files.saturating_sub(hashed_files);
        let file_size = files[0].size.max(1);
        let budget_files = usize::try_from(remaining_bytes / file_size).unwrap_or(usize::MAX);
        let available = files.len().min(remaining_files).min(budget_files);
        if available < 2 {
            truncated = true;
            continue;
        }
        if available < files.len() {
            truncated = true;
        }

        let mut buckets: HashMap<u32, Vec<DuplicateCandidate>> = HashMap::new();
        for file in files.into_iter().take(available) {
            let hash = hash_file(&file.path);
            hashed_files += 1;
            hashed_bytes = hashed_bytes.saturating_add(file_size);
            if let Ok(hash) = hash {
                buckets.entry(hash).or_default().push(file);
            }
        }
        let mut buckets: Vec<Vec<DuplicateCandidate>> = buckets.into_values().collect();
        buckets.sort_by(|left, right| left[0].path.cmp(&right[0].path));
        for bucket in buckets {
            for mut group in verify_bucket(bucket) {
                group.sort_by(|left, right| {
                    left.mtime
                        .cmp(&right.mtime)
                        .then_with(|| left.path.cmp(&right.path))
                });
                let kept = &group[0];
                let copies = group.len();
                let kept_name = kept.name.clone();
                let kept_path = kept.path.display().to_string();
                let kept_node_id = kept.node_id;
                let kept_allocated = kept.allocated;
                let kept_mtime = kept.mtime;
                let kept_file_type = classify_file_type(kept.name.as_bytes());
                for duplicate in group.iter().skip(1) {
                    if items.len() >= options.max_items {
                        truncated = true;
                        break 'groups;
                    }
                    items.push(CleanupItem {
                        node_id: duplicate.node_id,
                        scan_id: scan_id.to_owned(),
                        category: CleanupCategory::Duplicates,
                        safety: SafetyLevel::Review,
                        name: duplicate.name.clone(),
                        path: duplicate.path.display().to_string(),
                        path_b64: encode_path(&duplicate.path),
                        size: duplicate.size,
                        allocated: duplicate.allocated,
                        mtime: duplicate.mtime,
                        is_dir: false,
                        file_type: classify_file_type(duplicate.name.as_bytes()),
                        reason: format!("An identical copy is kept at {kept_path}."),
                        duplicate: Some(DuplicateInfo {
                            kept_name: kept_name.clone(),
                            kept_path: kept_path.clone(),
                            kept_node_id,
                            kept_allocated,
                            kept_mtime,
                            kept_file_type,
                            copies,
                        }),
                    });
                }
            }
        }
    }

    DuplicateScan { items, truncated }
}

fn verify_bucket(bucket: Vec<DuplicateCandidate>) -> Vec<Vec<DuplicateCandidate>> {
    let mut groups = Vec::new();
    let mut used = vec![false; bucket.len()];
    for index in 0..bucket.len() {
        if used[index] {
            continue;
        }
        used[index] = true;
        let mut group = vec![bucket[index].clone()];
        for candidate in index + 1..bucket.len() {
            if used[candidate] {
                continue;
            }
            if files_equal(&bucket[index].path, &bucket[candidate].path) {
                used[candidate] = true;
                group.push(bucket[candidate].clone());
            }
        }
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

fn hash_file(path: &Path) -> std::io::Result<u32> {
    let mut file = File::open(path)?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize())
}

fn files_equal(left: &Path, right: &Path) -> bool {
    let (Ok(left), Ok(right)) = (File::open(left), File::open(right)) else {
        return false;
    };
    let mut left = BufReader::new(left);
    let mut right = BufReader::new(right);
    loop {
        let (left_buf, right_buf) = match (left.fill_buf(), right.fill_buf()) {
            (Ok(left_buf), Ok(right_buf)) => (left_buf, right_buf),
            _ => return false,
        };
        if left_buf.is_empty() || right_buf.is_empty() {
            return left_buf.is_empty() && right_buf.is_empty();
        }
        let compared = left_buf.len().min(right_buf.len());
        if left_buf[..compared] != right_buf[..compared] {
            return false;
        }
        left.consume(compared);
        right.consume(compared);
    }
}

/// Replace structural entries for redundant copies with their duplicate
/// entries and recompute the category totals.
pub fn apply_duplicates(scan: &mut CleanupScan, duplicates: DuplicateScan) {
    scan.duplicates_truncated |= duplicates.truncated;
    if duplicates.items.is_empty() {
        if duplicates.truncated
            && !scan
                .categories
                .iter()
                .any(|summary| summary.category == CleanupCategory::Duplicates)
        {
            scan.categories.push(CategorySummary {
                category: CleanupCategory::Duplicates,
                label: category_label(CleanupCategory::Duplicates).to_owned(),
                count: 0,
                bytes: 0,
                safe_bytes: 0,
            });
        }
        return;
    }
    let replaced: HashSet<NodeId> = duplicates.items.iter().map(|item| item.node_id).collect();
    scan.items.retain(|item| !replaced.contains(&item.node_id));
    let room = MAX_MERGED_CLEANUP_ITEMS.saturating_sub(scan.items.len());
    let mut items = duplicates.items;
    if items.len() > room {
        items.truncate(room);
        scan.truncated = true;
        scan.duplicates_truncated = true;
    }
    scan.items.extend(items);
    scan.categories = summarize_categories(&scan.items);
}

fn summarize_categories(items: &[CleanupItem]) -> Vec<CategorySummary> {
    let mut categories: Vec<CategorySummary> = Vec::new();
    for item in items {
        if let Some(summary) = categories
            .iter_mut()
            .find(|summary| summary.category == item.category)
        {
            summary.count += 1;
            summary.bytes = summary.bytes.saturating_add(item.allocated);
            if item.safety == SafetyLevel::Safe {
                summary.safe_bytes = summary.safe_bytes.saturating_add(item.allocated);
            }
        } else {
            categories.push(CategorySummary {
                category: item.category,
                label: category_label(item.category).to_owned(),
                count: 1,
                bytes: item.allocated,
                safe_bytes: if item.safety == SafetyLevel::Safe {
                    item.allocated
                } else {
                    0
                },
            });
        }
    }
    categories.sort_by_key(|summary| std::cmp::Reverse(summary.bytes));
    categories
}

/// Structural cleanup candidates plus a bounded content pass for duplicates.
pub fn scan_tree_for_cleanup_with_duplicates(
    tree: &Tree,
    scan_id: &str,
    options: &DuplicateOptions,
) -> CleanupScan {
    let mut scan = scan_tree_for_cleanup(tree, scan_id);
    let candidates = collect_duplicate_candidates(tree, options.min_bytes);
    let duplicates = find_duplicates(candidates, scan_id, options);
    apply_duplicates(&mut scan, duplicates);
    scan
}

/// Reject paths that are outside all scan roots, equal to a scan root, or in
/// protected system/app locations.
pub fn validate_path_for_cleanup(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<()> {
    if !path.exists() {
        return Err(Error::NotFound(path.display().to_string()));
    }
    let canonical = std::fs::canonicalize(path)?;
    let data_key = path_key(data_dir);
    let canonical_key = path_key(&canonical);
    if canonical_key == data_key || canonical_key.starts_with(&data_key) {
        return Err(Error::safety("DustBunny's data directory is protected"));
    }
    let inside_scope = scan_roots.iter().any(|root| {
        let root_key = path_key(root);
        canonical_key.starts_with(&root_key) && canonical_key != root_key
    });
    if !inside_scope {
        return Err(Error::safety(format!(
            "{} is outside the scan scope",
            path.display()
        )));
    }
    for protected in protected_paths() {
        let is_root = protected == b"/";
        if canonical_key == protected || (!is_root && canonical_key.starts_with(&protected)) {
            return Err(Error::safety(format!(
                "{} is a protected system location",
                path.display()
            )));
        }
    }
    Ok(())
}

fn protected_paths() -> Vec<Vec<u8>> {
    #[allow(unused_mut)]
    let mut paths: Vec<PathBuf> = vec![
        PathBuf::from("/"),
        PathBuf::from("/System"),
        PathBuf::from("/Library"),
        PathBuf::from("/usr"),
        PathBuf::from("/bin"),
        PathBuf::from("/sbin"),
        PathBuf::from("/etc"),
        PathBuf::from("/dev"),
        PathBuf::from("/proc"),
        PathBuf::from("/sys"),
        PathBuf::from("/boot"),
    ];
    #[cfg(target_os = "macos")]
    {
        paths.extend([
            PathBuf::from("/private/etc"),
            PathBuf::from("/private/var/db"),
            PathBuf::from("/private/var/vm"),
            PathBuf::from("/System/Volumes/Data"),
        ]);
    }
    #[cfg(not(target_os = "macos"))]
    {
        paths.push(PathBuf::from("/private"));
    }
    #[cfg(windows)]
    {
        for drive in [
            "C:\\Windows",
            "C:\\Program Files",
            "C:\\Program Files (x86)",
            "C:\\ProgramData",
        ] {
            paths.push(PathBuf::from(drive));
        }
    }
    paths.into_iter().map(|path| path_key(&path)).collect()
}

pub fn plan_from_nodes(
    tree: &Tree,
    scan_id: &str,
    nodes: Vec<NodeId>,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<CleanupPlan> {
    let mut seen = std::collections::HashSet::new();
    let mut selected: Vec<NodeId> = Vec::new();
    for node in nodes {
        if !seen.insert(node) {
            continue;
        }
        let Some(entry) = tree.nodes.get(node as usize) else {
            return Err(Error::NotFound(format!("node {node}")));
        };
        if entry.dead {
            continue;
        }
        if tree.is_root(node) || node == tree.root_id {
            return Err(Error::safety("the scan root cannot be cleaned"));
        }
        let path = tree.path(node);
        validate_path_for_cleanup(&path, scan_roots, data_dir)?;
        if selected.iter().any(|existing| {
            let existing_path = tree.path(*existing);
            path.starts_with(&existing_path) || existing_path.starts_with(&path)
        }) {
            continue;
        }
        selected.push(node);
    }
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let mut total = 0u64;
    let roots = tree.scan_roots();
    for node in selected {
        let entry = &tree.nodes[node as usize];
        let path = tree.path(node);
        total = total.saturating_add(entry.allocated);
        if roots.iter().any(|root| path.starts_with(tree.path(*root))) {
            // Keep the scope validation above as the source of truth; this
            // branch only records the decision for the UI.
        }
        items.push(CleanupPlanItem {
            node_id: node,
            path: path.display().to_string(),
            path_b64: encode_path(&path),
            category: CleanupCategory::DeveloperArtifacts,
            safety: SafetyLevel::Review,
            allocated: entry.allocated,
            is_dir: entry.kind == EntryKind::Directory,
        });
    }
    if items.iter().any(|item| item.is_dir) {
        warnings.push("Selected folders may contain files that changed since the scan.".to_owned());
    }
    Ok(CleanupPlan {
        token: uuid::Uuid::now_v7().to_string(),
        scan_id: scan_id.to_owned(),
        items,
        total_allocated: total,
        warnings,
    })
}

/// Move selected paths to the OS trash. Returns per-path results. This is the
/// default cleanup mode and is intentionally the only mode used by the GUI
/// without an extra permanent-delete confirmation.
pub fn trash_paths(plan: &CleanupPlan) -> CleanupResult {
    let mut result = CleanupResult {
        token: plan.token.clone(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: crate::now_rfc3339(),
    };
    for item in &plan.items {
        match trash::delete(Path::new(&item.path)) {
            Ok(()) => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(item.allocated);
            }
            Err(err) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: err.to_string(),
                });
            }
        }
    }
    result.finished_at = crate::now_rfc3339();
    result
}

/// Permanent deletion is available only after the caller receives an explicit
/// confirmation token from the UI. Symlinks are unlinked, never followed.
pub fn delete_paths_permanently(plan: &CleanupPlan) -> CleanupResult {
    let mut result = CleanupResult {
        token: plan.token.clone(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: crate::now_rfc3339(),
    };
    for item in &plan.items {
        let path = Path::new(&item.path);
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(err) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: err.to_string(),
                });
                continue;
            }
        };
        let outcome = if metadata.file_type().is_symlink() || metadata.is_file() {
            std::fs::remove_file(path)
        } else {
            std::fs::remove_dir_all(path)
        };
        match outcome {
            Ok(()) => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(item.allocated);
            }
            Err(err) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: err.to_string(),
                });
            }
        }
    }
    result.finished_at = crate::now_rfc3339();
    result
}

fn encode_path(path: &Path) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(path).0)
}

fn path_key(path: &Path) -> Vec<u8> {
    crate::paths::path_key(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NewEntry;
    use std::fs;

    fn tree_with_dev_artifact() -> (Tree, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-clean-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("project/node_modules/pkg")).unwrap();
        fs::write(root.join("project/node_modules/pkg/index.js"), b"x").unwrap();
        fs::write(root.join("project/main.rs"), b"fn main() {}").unwrap();
        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        let project = tree
            .insert_entry(
                scan_root,
                NewEntry {
                    name: b"project".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        let modules = tree
            .insert_entry(
                project,
                NewEntry {
                    name: b"node_modules".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        tree.insert_entry(
            modules,
            NewEntry {
                name: b"pkg".to_vec(),
                kind: EntryKind::Directory,
                flags: 0,
                size: 0,
                allocated: 0,
                mtime: 1_700_000_000,
            },
        )
        .unwrap();
        (tree, root)
    }

    #[test]
    fn detects_developer_artifacts() {
        let (tree, root) = tree_with_dev_artifact();
        let scan = scan_tree_for_cleanup(&tree, "scan");
        assert!(
            scan.categories
                .iter()
                .any(|c| c.category == CleanupCategory::DeveloperArtifacts)
        );
        assert!(scan.items.iter().any(|item| item.name == "node_modules"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn refuses_roots_and_protected_paths() {
        let (tree, root) = tree_with_dev_artifact();
        let roots = vec![root.clone()];
        let data = std::env::temp_dir().join("dustbunny-data-protected");
        let root_id = tree.scan_roots()[0];
        assert!(plan_from_nodes(&tree, "scan", vec![root_id], &roots, &data).is_err());
        assert!(validate_path_for_cleanup(Path::new("/usr"), &roots, &data).is_err());
        let _ = fs::remove_dir_all(root);
    }

    struct Fixture {
        tree: Tree,
        root: NodeId,
    }

    impl Fixture {
        fn new() -> Self {
            let mut tree = Tree::new();
            let root = tree.add_scan_root(Path::new("/fixture"), 0, 0, 1_700_000_000);
            Self { tree, root }
        }

        fn dir(&mut self, parent: NodeId, name: &str) -> NodeId {
            self.entry(parent, name, EntryKind::Directory, 0, 1_700_000_000)
        }

        fn file(&mut self, parent: NodeId, name: &str, allocated: u64, mtime: i64) -> NodeId {
            self.entry(parent, name, EntryKind::File, allocated, mtime)
        }

        fn entry(
            &mut self,
            parent: NodeId,
            name: &str,
            kind: EntryKind,
            allocated: u64,
            mtime: i64,
        ) -> NodeId {
            self.tree
                .insert_entry(
                    parent,
                    NewEntry {
                        name: name.as_bytes().to_vec(),
                        kind,
                        flags: 0,
                        size: allocated,
                        allocated,
                        mtime,
                    },
                )
                .expect("fixture entry")
        }
    }

    fn now_seconds() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    fn item<'a>(scan: &'a CleanupScan, name: &str) -> Option<&'a CleanupItem> {
        scan.items.iter().find(|item| item.name == name)
    }

    #[test]
    fn classifies_categories_and_stops_at_matched_directories() {
        let now = now_seconds();
        let old = now - 40 * 24 * 60 * 60;
        let recent = now - 2 * 24 * 60 * 60;
        let mut fixture = Fixture::new();
        let root = fixture.root;

        let downloads = fixture.dir(root, "Downloads");
        fixture.file(downloads, "old.iso", 1024, old);
        fixture.file(downloads, "new.iso", 1024, recent);
        let users = fixture.dir(root, "Users");
        let me = fixture.dir(users, "me");
        let nested_downloads = fixture.dir(me, "Downloads");
        fixture.file(nested_downloads, "archive.zip", 2048, old);

        let project = fixture.dir(root, "project");
        let modules = fixture.dir(project, "node_modules");
        let package = fixture.dir(modules, "pkg");
        fixture.file(package, "index.js", 4096, recent);

        let caches = fixture.dir(root, "Caches");
        fixture.file(caches, "blob", 8192, recent);

        let temp = fixture.dir(root, "tmp");
        fixture.file(temp, "scratch", 16, recent);

        fixture.file(root, "app.log", 64, old);
        fixture.file(root, "fresh.log", 64, recent);
        fixture.file(root, "big.bin", 600 * 1024 * 1024, recent);

        fixture.dir(root, ".Trash");

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan");
        assert!(!scan.truncated);

        assert_eq!(
            item(&scan, "old.iso").map(|item| item.category),
            Some(CleanupCategory::OldDownloads)
        );
        assert!(item(&scan, "new.iso").is_none());
        assert_eq!(
            item(&scan, "archive.zip").map(|item| item.category),
            Some(CleanupCategory::OldDownloads)
        );
        assert_eq!(
            item(&scan, "node_modules").map(|item| item.category),
            Some(CleanupCategory::DeveloperArtifacts)
        );
        assert_eq!(
            item(&scan, "Caches").map(|item| item.category),
            Some(CleanupCategory::Caches)
        );
        assert_eq!(
            item(&scan, "tmp").map(|item| item.category),
            Some(CleanupCategory::Temp)
        );
        assert_eq!(
            item(&scan, "app.log").map(|item| item.safety),
            Some(SafetyLevel::Safe)
        );
        assert!(item(&scan, "fresh.log").is_none());
        assert_eq!(
            item(&scan, "big.bin").map(|item| item.category),
            Some(CleanupCategory::LargeFiles)
        );
        assert_eq!(
            item(&scan, ".Trash").map(|item| item.category),
            Some(CleanupCategory::Trash)
        );
        for descendant in ["pkg", "index.js", "blob", "scratch"] {
            assert!(
                item(&scan, descendant).is_none(),
                "matched directories are not descended into ({descendant})"
            );
        }

        let logs = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::Logs)
            .unwrap();
        assert_eq!(logs.count, 1);
        assert_eq!(logs.bytes, 64);
        assert_eq!(logs.safe_bytes, 64);

        let downloads_summary = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::OldDownloads)
            .unwrap();
        assert_eq!(downloads_summary.count, 2);
        assert_eq!(downloads_summary.bytes, 1024 + 2048);
        assert_eq!(downloads_summary.safe_bytes, 0);
    }

    #[test]
    fn matches_log_names_case_insensitively() {
        let now = now_seconds();
        let old = now - 40 * 24 * 60 * 60;
        let mut fixture = Fixture::new();
        let root = fixture.root;
        for name in ["IMPORTANT.LOG", "log", "Log.Old", "log.1"] {
            fixture.file(root, name, 1, old);
        }
        for name in ["catalog", "foo.log.1", "notes.txt"] {
            fixture.file(root, name, 1, old);
        }

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan");
        for name in ["IMPORTANT.LOG", "log", "Log.Old", "log.1"] {
            assert_eq!(
                item(&scan, name).map(|item| item.category),
                Some(CleanupCategory::Logs),
                "{name}"
            );
        }
        for name in ["catalog", "foo.log.1", "notes.txt"] {
            assert!(item(&scan, name).is_none(), "{name}");
        }
    }

    #[test]
    fn caps_items_and_flags_truncation() {
        let mut fixture = Fixture::new();
        let root = fixture.root;
        for _ in 0..=MAX_CLEANUP_ITEMS {
            fixture.dir(root, "target");
        }

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan");
        assert!(scan.truncated);
        assert_eq!(scan.items.len(), MAX_CLEANUP_ITEMS);
        let summary = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::DeveloperArtifacts)
            .unwrap();
        assert_eq!(summary.count, MAX_CLEANUP_ITEMS);
    }

    #[test]
    fn classifies_large_files_that_are_a_year_old() {
        let now = now_seconds();
        let stale = now - 400 * 24 * 60 * 60;
        let mut fixture = Fixture::new();
        let root = fixture.root;
        fixture.file(root, "archive.mov", 20 * 1024 * 1024, stale);
        fixture.file(root, "recent.mov", 20 * 1024 * 1024, now);
        fixture.file(root, "tiny-old.txt", 1024, stale);

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan");
        assert_eq!(
            item(&scan, "archive.mov").map(|item| item.category),
            Some(CleanupCategory::OldFiles)
        );
        assert_eq!(
            item(&scan, "archive.mov").map(|item| item.safety),
            Some(SafetyLevel::Review)
        );
        assert!(item(&scan, "recent.mov").is_none());
        assert!(item(&scan, "tiny-old.txt").is_none());
    }

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dustbunny-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn insert_file(tree: &mut Tree, parent: NodeId, name: &str, size: u64, mtime: i64) -> NodeId {
        tree.insert_entry(
            parent,
            NewEntry {
                name: name.as_bytes().to_vec(),
                kind: EntryKind::File,
                flags: 0,
                size,
                allocated: size,
                mtime,
            },
        )
        .expect("file entry")
    }

    fn write_sparse(path: &Path, size: u64) {
        let file = File::create(path).unwrap();
        file.set_len(size).unwrap();
    }

    #[test]
    fn finds_identical_files_and_keeps_the_oldest() {
        let root = temp_root("dupes");
        fs::create_dir_all(&root).unwrap();
        for name in ["copy-a.bin", "copy-b.bin", "copy-c.bin"] {
            fs::write(root.join(name), [7u8; 4096]).unwrap();
        }
        fs::write(root.join("different.bin"), [8u8; 4096]).unwrap();

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        insert_file(&mut tree, scan_root, "copy-a.bin", 4096, 1_600_000_000);
        insert_file(&mut tree, scan_root, "copy-b.bin", 4096, 1_650_000_000);
        insert_file(&mut tree, scan_root, "copy-c.bin", 4096, 1_700_000_000);
        insert_file(&mut tree, scan_root, "different.bin", 4096, 1_700_000_000);

        let options = DuplicateOptions {
            min_bytes: 1,
            max_files: 100,
            max_bytes: 1 << 20,
            max_items: 100,
        };
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &options);
        let duplicates: Vec<&CleanupItem> = scan
            .items
            .iter()
            .filter(|item| item.category == CleanupCategory::Duplicates)
            .collect();
        assert_eq!(duplicates.len(), 2);
        assert!(duplicates.iter().all(|item| item.name != "copy-a.bin"));
        assert!(scan.items.iter().all(|item| item.name != "different.bin"));

        let info = duplicates[0].duplicate.as_ref().unwrap();
        assert_eq!(info.kept_name, "copy-a.bin");
        assert_eq!(info.copies, 3);
        assert!(info.kept_path.ends_with("copy-a.bin"));
        assert_eq!(
            info.kept_node_id,
            tree.find_by_path(&root.join("copy-a.bin")).unwrap()
        );
        assert_eq!(info.kept_allocated, 4096);
        assert_eq!(info.kept_mtime, 1_600_000_000);
        assert_eq!(duplicates[0].safety, SafetyLevel::Review);
        let summary = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::Duplicates)
            .unwrap();
        assert_eq!(summary.count, 2);
        assert_eq!(summary.bytes, 4096 * 2);
        assert!(!scan.duplicates_truncated);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn default_floor_includes_small_duplicates() {
        let root = temp_root("dupes-small");
        fs::create_dir_all(&root).unwrap();
        let size = 300 * 1024;
        for name in ["photo.jpg", "photo (1).jpg"] {
            fs::write(root.join(name), vec![6u8; size]).unwrap();
        }

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        for name in ["photo.jpg", "photo (1).jpg"] {
            insert_file(&mut tree, scan_root, name, size as u64, 1_700_000_000);
        }

        let scan =
            scan_tree_for_cleanup_with_duplicates(&tree, "scan", &DuplicateOptions::default());
        let duplicates: Vec<&CleanupItem> = scan
            .items
            .iter()
            .filter(|item| item.category == CleanupCategory::Duplicates)
            .collect();
        assert_eq!(duplicates.len(), 1);
        assert_eq!(duplicates[0].file_type, FileType::Image);
        assert_eq!(
            duplicates[0].duplicate.as_ref().unwrap().kept_file_type,
            FileType::Image
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn duplicate_pass_skips_matched_directories() {
        let root = temp_root("dupes-modules");
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        for name in ["node_modules/pkg/a.js", "node_modules/pkg/b.js"] {
            fs::write(root.join(name), [3u8; 4096]).unwrap();
        }

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        let modules = tree
            .insert_entry(
                scan_root,
                NewEntry {
                    name: b"node_modules".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        let package = tree
            .insert_entry(
                modules,
                NewEntry {
                    name: b"pkg".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        insert_file(&mut tree, package, "a.js", 4096, 1_700_000_000);
        insert_file(&mut tree, package, "b.js", 4096, 1_700_000_000);

        let options = DuplicateOptions {
            min_bytes: 1,
            max_files: 100,
            max_bytes: 1 << 20,
            max_items: 100,
        };
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &options);
        assert!(
            scan.items
                .iter()
                .all(|item| item.category != CleanupCategory::Duplicates)
        );
        assert_eq!(
            item(&scan, "node_modules").map(|item| item.category),
            Some(CleanupCategory::DeveloperArtifacts)
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn duplicate_budget_marks_the_scan_as_partial() {
        let root = temp_root("dupes-budget");
        fs::create_dir_all(&root).unwrap();
        for name in ["a.bin", "b.bin", "c.bin"] {
            fs::write(root.join(name), [5u8; 4096]).unwrap();
        }

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        for name in ["a.bin", "b.bin", "c.bin"] {
            insert_file(&mut tree, scan_root, name, 4096, 1_700_000_000);
        }

        let options = DuplicateOptions {
            min_bytes: 1,
            max_files: 100,
            max_bytes: 4096,
            max_items: 100,
        };
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &options);
        assert!(scan.duplicates_truncated);
        assert!(
            scan.items
                .iter()
                .all(|item| item.category != CleanupCategory::Duplicates)
        );
        assert!(
            scan.categories.iter().any(
                |summary| summary.category == CleanupCategory::Duplicates && summary.count == 0
            )
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn duplicates_replace_old_file_entries() {
        let root = temp_root("dupes-old");
        fs::create_dir_all(&root).unwrap();
        for name in ["one.iso", "two.iso", "three.iso"] {
            write_sparse(&root.join(name), 11 * 1024 * 1024);
        }

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        for name in ["one.iso", "two.iso", "three.iso"] {
            insert_file(&mut tree, scan_root, name, 11 * 1024 * 1024, 1_600_000_000);
        }

        let options = DuplicateOptions::default();
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &options);
        let old_files: Vec<&CleanupItem> = scan
            .items
            .iter()
            .filter(|item| item.category == CleanupCategory::OldFiles)
            .collect();
        let duplicates: Vec<&CleanupItem> = scan
            .items
            .iter()
            .filter(|item| item.category == CleanupCategory::Duplicates)
            .collect();
        assert_eq!(old_files.len(), 1);
        assert_eq!(duplicates.len(), 2);
        assert!(old_files[0].duplicate.is_none());
        assert_eq!(
            duplicates[0].duplicate.as_ref().unwrap().kept_name,
            old_files[0].name
        );
        assert_eq!(scan.items.len(), 3);
        let old_summary = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::OldFiles)
            .unwrap();
        assert_eq!(old_summary.count, 1);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn treats_a_downloads_scan_root_as_downloads() {
        let now = now_seconds();
        let stale = now - 40 * 24 * 60 * 60;
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/fixture/Downloads"), 0, 0, 1_700_000_000);
        insert_file(&mut tree, root, "old.iso", 1024, stale);
        insert_file(&mut tree, root, "new.iso", 1024, now);

        let scan = scan_tree_for_cleanup(&tree, "scan");
        assert_eq!(
            item(&scan, "old.iso").map(|item| item.category),
            Some(CleanupCategory::OldDownloads)
        );
        assert!(item(&scan, "new.iso").is_none());
    }

    #[test]
    fn keeps_duplicates_when_the_structural_cap_is_full() {
        let root = temp_root("dupes-cap");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.bin"), [4u8; 4096]).unwrap();
        fs::write(root.join("b.bin"), [4u8; 4096]).unwrap();

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        for _ in 0..=MAX_CLEANUP_ITEMS {
            tree.insert_entry(
                scan_root,
                NewEntry {
                    name: b"target".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        }
        insert_file(&mut tree, scan_root, "a.bin", 4096, 1_700_000_000);
        insert_file(&mut tree, scan_root, "b.bin", 4096, 1_700_000_000);

        let options = DuplicateOptions {
            min_bytes: 1,
            max_files: 100,
            max_bytes: 1 << 20,
            max_items: 100,
        };
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &options);
        assert!(scan.truncated);
        assert_eq!(scan.items.len(), MAX_CLEANUP_ITEMS + 1);
        let summary = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::Duplicates)
            .unwrap();
        assert_eq!(summary.count, 1);

        let _ = fs::remove_dir_all(root);
    }
}
