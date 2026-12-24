//! Cleanup detection, safety checks, and deletion primitives.
//!
//! Category detection runs over a scan tree, so the UI can show exactly where
//! reclaimable space is. Execution always revalidates the real filesystem and
//! refuses paths outside the scan scope or in protected system locations.

use crate::cleanup_env::{CleanupEnvironment, RootKind, component_eq, path_is_under};
use crate::error::{Error, Result};
use crate::filetypes::{FileType, classify as classify_file_type};
use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use crate::duplicates::{
    DuplicateCandidate, DuplicateOptions, DuplicateScan, collect_duplicate_candidates,
    collect_duplicate_candidates_for_env, find_duplicates,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupCategory {
    DeveloperArtifacts,
    Caches,
    Logs,
    Temp,
    AiTools,
    AppLeftovers,
    SystemData,
    Installers,
    OldDownloads,
    OldFiles,
    Duplicates,
    Structural,
    CloudLocalCopies,
    LargeFiles,
    Trash,
    Manual,
}

impl CleanupCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeveloperArtifacts => "developer_artifacts",
            Self::Caches => "caches",
            Self::Logs => "logs",
            Self::Temp => "temp",
            Self::AiTools => "ai_tools",
            Self::AppLeftovers => "app_leftovers",
            Self::SystemData => "system_data",
            Self::Installers => "installers",
            Self::OldDownloads => "old_downloads",
            Self::OldFiles => "old_files",
            Self::Duplicates => "duplicates",
            Self::Structural => "structural",
            Self::CloudLocalCopies => "cloud_local_copies",
            Self::LargeFiles => "large_files",
            Self::Trash => "trash",
            Self::Manual => "manual",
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
    /// The categories that lost items to the cap, so a list that kept every
    /// item does not claim it is partial.
    #[serde(default)]
    pub truncated_categories: Vec<CleanupCategory>,
}

fn mark_truncated(categories: &mut Vec<CleanupCategory>, category: CleanupCategory) {
    if !categories.contains(&category) {
        categories.push(category);
    }
}

/// What the last cleanup scan found, kept so a screen can show a reclaimable
/// figure without walking a tree again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupSummaryRecord {
    pub scan_id: String,
    pub scope: Vec<String>,
    pub computed_at: String,
    pub bytes: u64,
    pub items: usize,
    pub categories: Vec<CleanupSummaryCategory>,
    pub duplicates_included: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupSummaryCategory {
    pub category: CleanupCategory,
    pub bytes: u64,
    pub items: usize,
}

impl CleanupSummaryRecord {
    /// Categories whose bytes were measured, including the duplicate pass.
    pub fn from_scan(scan: &CleanupScan, scope: Vec<String>) -> Self {
        let categories: Vec<CleanupSummaryCategory> = scan
            .categories
            .iter()
            .filter(|summary| summary.bytes > 0)
            .map(|summary| CleanupSummaryCategory {
                category: summary.category,
                bytes: summary.bytes,
                items: summary.count,
            })
            .collect();
        Self {
            scan_id: scan.scan_id.clone(),
            scope,
            computed_at: crate::now_rfc3339(),
            bytes: categories.iter().map(|category| category.bytes).sum(),
            items: categories.iter().map(|category| category.items).sum(),
            categories,
            duplicates_included: true,
        }
    }
}

/// Write the last-summary record, replacing any earlier one.
pub fn write_summary(path: &Path, record: &CleanupSummaryRecord) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(record)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// The last-summary record, or `None` when it is absent or unreadable.
pub fn read_summary(path: &Path) -> Option<CleanupSummaryRecord> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Forget the last-summary record; a removed file is not an error.
pub fn clear_summary(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// What every executed cleanup on this machine adds up to, split by what
/// happened to the bytes: moved to the Trash, deleted permanently, or written
/// before the journal recorded a mode.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CleanupActivity {
    pub total_bytes: u64,
    pub total_removed: usize,
    pub trashed_bytes: u64,
    pub trashed_removed: usize,
    pub deleted_bytes: u64,
    pub deleted_removed: usize,
    pub unknown_bytes: u64,
    pub unknown_removed: usize,
    pub session_count: usize,
    pub last_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupJournalItem {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub category: Option<CleanupCategory>,
    #[serde(default)]
    pub allocated: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupJournalEntry {
    pub at: String,
    #[serde(default)]
    pub scan_id: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub removed: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub items: Vec<CleanupJournalItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CleanupJournalPage {
    pub entries: Vec<CleanupJournalEntry>,
    pub total: usize,
    pub has_more: bool,
}

#[derive(Deserialize)]
struct JournalEntry {
    at: String,
    #[serde(default)]
    scan_id: String,
    #[serde(default)]
    bytes: u64,
    #[serde(default)]
    removed: usize,
    #[serde(default)]
    failed: usize,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    items: Vec<CleanupJournalItem>,
}

/// Fold journal entries into totals, skipping nothing: callers pass only
/// entries parsed from the journal. A line without a mode is never assumed to
/// be either kind.
pub fn summarize_entries(entries: &[CleanupJournalEntry]) -> CleanupActivity {
    let mut activity = CleanupActivity::default();
    for entry in entries {
        match entry.mode.as_str() {
            "trash" => {
                activity.trashed_bytes = activity.trashed_bytes.saturating_add(entry.bytes);
                activity.trashed_removed = activity.trashed_removed.saturating_add(entry.removed);
            }
            "permanent" | "trash_empty" => {
                activity.deleted_bytes = activity.deleted_bytes.saturating_add(entry.bytes);
                activity.deleted_removed = activity.deleted_removed.saturating_add(entry.removed);
            }
            _ => {
                activity.unknown_bytes = activity.unknown_bytes.saturating_add(entry.bytes);
                activity.unknown_removed = activity.unknown_removed.saturating_add(entry.removed);
            }
        }
        activity.total_bytes = activity.total_bytes.saturating_add(entry.bytes);
        activity.total_removed = activity.total_removed.saturating_add(entry.removed);
        activity.session_count += 1;
        activity.last_at = Some(entry.at.clone());
    }
    activity
}

/// Fold the journal into totals, skipping any line that is not an entry.
/// A line without a mode is never assumed to be either kind.
pub fn summarize_journal(reader: impl BufRead) -> CleanupActivity {
    summarize_entries(&read_journal_entries(reader))
}

/// Keep only the items inside one of `roots`; entries that recorded no paths
/// cannot be attributed to a scope and are dropped when one is set. Bytes and
/// counts describe the matching items, so a scoped view never includes work
/// done elsewhere.
pub fn filter_journal_entries(
    entries: Vec<CleanupJournalEntry>,
    roots: &[PathBuf],
) -> Vec<CleanupJournalEntry> {
    if roots.is_empty() {
        return entries;
    }
    entries
        .into_iter()
        .filter_map(|mut entry| {
            let total_items = entry.items.len();
            let matched: Vec<CleanupJournalItem> = entry
                .items
                .into_iter()
                .filter(|item| {
                    let path = item.path.trim();
                    !path.is_empty()
                        && roots
                            .iter()
                            .any(|root| crate::cleanup_env::path_is_under(Path::new(path), root))
                })
                .collect();
            if matched.is_empty() {
                return None;
            }
            entry.bytes = matched
                .iter()
                .fold(0u64, |sum, item| sum.saturating_add(item.allocated));
            entry.removed = matched.len();
            if matched.len() < total_items {
                entry.failed = 0;
            }
            entry.items = matched;
            Some(entry)
        })
        .collect()
}

/// Every journal entry in file order (oldest first), skipping malformed lines.
pub fn read_journal_entries(reader: impl BufRead) -> Vec<CleanupJournalEntry> {
    let mut parsed: Vec<CleanupJournalEntry> = Vec::new();
    for line in reader.lines().map_while(std::result::Result::ok) {
        let Ok(entry) = serde_json::from_str::<JournalEntry>(&line) else {
            continue;
        };
        parsed.push(CleanupJournalEntry {
            at: entry.at,
            scan_id: entry.scan_id,
            mode: entry.mode.unwrap_or_else(|| "unknown".to_owned()),
            category: entry.category,
            bytes: entry.bytes,
            removed: entry.removed,
            failed: entry.failed,
            items: entry.items,
        });
    }
    parsed
}

/// Read journal sessions in reverse chronological order (newest first),
/// skipping malformed lines.
pub fn read_journal_page(reader: impl BufRead, offset: usize, limit: usize) -> CleanupJournalPage {
    journal_page_from_entries(read_journal_entries(reader), offset, limit)
}

/// Page through entries already in file order; the page is newest first.
pub fn journal_page_from_entries(
    mut parsed: Vec<CleanupJournalEntry>,
    offset: usize,
    limit: usize,
) -> CleanupJournalPage {
    parsed.reverse();
    let total = parsed.len();
    let limit = limit.clamp(1, 200);
    let end = offset.saturating_add(limit).min(total);
    let entries = if offset >= total {
        Vec::new()
    } else {
        parsed[offset..end].to_vec()
    };
    CleanupJournalPage {
        entries,
        total,
        has_more: end < total,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupPlanItem {
    pub node_id: NodeId,
    pub path: String,
    pub path_b64: String,
    /// The canonical target the plan approved. Execution refuses the item when
    /// the path resolves anywhere else, so a directory swapped for a symlink
    /// after the plan was reviewed cannot redirect the removal. Plans executed
    /// without a review window leave it empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resolved_b64: String,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
    pub allocated: u64,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupBlockedItem {
    pub node_id: NodeId,
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanupPlan {
    pub token: String,
    pub scan_id: String,
    pub items: Vec<CleanupPlanItem>,
    pub total_allocated: u64,
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<CleanupBlockedItem>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CleanupThresholds {
    pub large_file_bytes: u64,
    pub old_file_seconds: i64,
    pub old_download_seconds: i64,
}

impl Default for CleanupThresholds {
    fn default() -> Self {
        Self {
            large_file_bytes: LARGE_FILE_BYTES,
            old_file_seconds: OLD_FILE_SECONDS,
            old_download_seconds: OLD_SECONDS,
        }
    }
}

impl CleanupThresholds {
    pub fn from_settings(settings: &crate::settings::Settings) -> Self {
        Self {
            large_file_bytes: settings
                .cleanup_large_file_mb
                .clamp(10, 100_000)
                .saturating_mul(1024 * 1024),
            old_file_seconds: i64::from(settings.cleanup_old_file_days.clamp(30, 3650))
                .saturating_mul(86_400),
            old_download_seconds: i64::from(settings.cleanup_old_download_days.clamp(7, 3650))
                .saturating_mul(86_400),
        }
    }
}
/// Duplicates are merged on top of the structural cap, so a scan that already
/// filled its item budget still surfaces its redundant copies.
const MAX_MERGED_CLEANUP_ITEMS: usize = MAX_CLEANUP_ITEMS + crate::duplicates::DUPLICATE_MAX_ITEMS;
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

const LEFTOVER_MIN_AGE_SECONDS: i64 = 30 * 24 * 60 * 60;
const REASON_AI_CACHE: &str = "AI app cache. Conversations and projects are kept.";
const REASON_AI_MODEL: &str = "Downloaded AI model. Re-downloading can take a long time.";
const REASON_APP_CACHE: &str = "App cache; the app rebuilds it when needed.";
const REASON_DEV_CACHE: &str = "Developer tool cache; the next build downloads it again.";
const REASON_LEFTOVER: &str =
    "No installed app matches this folder; it may hold settings or documents.";
const REASON_SYSTEM_DATA: &str = "System cache or diagnostic data; the system rebuilds it.";
const REASON_THUMBNAILS: &str = "Thumbnail and icon caches.";
const AI_CACHE_DIRS: &[&str] = &[
    "cache",
    "caches",
    "code cache",
    "gpucache",
    "dawncache",
    "shadercache",
    "crashpad",
    "logs",
    "log",
    "tmp",
    "temp",
];

/// The role of the current node inside the platform profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    None,
    CacheChild,
    SupportChild,
    LogsChild,
    AppDataChild,
    SystemFileChild,
    Exact(RootKind),
}

#[derive(Clone, Debug)]
struct PendingRoot {
    remaining: Arc<[OsString]>,
    kind: RootKind,
}

#[derive(Clone, Debug, Default)]
struct Trail {
    in_downloads: bool,
    in_ai_tool: bool,
    at: At,
    pending: Option<Arc<[PendingRoot]>>,
}

enum ChildAction {
    Item(CleanupCategory, SafetyLevel, &'static str),
    Descend { ai: bool },
}

struct HeapCandidate {
    allocated: u64,
    id: NodeId,
    category: CleanupCategory,
    safety: SafetyLevel,
    reason: &'static str,
    path: PathBuf,
}

impl PartialEq for HeapCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.allocated == other.allocated && self.id == other.id
    }
}

impl Eq for HeapCandidate {}

impl PartialOrd for HeapCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapCandidate {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .allocated
            .cmp(&self.allocated)
            .then_with(|| other.id.cmp(&self.id))
    }
}

struct Accumulator<'a> {
    tree: &'a Tree,
    scan_id: &'a str,
    environment: &'a CleanupEnvironment,
    heap: std::collections::BinaryHeap<HeapCandidate>,
    truncated_categories: Vec<CleanupCategory>,
}

impl<'a> Accumulator<'a> {
    fn new(tree: &'a Tree, scan_id: &'a str, environment: &'a CleanupEnvironment) -> Self {
        Self {
            tree,
            scan_id,
            environment,
            heap: std::collections::BinaryHeap::new(),
            truncated_categories: Vec::new(),
        }
    }

    fn push(
        &mut self,
        id: NodeId,
        category: CleanupCategory,
        safety: SafetyLevel,
        reason: &'static str,
    ) {
        if self.environment.is_category_excluded(category.as_str()) {
            return;
        }
        let path = self.tree.path(id);
        if self.environment.is_excluded(&path) {
            return;
        }
        let allocated = self.tree.nodes[id as usize].allocated;
        if self.heap.len() >= MAX_CLEANUP_ITEMS {
            let smallest = self.heap.peek().map(|item| item.allocated).unwrap_or(0);
            if allocated <= smallest {
                mark_truncated(&mut self.truncated_categories, category);
                return;
            }
            if let Some(dropped) = self.heap.pop() {
                mark_truncated(&mut self.truncated_categories, dropped.category);
            }
        }
        self.heap.push(HeapCandidate {
            allocated,
            id,
            category,
            safety,
            reason,
            path,
        });
    }

    fn finish(self) -> CleanupScan {
        let mut selected: Vec<HeapCandidate> = self.heap.into_vec();
        selected.sort_by(|left, right| {
            right
                .allocated
                .cmp(&left.allocated)
                .then_with(|| left.path.cmp(&right.path))
        });
        let mut items: Vec<CleanupItem> = selected
            .into_iter()
            .map(|entry| {
                let node = &self.tree.nodes[entry.id as usize];
                CleanupItem {
                    node_id: entry.id,
                    scan_id: self.scan_id.to_owned(),
                    category: entry.category,
                    safety: entry.safety,
                    name: self.tree.name(entry.id),
                    path_b64: crate::store::encode_path(&entry.path),
                    path: entry.path.display().to_string(),
                    size: node.size,
                    allocated: node.allocated,
                    mtime: node.mtime,
                    is_dir: node.kind == EntryKind::Directory,
                    file_type: cleanup_file_type(self.tree.name_bytes(entry.id), node.kind),
                    reason: entry.reason.to_owned(),
                    duplicate: None,
                }
            })
            .collect();
        if !self
            .environment
            .is_category_excluded(CleanupCategory::CloudLocalCopies.as_str())
        {
            let existing: HashSet<NodeId> = items.iter().map(|i| i.node_id).collect();
            let known = crate::cleanup_env::KnownDirs::discover();
            let cloud_items =
                crate::reclaim::detect_evictable_cloud_items(self.tree, self.scan_id, &known);
            for item in cloud_items {
                let excluded = match crate::store::decode_path(&item.path_b64) {
                    Ok(path) => self.environment.is_excluded(&path),
                    Err(_) => true,
                };
                if !existing.contains(&item.node_id) && !excluded {
                    items.push(item);
                }
            }
        }
        let categories = summarize_categories(&items);
        CleanupScan {
            scan_id: self.scan_id.to_owned(),
            categories,
            items,
            truncated: !self.truncated_categories.is_empty(),
            duplicates_truncated: false,
            truncated_categories: self.truncated_categories,
        }
    }
}

/// Detect cleanup candidates. Platform roots drive the traversal so a cache
/// root is listed per app, while a support root is classified by identity.
pub fn scan_tree_for_cleanup(
    tree: &Tree,
    scan_id: &str,
    environment: &CleanupEnvironment,
) -> CleanupScan {
    scan_tree_for_cleanup_with_thresholds(tree, scan_id, environment, CleanupThresholds::default())
}

pub fn scan_tree_for_cleanup_with_thresholds(
    tree: &Tree,
    scan_id: &str,
    environment: &CleanupEnvironment,
    thresholds: CleanupThresholds,
) -> CleanupScan {
    let mut accumulator = Accumulator::new(tree, scan_id, environment);
    let mut stack: Vec<(NodeId, Trail)> = tree
        .scan_roots()
        .into_iter()
        .map(|id| (id, seed_trail(tree, id, environment)))
        .collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);

    while let Some((id, trail)) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            continue;
        }
        let name_bytes = tree.name_bytes(id);
        let age = now.saturating_sub(node.mtime);
        let is_scan_root = tree.is_root(id);
        let mut descend_at = At::None;
        let mut descend_ai = trail.in_ai_tool;

        match trail.at {
            At::Exact(kind) => {
                if let Some((category, reason)) = exact_category(kind) {
                    if is_scan_root {
                        // A scan root is never an item; walk its children normally.
                    } else {
                        accumulator.push(id, category, SafetyLevel::Review, reason);
                        continue;
                    }
                } else {
                    descend_at = root_child_at(kind);
                }
            }
            At::CacheChild => {
                let name = String::from_utf8_lossy(name_bytes);
                let (category, safety, reason) =
                    classify_cache_child(environment, &name, node.kind, node.allocated, age);
                accumulator.push(id, category, safety, reason);
                continue;
            }
            At::SupportChild => {
                let name = String::from_utf8_lossy(name_bytes);
                match support_child_action(environment, &name, node.kind, node.allocated, age) {
                    ChildAction::Item(category, safety, reason) => {
                        accumulator.push(id, category, safety, reason);
                        continue;
                    }
                    ChildAction::Descend { ai } => {
                        descend_at = At::None;
                        descend_ai = trail.in_ai_tool || ai;
                    }
                }
            }
            At::LogsChild => {
                if !is_scan_root
                    && let Some((category, safety, reason)) = classify_existing_with_thresholds(
                        name_bytes,
                        trail.in_downloads,
                        node.kind,
                        node.allocated,
                        age,
                        thresholds,
                    )
                {
                    accumulator.push(id, category, safety, reason);
                    continue;
                }
                descend_at = At::None;
            }
            At::AppDataChild => {
                let name = String::from_utf8_lossy(name_bytes);
                if let Some((category, safety, reason)) =
                    app_data_child_action(environment, &name, node.kind, age)
                {
                    accumulator.push(id, category, safety, reason);
                }
                continue;
            }
            At::SystemFileChild => {
                if node.kind == EntryKind::File && is_thumbnail_cache(name_bytes) {
                    accumulator.push(
                        id,
                        CleanupCategory::SystemData,
                        SafetyLevel::Review,
                        REASON_THUMBNAILS,
                    );
                }
                continue;
            }
            At::None => {
                if !is_scan_root {
                    if trail.in_ai_tool {
                        if is_ai_cache_like(name_bytes, node.kind) {
                            accumulator.push(
                                id,
                                CleanupCategory::AiTools,
                                SafetyLevel::Review,
                                REASON_AI_CACHE,
                            );
                        }
                        continue;
                    }
                    if let Some((category, safety, reason)) = classify_existing_with_thresholds(
                        name_bytes,
                        trail.in_downloads,
                        node.kind,
                        node.allocated,
                        age,
                        thresholds,
                    ) {
                        accumulator.push(id, category, safety, reason);
                        continue;
                    }
                }
                descend_at = At::None;
            }
        }

        if node.kind == EntryKind::Directory {
            let fast_inline = descend_at == At::None && trail.pending.is_none();
            for child in tree.children(id).iter().copied() {
                let child_node = &tree.nodes[child as usize];
                if child_node.dead {
                    continue;
                }
                let child_name = tree.name_bytes(child);
                if fast_inline && child_node.kind != EntryKind::Directory {
                    if descend_ai {
                        if is_ai_cache_like(child_name, child_node.kind) {
                            accumulator.push(
                                child,
                                CleanupCategory::AiTools,
                                SafetyLevel::Review,
                                REASON_AI_CACHE,
                            );
                        }
                    } else if let Some((category, safety, reason)) =
                        classify_existing_with_thresholds(
                            child_name,
                            trail.in_downloads || child_name == b"Downloads".as_slice(),
                            child_node.kind,
                            child_node.allocated,
                            now.saturating_sub(child_node.mtime),
                            thresholds,
                        )
                    {
                        accumulator.push(child, category, safety, reason);
                    }
                    continue;
                }
                let next = child_trail(&trail, child_name, descend_at, descend_ai);
                stack.push((child, next));
            }
        }
    }
    accumulator.finish()
}

fn seed_trail(tree: &Tree, id: NodeId, environment: &CleanupEnvironment) -> Trail {
    let path = tree.path(id);
    let mut exact = None;
    let mut pending = Vec::new();
    for root in &environment.profile.roots {
        if paths_equal(&path, &root.path) {
            exact = Some(root.kind);
        } else if path_is_under(&path, &root.path) {
            continue;
        } else if path_is_under(&root.path, &path)
            && let Some(remaining) = relative_components(&path, &root.path)
        {
            pending.push(PendingRoot {
                remaining: remaining.into(),
                kind: root.kind,
            });
        }
    }
    Trail {
        in_downloads: is_downloads_root(tree, id),
        in_ai_tool: false,
        at: exact.map(At::Exact).unwrap_or(At::None),
        pending: if pending.is_empty() {
            None
        } else {
            Some(pending.into())
        },
    }
}

fn child_trail(parent: &Trail, name: &[u8], inherited: At, in_ai_tool: bool) -> Trail {
    use os_str_bytes::OsStrBytes;

    let (pending, exhausted) = match &parent.pending {
        None => (None, None),
        Some(active) => {
            let child_name = OsStr::assert_from_raw_bytes(name);
            advance_pending(active, child_name.as_ref())
        }
    };
    Trail {
        in_downloads: parent.in_downloads || name == b"Downloads".as_slice(),
        in_ai_tool,
        at: exhausted.map(At::Exact).unwrap_or(inherited),
        pending,
    }
}

fn advance_pending(
    pending: &[PendingRoot],
    name: &OsStr,
) -> (Option<Arc<[PendingRoot]>>, Option<RootKind>) {
    let mut exhausted = None;
    let mut next = Vec::new();
    for root in pending.iter() {
        let Some(front) = root.remaining.first() else {
            continue;
        };
        if !component_eq(front, name) {
            continue;
        }
        if root.remaining.len() == 1 {
            exhausted = exhausted.or(Some(root.kind));
        } else {
            next.push(PendingRoot {
                remaining: root.remaining[1..].to_vec().into(),
                kind: root.kind,
            });
        }
    }
    if next.is_empty() {
        (None, exhausted)
    } else {
        (Some(next.into()), exhausted)
    }
}

fn relative_components(from: &Path, to: &Path) -> Option<Vec<OsString>> {
    if !path_is_under(to, from) {
        return None;
    }
    let from_parts: Vec<&OsStr> = from.components().filter_map(normal_component).collect();
    let to_parts: Vec<&OsStr> = to.components().filter_map(normal_component).collect();
    if to_parts.len() <= from_parts.len() {
        return None;
    }
    if !from_parts
        .iter()
        .zip(&to_parts)
        .all(|(left, right)| component_eq(left, right))
    {
        return None;
    }
    Some(
        to_parts[from_parts.len()..]
            .iter()
            .map(|part| (*part).to_os_string())
            .collect(),
    )
}

fn normal_component(component: std::path::Component<'_>) -> Option<&OsStr> {
    match component {
        std::path::Component::Normal(name) => Some(name),
        _ => None,
    }
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    path_key(left) == path_key(right)
}

fn exact_category(kind: RootKind) -> Option<(CleanupCategory, &'static str)> {
    match kind {
        RootKind::Model => Some((CleanupCategory::AiTools, REASON_AI_MODEL)),
        RootKind::SystemData => Some((CleanupCategory::SystemData, REASON_SYSTEM_DATA)),
        RootKind::Dev => Some((CleanupCategory::DeveloperArtifacts, REASON_DEV_CACHE)),
        RootKind::Cache
        | RootKind::Support
        | RootKind::Logs
        | RootKind::AppData
        | RootKind::SystemFiles => None,
    }
}

fn root_child_at(kind: RootKind) -> At {
    match kind {
        RootKind::Cache => At::CacheChild,
        RootKind::Support => At::SupportChild,
        RootKind::Logs => At::LogsChild,
        RootKind::AppData => At::AppDataChild,
        RootKind::SystemFiles => At::SystemFileChild,
        RootKind::Model | RootKind::SystemData | RootKind::Dev => At::None,
    }
}

fn classify_cache_child(
    environment: &CleanupEnvironment,
    name: &str,
    kind: EntryKind,
    allocated: u64,
    age: i64,
) -> (CleanupCategory, SafetyLevel, &'static str) {
    if let Some(item) = classify_existing(name.as_bytes(), false, kind, allocated, age) {
        return item;
    }
    let profile = &environment.profile;
    if profile.matches_ai(name) {
        return (
            CleanupCategory::AiTools,
            SafetyLevel::Review,
            REASON_AI_CACHE,
        );
    }
    if profile.matches_dev(name) {
        return (
            CleanupCategory::DeveloperArtifacts,
            SafetyLevel::Review,
            REASON_DEV_CACHE,
        );
    }
    if profile.is_system_cache(name) {
        return (
            CleanupCategory::SystemData,
            SafetyLevel::Review,
            REASON_SYSTEM_DATA,
        );
    }
    if is_leftover(environment, name, age) {
        return (
            CleanupCategory::AppLeftovers,
            SafetyLevel::Review,
            REASON_LEFTOVER,
        );
    }
    (
        CleanupCategory::Caches,
        SafetyLevel::Review,
        REASON_APP_CACHE,
    )
}

fn support_child_action(
    environment: &CleanupEnvironment,
    name: &str,
    kind: EntryKind,
    allocated: u64,
    age: i64,
) -> ChildAction {
    if let Some(item) = classify_existing(name.as_bytes(), false, kind, allocated, age) {
        return ChildAction::Item(item.0, item.1, item.2);
    }
    let profile = &environment.profile;
    if profile.matches_dev(name) || profile.is_vendor_skip(name) || profile.is_support_skip(name) {
        return ChildAction::Descend { ai: false };
    }
    if profile.matches_ai(name) {
        if environment.has_installed_catalog()
            && age >= LEFTOVER_MIN_AGE_SECONDS
            && !environment.installed.is_installed(name)
        {
            return ChildAction::Item(
                CleanupCategory::AppLeftovers,
                SafetyLevel::Review,
                REASON_LEFTOVER,
            );
        }
        return ChildAction::Descend { ai: true };
    }
    if kind == EntryKind::Directory && is_leftover(environment, name, age) {
        return ChildAction::Item(
            CleanupCategory::AppLeftovers,
            SafetyLevel::Review,
            REASON_LEFTOVER,
        );
    }
    ChildAction::Descend { ai: false }
}

fn app_data_child_action(
    environment: &CleanupEnvironment,
    name: &str,
    kind: EntryKind,
    age: i64,
) -> Option<(CleanupCategory, SafetyLevel, &'static str)> {
    (kind == EntryKind::Directory && is_leftover(environment, name, age)).then_some((
        CleanupCategory::AppLeftovers,
        SafetyLevel::Review,
        REASON_LEFTOVER,
    ))
}

fn is_leftover(environment: &CleanupEnvironment, name: &str, age: i64) -> bool {
    let profile = &environment.profile;
    environment.has_installed_catalog()
        && age >= LEFTOVER_MIN_AGE_SECONDS
        && !is_apple_identity(name)
        && !profile.is_vendor_skip(name)
        && !profile.is_support_skip(name)
        && profile.is_leftover_candidate_name(name)
        && !environment.installed.is_installed(name)
}

fn is_apple_identity(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("com.apple.")
        || lower.starts_with("group.com.apple.")
        || lower.starts_with("icloud.")
}

fn is_ai_cache_like(name: &[u8], kind: EntryKind) -> bool {
    if kind == EntryKind::Directory {
        let lower = String::from_utf8_lossy(name).to_ascii_lowercase();
        AI_CACHE_DIRS.contains(&lower.as_str())
    } else {
        name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".log")
    }
}

fn is_thumbnail_cache(name: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(name).to_ascii_lowercase();
    lower.starts_with("thumbcache_") || lower.starts_with("iconcache_")
}

fn category_label(category: CleanupCategory) -> &'static str {
    match category {
        CleanupCategory::DeveloperArtifacts => "Developer artifacts",
        CleanupCategory::Caches => "Application caches",
        CleanupCategory::Logs => "Old logs",
        CleanupCategory::Temp => "Temporary files",
        CleanupCategory::AiTools => "AI tools",
        CleanupCategory::AppLeftovers => "Uninstalled app leftovers",
        CleanupCategory::SystemData => "System data",
        CleanupCategory::Installers => "Installers & disk images",
        CleanupCategory::OldDownloads => "Old downloads",
        CleanupCategory::OldFiles => "Old files",
        CleanupCategory::Duplicates => "Duplicate files",
        CleanupCategory::Structural => "Empty folders & broken links",
        CleanupCategory::CloudLocalCopies => "Downloaded cloud copies",
        CleanupCategory::LargeFiles => "Large files",
        CleanupCategory::Trash => "Trash",
        CleanupCategory::Manual => "Explorer",
    }
}

const INSTALLER_MIN_BYTES: u64 = 1024 * 1024;

fn has_installer_name(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    let ext = &name[dot + 1..];
    ext.eq_ignore_ascii_case(b"dmg")
        || ext.eq_ignore_ascii_case(b"pkg")
        || ext.eq_ignore_ascii_case(b"iso")
        || ext.eq_ignore_ascii_case(b"msi")
        || ext.eq_ignore_ascii_case(b"deb")
        || ext.eq_ignore_ascii_case(b"rpm")
        || ext.eq_ignore_ascii_case(b"appimage")
}

pub(crate) fn classify_existing(
    name: &[u8],
    in_downloads: bool,
    kind: EntryKind,
    allocated: u64,
    age_seconds: i64,
) -> Option<(CleanupCategory, SafetyLevel, &'static str)> {
    classify_existing_with_thresholds(
        name,
        in_downloads,
        kind,
        allocated,
        age_seconds,
        CleanupThresholds::default(),
    )
}

fn classify_existing_with_thresholds(
    name: &[u8],
    in_downloads: bool,
    kind: EntryKind,
    allocated: u64,
    age_seconds: i64,
    thresholds: CleanupThresholds,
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
        if allocated >= INSTALLER_MIN_BYTES && has_installer_name(name) {
            return Some((
                CleanupCategory::Installers,
                SafetyLevel::Review,
                "Disk images and installers can usually be removed once installed.",
            ));
        }
        if in_downloads && allocated > 0 && age_seconds > thresholds.old_download_seconds {
            return Some((
                CleanupCategory::OldDownloads,
                SafetyLevel::Review,
                "This download is older than your threshold. Check it before removing.",
            ));
        }
        if age_seconds > OLD_SECONDS && has_log_name(name) {
            return Some((
                CleanupCategory::Logs,
                SafetyLevel::Safe,
                "This log is older than 30 days.",
            ));
        }
        if allocated >= OLD_FILE_MIN_BYTES && age_seconds > thresholds.old_file_seconds {
            return Some((
                CleanupCategory::OldFiles,
                SafetyLevel::Review,
                "This file has not changed past your old-file threshold.",
            ));
        }
        if allocated >= thresholds.large_file_bytes {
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

/// Replace structural entries for redundant copies with their duplicate
/// entries and recompute the category totals.
pub fn apply_duplicates(scan: &mut CleanupScan, duplicates: DuplicateScan) {
    scan.duplicates_truncated |= duplicates.truncated;
    if duplicates.items.is_empty() {
        if !scan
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
        mark_truncated(&mut scan.truncated_categories, CleanupCategory::Duplicates);
    }
    scan.items.extend(items);
    scan.categories = summarize_categories(&scan.items);
}

pub fn apply_structural_clutter(
    tree: &Tree,
    scan: &mut CleanupScan,
    clutter: crate::duplicates::StructuralClutter,
    environment: &CleanupEnvironment,
) {
    if environment.is_category_excluded(CleanupCategory::Structural.as_str()) {
        return;
    }
    if clutter.empty_dirs.is_empty() && clutter.broken_symlinks.is_empty() {
        return;
    }
    let existing: HashSet<NodeId> = scan.items.iter().map(|item| item.node_id).collect();
    let mut additions = Vec::new();
    for (id, safety, reason) in clutter
        .broken_symlinks
        .into_iter()
        .map(|id| {
            (
                id,
                SafetyLevel::Safe,
                "Broken symbolic link whose target no longer exists.",
            )
        })
        .chain(
            clutter
                .empty_dirs
                .into_iter()
                .map(|id| (id, SafetyLevel::Review, "Empty folder containing no files.")),
        )
    {
        if existing.contains(&id) {
            continue;
        }
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        let path = tree.path(id);
        if environment.is_excluded(&path) {
            continue;
        }
        additions.push(CleanupItem {
            node_id: id,
            scan_id: scan.scan_id.clone(),
            category: CleanupCategory::Structural,
            safety,
            name: tree.name(id),
            path_b64: crate::store::encode_path(&path),
            path: path.display().to_string(),
            size: node.size,
            allocated: node.allocated,
            mtime: node.mtime,
            is_dir: node.kind == EntryKind::Directory,
            file_type: cleanup_file_type(tree.name_bytes(id), node.kind),
            reason: reason.to_owned(),
            duplicate: None,
        });
    }
    if additions.is_empty() {
        return;
    }
    let room = MAX_MERGED_CLEANUP_ITEMS.saturating_sub(scan.items.len());
    if additions.len() > room {
        additions.truncate(room);
        scan.truncated = true;
        mark_truncated(&mut scan.truncated_categories, CleanupCategory::Structural);
    }
    scan.items.extend(additions);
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
    environment: &CleanupEnvironment,
    options: &DuplicateOptions,
) -> CleanupScan {
    let mut scan = scan_tree_for_cleanup(tree, scan_id, environment);
    let candidates = collect_duplicate_candidates(tree, options.min_bytes);
    let duplicates = find_duplicates(candidates, scan_id, options);
    apply_duplicates(&mut scan, duplicates);
    scan
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return crate::paths::strip_verbatim(&canonical);
    }
    let mut tail: Vec<OsString> = Vec::new();
    let mut cursor = path;
    while let Some(name) = cursor.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        if let Ok(mut canonical) = std::fs::canonicalize(parent) {
            for component in tail.into_iter().rev() {
                canonical.push(component);
            }
            return crate::paths::strip_verbatim(&canonical);
        }
        cursor = parent;
    }
    crate::paths::strip_verbatim(path)
}

fn resolve_cleanup_target(path: &Path) -> Result<PathBuf> {
    let metadata = std::fs::symlink_metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            Error::NotFound(path.display().to_string())
        } else {
            Error::Io(err)
        }
    })?;
    let resolved = if metadata.file_type().is_symlink() {
        let parent = path
            .parent()
            .ok_or_else(|| Error::safety(format!("{} has no parent directory", path.display())))?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::safety(format!("{} has no file name", path.display())))?;
        std::fs::canonicalize(parent)?.join(name)
    } else {
        std::fs::canonicalize(path)?
    };
    // Windows hands back verbatim `\\?\` paths; comparisons against the
    // protected list and the ignore globs expect ordinary ones.
    Ok(crate::paths::strip_verbatim(&resolved))
}

/// The item's target as it is at execution time. A plan that was reviewed
/// recorded where its path resolved then; if the path resolves anywhere else
/// now, a directory on the way was swapped (a symlink planted in its place),
/// so the item is refused instead of followed.
fn checked_execution_target(item: &CleanupPlanItem) -> Result<PathBuf> {
    let target = plan_item_target(item)?;
    let resolved = resolve_cleanup_target(&target)?;
    if !item.resolved_b64.is_empty() {
        let approved = crate::store::decode_path(&item.resolved_b64)?;
        if resolved != approved {
            return Err(Error::safety(format!(
                "{} now resolves to {}; it changed since the cleanup was reviewed",
                target.display(),
                resolved.display()
            )));
        }
    }
    Ok(resolved)
}

/// Reject paths that are outside all scan roots, equal to a scan root, in
/// user-protected paths, or in protected system/app locations.
pub fn validate_path_for_cleanup(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<()> {
    validate_path_for_cleanup_with_protected(path, scan_roots, data_dir, &[])
}

pub fn validate_path_for_cleanup_with_protected(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<()> {
    validate_path_for_cleanup_inner(path, scan_roots, data_dir, user_protected, false)
}

/// Validate a target path belonging to an approved application uninstall or
/// reset plan. Keeps OS and root directories protected while allowing specific
/// application subdirectories under `C:\Program Files`, `C:\Program Files (x86)`,
/// and `C:\ProgramData` on Windows.
pub fn validate_app_uninstall_path(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<()> {
    validate_path_for_cleanup_inner(path, scan_roots, data_dir, &[], true)
}

/// [`validate_app_uninstall_path`] with the user's ignore list applied.
pub fn validate_app_uninstall_path_with_protected(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<()> {
    validate_path_for_cleanup_inner(path, scan_roots, data_dir, user_protected, true)
}

pub fn is_allowed_windows_app_subpath(path: &Path) -> bool {
    let raw = path.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'/' {
        return false;
    }
    let rest = &lower[3..];
    const ALLOWED_BASES: &[&str] = &["program files/", "program files (x86)/", "programdata/"];
    const BLOCKED_SUBDIRS: &[&str] = &[
        "common files",
        "windowsapps",
        "windows defender",
        "windows mail",
        "windows media player",
        "windows nt",
        "windows photo viewer",
        "windows portable devices",
        "windows sidebar",
        "windowspowershell",
        "internet explorer",
        "microsoft",
        "modifiablewindowsapps",
        "uninstall information",
        "package cache",
        "windows",
        "application data",
        "start menu",
    ];
    for base in ALLOWED_BASES {
        if let Some(after) = rest.strip_prefix(base) {
            let first = after.split('/').next().unwrap_or("");
            if first.is_empty() || first == "." || first == ".." {
                return false;
            }
            return !BLOCKED_SUBDIRS.contains(&first);
        }
    }
    false
}

pub fn is_allowed_macos_system_library_subpath(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim_end_matches('/');
    let Some(rest) = trimmed.strip_prefix("/Library/") else {
        return false;
    };
    const ALLOWED_DIRS: &[&str] = &[
        "Application Support/",
        "Caches/",
        "Preferences/",
        "LaunchAgents/",
        "LaunchDaemons/",
        "PrivilegedHelperTools/",
        "Frameworks/",
        "Audio/Plug-Ins/",
        "PreferencePanes/",
        "QuickLook/",
        "Internet Plug-Ins/",
        "Spotlight/",
    ];
    for base in ALLOWED_DIRS {
        if let Some(after) = rest.strip_prefix(base) {
            let first = after.split('/').next().unwrap_or("");
            if first.is_empty() || first == "." || first == ".." {
                return false;
            }
            let lower = first.to_ascii_lowercase();
            if lower.starts_with("com.apple.") || lower == "apple" || lower == "crashreporter" {
                return false;
            }
            return true;
        }
    }
    false
}

fn validate_path_for_cleanup_inner(
    path: &Path,
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
    allow_windows_app_subpath: bool,
) -> Result<()> {
    CleanupValidator::build(
        scan_roots,
        data_dir,
        user_protected,
        allow_windows_app_subpath,
    )
    .validate(path)
}

/// The cleanup safety rules for one plan, with the roots, data directory and
/// protected paths resolved and the ignore-list globs compiled once, so a plan
/// of thousands of items pays for that once rather than per item.
pub struct CleanupValidator {
    data_norm: PathBuf,
    roots: Vec<(PathBuf, Vec<u8>)>,
    protected_globs: Vec<globset::GlobMatcher>,
    protected_norm: Vec<PathBuf>,
    allow_windows_app_subpath: bool,
    home_norm: Option<PathBuf>,
}

impl CleanupValidator {
    /// The rules [`validate_path_for_cleanup_with_protected`] applies.
    pub fn new(scan_roots: &[PathBuf], data_dir: &Path, user_protected: &[PathBuf]) -> Self {
        Self::build(scan_roots, data_dir, user_protected, false)
    }

    fn build(
        scan_roots: &[PathBuf],
        data_dir: &Path,
        user_protected: &[PathBuf],
        allow_windows_app_subpath: bool,
    ) -> Self {
        let roots = scan_roots
            .iter()
            .map(|root| {
                let norm = canonicalize_best_effort(root);
                let key = path_key(&norm);
                (norm, key)
            })
            .collect();
        let mut protected_globs = Vec::new();
        let mut protected_norm = Vec::new();
        for protected in user_protected {
            let text = protected.to_string_lossy();
            let trimmed = text.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("category:")
                || trimmed.starts_with("CATEGORY:")
            {
                continue;
            }
            if trimmed.contains('*') || trimmed.contains('?') || trimmed.contains('[') {
                if let Ok(glob) = globset::Glob::new(trimmed) {
                    protected_globs.push(glob.compile_matcher());
                }
                continue;
            }
            protected_norm.push(canonicalize_best_effort(protected));
        }
        Self {
            data_norm: canonicalize_best_effort(data_dir),
            roots,
            protected_globs,
            protected_norm,
            allow_windows_app_subpath,
            home_norm: crate::volumes::home_dir().map(|home| canonicalize_best_effort(&home)),
        }
    }

    /// Reject a path outside every scan root, equal to one, in the data
    /// directory, on the ignore list, or in a protected system location.
    pub fn validate(&self, path: &Path) -> Result<()> {
        let resolved = resolve_cleanup_target(path)?;
        if path_is_under(&resolved, &self.data_norm) || path_is_under(&self.data_norm, &resolved) {
            return Err(Error::safety("DustBunny's data directory is protected"));
        }
        let resolved_key = path_key(&resolved);
        let inside_scope = self
            .roots
            .iter()
            .any(|(root, key)| path_is_under(&resolved, root) && resolved_key != *key);
        if !inside_scope {
            return Err(Error::safety(format!(
                "{} is outside the scan scope",
                path.display()
            )));
        }
        let ignored = || {
            Error::safety(format!(
                "{} is protected by your ignore list",
                path.display()
            ))
        };
        for matcher in &self.protected_globs {
            let matches_name = resolved
                .file_name()
                .is_some_and(|name| matcher.is_match(Path::new(name)));
            if matcher.is_match(&resolved) || matches_name {
                return Err(ignored());
            }
        }
        for protected in &self.protected_norm {
            if path_is_under(&resolved, protected) || path_is_under(protected, &resolved) {
                return Err(ignored());
            }
        }
        for protected in protected_paths() {
            let is_root = protected == Path::new("/");
            if (is_root && resolved == Path::new("/"))
                || (!is_root && path_is_under(&resolved, protected))
            {
                if self.allow_windows_app_subpath
                    && (is_allowed_windows_app_subpath(&resolved)
                        || is_allowed_macos_system_library_subpath(&resolved))
                {
                    continue;
                }
                return Err(Error::safety(format!(
                    "{} is a protected system location",
                    path.display()
                )));
            }
        }
        let home = self.home_norm.as_deref();
        let whole_directory = is_protected_unit(&resolved)
            || is_protected_unit(path)
            || home.is_some_and(|home| same_path(&resolved, home) || same_path(path, home));
        if whole_directory {
            return Err(Error::safety(format!(
                "{} cannot be removed as a whole",
                path.display()
            )));
        }
        Ok(())
    }
}

fn protected_paths() -> &'static [PathBuf] {
    static PROTECTED: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    PROTECTED.get_or_init(|| {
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
        paths
    })
}

/// Top-level directories that may be cleaned inside but never removed as a
/// whole: a scan of `/` offers their contents, not the folder itself.
fn protected_units() -> &'static [PathBuf] {
    static UNITS: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    UNITS.get_or_init(|| {
        vec![
            PathBuf::from("/Users"),
            PathBuf::from("/home"),
            PathBuf::from("/Applications"),
        ]
    })
}

fn is_protected_unit(path: &Path) -> bool {
    let key = path_key(path);
    protected_units().iter().any(|unit| path_key(unit) == key)
}

fn same_path(left: &Path, right: &Path) -> bool {
    path_key(left) == path_key(right)
}

pub fn plan_from_nodes(
    tree: &Tree,
    scan_id: &str,
    nodes: Vec<NodeId>,
    scan_roots: &[PathBuf],
    data_dir: &Path,
) -> Result<CleanupPlan> {
    plan_from_nodes_with_protected(tree, scan_id, nodes, scan_roots, data_dir, &[])
}

pub fn plan_from_nodes_with_protected(
    tree: &Tree,
    scan_id: &str,
    nodes: Vec<NodeId>,
    scan_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<CleanupPlan> {
    let selection = select_plan_nodes(tree, nodes)?;
    let validator = CleanupValidator::new(scan_roots, data_dir, user_protected);
    plan_from_selection(scan_id, selection, &validator)
}

/// What a cleanup plan needs from the scan tree, read under its lock so the
/// filesystem checks can run after the lock is released.
pub struct PlanSelection {
    /// Every live node the request named, each of which must pass validation.
    checked: Vec<(NodeId, PathBuf)>,
    /// The nodes the plan removes: no item sits inside another.
    selected: Vec<(NodeId, PathBuf, u64, bool)>,
}

/// Read the requested nodes out of the tree, dropping dead ones and any node
/// inside another selected node. Touches no file.
pub fn select_plan_nodes(tree: &Tree, nodes: Vec<NodeId>) -> Result<PlanSelection> {
    let mut seen = std::collections::HashSet::with_capacity(nodes.len());
    let mut selected_set = std::collections::HashSet::with_capacity(nodes.len());
    let mut selected_ancestors = std::collections::HashSet::new();
    let mut checked = Vec::new();
    let mut selected = Vec::new();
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
        checked.push((node, path.clone()));
        if selected_ancestors.contains(&node) {
            continue;
        }
        let mut has_selected_ancestor = false;
        let mut cursor = entry.parent;
        while cursor != crate::tree::NO_NODE && cursor != tree.root_id {
            if selected_set.contains(&cursor) {
                has_selected_ancestor = true;
                break;
            }
            cursor = tree.nodes[cursor as usize].parent;
        }
        if has_selected_ancestor {
            continue;
        }
        selected_set.insert(node);
        let mut ancestor = entry.parent;
        while ancestor != crate::tree::NO_NODE && ancestor != tree.root_id {
            if !selected_ancestors.insert(ancestor) {
                break;
            }
            ancestor = tree.nodes[ancestor as usize].parent;
        }
        selected.push((
            node,
            path,
            entry.allocated,
            entry.kind == EntryKind::Directory,
        ));
    }
    Ok(PlanSelection { checked, selected })
}

/// Validate a selection and turn it into a plan. Protected or out-of-scope
/// paths are excluded from `items` and reported in `blocked` so the caller can
/// explain them and let the user deselect them.
pub fn plan_from_selection(
    scan_id: &str,
    selection: PlanSelection,
    validator: &CleanupValidator,
) -> Result<CleanupPlan> {
    let mut failed: Vec<(NodeId, PathBuf, String)> = Vec::new();
    for (node_id, path) in &selection.checked {
        if let Err(err) = validator.validate(path) {
            failed.push((*node_id, path.clone(), err.to_string()));
        }
    }
    let mut items = Vec::with_capacity(selection.selected.len());
    let mut blocked = Vec::new();
    let mut blocked_ids = std::collections::HashSet::new();
    let mut warnings = Vec::new();
    let mut total = 0u64;
    for (node, path, allocated, is_dir) in selection.selected {
        let failure = failed.iter().find(|(failed_id, failed_path, _)| {
            *failed_id == node || (is_dir && path_is_under(failed_path, &path))
        });
        if let Some((_, _, reason)) = failure {
            blocked_ids.insert(node);
            blocked.push(CleanupBlockedItem {
                node_id: node,
                path: path.display().to_string(),
                reason: reason.clone(),
            });
            continue;
        }
        total = total.saturating_add(allocated);
        items.push(CleanupPlanItem {
            node_id: node,
            path: path.display().to_string(),
            path_b64: crate::store::encode_path(&path),
            resolved_b64: resolve_cleanup_target(&path)
                .map(|resolved| crate::store::encode_path(&resolved))
                .unwrap_or_default(),
            category: CleanupCategory::DeveloperArtifacts,
            safety: SafetyLevel::Review,
            allocated,
            is_dir,
        });
    }
    for (failed_id, failed_path, reason) in failed {
        if blocked_ids.insert(failed_id) {
            blocked.push(CleanupBlockedItem {
                node_id: failed_id,
                path: failed_path.display().to_string(),
                reason,
            });
        }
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
        blocked,
    })
}

/// Move selected paths to the OS trash. Returns per-path results. This is the
/// default cleanup mode and is intentionally the only mode used by the GUI
/// without an extra permanent-delete confirmation.
///
/// The whole plan travels as one trash command where the platform allows it:
/// macOS hands the batch to Finder in a single AppleScript `delete`, so a
/// multi-item cleanup is one Finder operation — one trash sound and one undo
/// step — rather than one per item.
pub fn trash_paths(plan: &CleanupPlan) -> CleanupResult {
    trash_paths_with_progress(plan, |_| {})
}

/// How far a trash run has got, reported after each command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashProgress {
    pub done: usize,
    pub total: usize,
}

/// [`trash_paths`], reporting progress after every batch.
pub fn trash_paths_with_progress(
    plan: &CleanupPlan,
    on_progress: impl FnMut(TrashProgress),
) -> CleanupResult {
    trash_paths_using(plan, on_progress, |paths| {
        trash::delete_all(paths.iter().copied()).map_err(|err| err.to_string())
    })
}

fn trash_paths_using(
    plan: &CleanupPlan,
    mut on_progress: impl FnMut(TrashProgress),
    mut trasher: impl FnMut(&[&Path]) -> std::result::Result<(), String>,
) -> CleanupResult {
    let mut failures: Vec<Option<String>> = vec![None; plan.items.len()];
    let mut pending: Vec<usize> = Vec::new();
    let mut paths: Vec<PathBuf> = Vec::with_capacity(plan.items.len());
    for (index, item) in plan.items.iter().enumerate() {
        match checked_execution_target(item) {
            Ok(path) => {
                if std::fs::symlink_metadata(&path).is_err() {
                    failures[index] = Some("the item no longer exists".to_owned());
                } else {
                    pending.push(index);
                }
                paths.push(path);
            }
            Err(err) => {
                failures[index] = Some(match err {
                    Error::NotFound(_) => "the item no longer exists".to_owned(),
                    other => other.to_string(),
                });
                paths.push(PathBuf::new());
            }
        }
    }
    let total = plan.items.len();
    let mut done = total - pending.len();
    for batch in trash_batches(&plan.items, &pending) {
        let batch = &pending[batch];
        trash_batch(&paths, batch, &mut failures, &mut trasher);
        done += batch.len();
        on_progress(TrashProgress { done, total });
    }
    let mut result = CleanupResult {
        token: plan.token.clone(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: crate::now_rfc3339(),
    };
    for (index, item) in plan.items.iter().enumerate() {
        match &failures[index] {
            Some(message) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message: message.clone(),
                });
            }
            None => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(item.allocated);
            }
        }
    }
    result.finished_at = crate::now_rfc3339();
    result
}

/// Path text one trash command may carry. Finder receives every path of a
/// batch as a single AppleScript argument, so this stays well below the
/// argument limit while keeping realistic plans in one command.
const TRASH_BATCH_BYTES: usize = 256 * 1024;
/// Items one trash command may carry, so a large plan reports progress and a
/// slow Finder operation is not one unbroken wait.
const TRASH_BATCH_ITEMS: usize = 500;

fn trash_batches(items: &[CleanupPlanItem], pending: &[usize]) -> Vec<std::ops::Range<usize>> {
    let mut batches = Vec::new();
    let mut start = 0;
    let mut budget = 0;
    for (position, index) in pending.iter().enumerate() {
        let cost = items[*index].path.len() + 16;
        if position > start
            && (budget + cost > TRASH_BATCH_BYTES || position - start >= TRASH_BATCH_ITEMS)
        {
            batches.push(start..position);
            start = position;
            budget = 0;
        }
        budget += cost;
    }
    if start < pending.len() {
        batches.push(start..pending.len());
    }
    batches
}

/// Trash one batch. When the command fails, the items still in place are split
/// in half and each half is sent again, so one bad item costs a few commands
/// instead of one command per item, and the rest still go as one undo step
/// each.
fn trash_batch(
    paths: &[PathBuf],
    batch: &[usize],
    failures: &mut [Option<String>],
    trasher: &mut impl FnMut(&[&Path]) -> std::result::Result<(), String>,
) {
    let present: Vec<usize> = batch
        .iter()
        .copied()
        .filter(|index| std::fs::symlink_metadata(&paths[*index]).is_ok())
        .collect();
    if present.is_empty() {
        return;
    }
    let batch_paths: Vec<&Path> = present
        .iter()
        .map(|index| paths[*index].as_path())
        .collect();
    let Err(message) = trasher(&batch_paths) else {
        return;
    };
    let remaining: Vec<usize> = present
        .into_iter()
        .filter(|index| std::fs::symlink_metadata(&paths[*index]).is_ok())
        .collect();
    match remaining.len() {
        0 => {}
        1 if batch.len() == 1 => failures[remaining[0]] = Some(message),
        _ => {
            let (left, right) = remaining.split_at(remaining.len().div_ceil(2));
            trash_batch(paths, left, failures, trasher);
            trash_batch(paths, right, failures, trasher);
        }
    }
}

/// Permanent deletion is available only after the caller receives an explicit
/// confirmation token from the UI. Symlinks are unlinked, never followed.
pub fn delete_paths_permanently(plan: &CleanupPlan) -> CleanupResult {
    delete_paths_permanently_with_progress(plan, &[], |_| {})
}

/// Entry-level progress for a permanent delete. `done` counts entries that
/// have left the filesystem; `total` comes from the scan tree's counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteProgress {
    pub done: u64,
    pub total: u64,
}

/// How many entries one plan item should remove, taken from the scan tree so
/// a delete reports progress without a counting pass over the disk.
#[derive(Clone, Copy, Debug, Default)]
pub struct RemovalOutline {
    total: u64,
}

impl RemovalOutline {
    pub fn total(&self) -> u64 {
        self.total.max(1)
    }
}

pub fn removal_outline(tree: &Tree, id: NodeId) -> RemovalOutline {
    let total = match tree.node(id) {
        Some(node) if node.kind == EntryKind::Directory => {
            u64::from(node.file_count) + u64::from(node.dir_count)
        }
        Some(_) => 1,
        None => 0,
    };
    RemovalOutline { total }
}

fn remove_file_entry(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        #[cfg(windows)]
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => clear_readonly(path)
            .and_then(|()| std::fs::remove_file(path))
            .map_err(|_| err),
        other => other,
    }
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly(path: &Path) -> std::io::Result<()> {
    let mut permissions = std::fs::symlink_metadata(path)?.permissions();
    if !permissions.readonly() {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    }
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions)
}

fn remove_symlink(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if cfg!(windows) => std::fs::remove_dir(path).map_err(|_| err),
        other => other,
    }
}

struct DeleteMeter<'a, F: FnMut(DeleteProgress)> {
    done: u64,
    total: u64,
    since_check: u64,
    last: Instant,
    on_progress: &'a mut F,
}

impl<F: FnMut(DeleteProgress)> DeleteMeter<'_, F> {
    fn advance(&mut self, entries: u64) {
        self.done = self.done.saturating_add(entries);
        self.since_check = self.since_check.saturating_add(entries);
        if self.since_check >= 64 && self.last.elapsed() >= Duration::from_millis(100) {
            self.emit();
            self.since_check = 0;
        }
    }

    fn emit(&mut self) {
        (self.on_progress)(DeleteProgress {
            done: self.done.min(self.total),
            total: self.total,
        });
        self.last = Instant::now();
    }
}

fn remove_item<F: FnMut(DeleteProgress)>(
    path: &Path,
    meter: &mut DeleteMeter<'_, F>,
) -> std::io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        remove_symlink(path)
    } else if metadata.is_dir() {
        crate::safe_remove::remove_tree(path, &mut || meter.advance(1))
    } else {
        remove_file_entry(path)
    }
}

/// [`delete_paths_permanently`], reporting entry-level progress. `outlines`
/// pairs with `plan.items` by index; an item without one is removed whole and
/// counts as one entry. Each item is checked again right before its removal.
pub fn delete_paths_permanently_with_progress(
    plan: &CleanupPlan,
    outlines: &[RemovalOutline],
    mut on_progress: impl FnMut(DeleteProgress),
) -> CleanupResult {
    let mut result = CleanupResult {
        token: plan.token.clone(),
        removed: 0,
        failed: 0,
        bytes: 0,
        errors: Vec::new(),
        finished_at: crate::now_rfc3339(),
    };
    let total = (0..plan.items.len())
        .map(|index| outlines.get(index).map_or(1, RemovalOutline::total))
        .fold(0u64, u64::saturating_add);
    let mut meter = DeleteMeter {
        done: 0,
        total,
        since_check: 0,
        last: Instant::now(),
        on_progress: &mut on_progress,
    };
    meter.emit();
    for (index, item) in plan.items.iter().enumerate() {
        let outline = outlines.get(index);
        let item_start = meter.done;
        let outcome = checked_execution_target(item)
            .map_err(|err| err.to_string())
            .and_then(|path| remove_item(&path, &mut meter).map_err(|err| err.to_string()));
        let item_total = outline.map_or(1, RemovalOutline::total);
        meter.advance(item_total.saturating_sub(meter.done.saturating_sub(item_start)));
        match outcome {
            Ok(()) => {
                result.removed += 1;
                result.bytes = result.bytes.saturating_add(item.allocated);
            }
            Err(message) => {
                result.failed += 1;
                result.errors.push(CleanupFailure {
                    path: item.path.clone(),
                    message,
                });
            }
        }
    }
    meter.emit();
    result.finished_at = crate::now_rfc3339();
    result
}

fn path_key(path: &Path) -> Vec<u8> {
    crate::paths::path_key(path)
}

/// The path a plan item names. Execution goes by the encoded bytes; the
/// display string is lossy and only for showing.
fn plan_item_target(item: &CleanupPlanItem) -> Result<PathBuf> {
    crate::store::decode_path(&item.path_b64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup_env::{
        CleanupEnvironment, InstalledApps, KnownDirs, PlatformKind, PlatformProfile,
    };
    use crate::tree::NewEntry;
    use std::fs;
    use std::fs::File;

    fn structural() -> CleanupEnvironment {
        CleanupEnvironment::empty()
    }

    fn summary_scan() -> CleanupScan {
        CleanupScan {
            scan_id: "scan-1".to_owned(),
            categories: vec![
                CategorySummary {
                    category: CleanupCategory::Caches,
                    label: "Application caches".to_owned(),
                    count: 4,
                    bytes: 4096,
                    safe_bytes: 4096,
                },
                CategorySummary {
                    category: CleanupCategory::Logs,
                    label: "Old logs".to_owned(),
                    count: 2,
                    bytes: 0,
                    safe_bytes: 0,
                },
            ],
            items: Vec::new(),
            truncated: false,
            duplicates_truncated: false,
            truncated_categories: Vec::new(),
        }
    }

    #[test]
    fn summary_record_skips_empty_categories_and_totals_the_rest() {
        let record = CleanupSummaryRecord::from_scan(&summary_scan(), vec!["/Users/me".to_owned()]);
        assert_eq!(record.bytes, 4096);
        assert_eq!(record.items, 4);
        assert_eq!(record.categories.len(), 1);
        assert_eq!(record.categories[0].category, CleanupCategory::Caches);
        assert!(!record.computed_at.is_empty());
    }

    #[test]
    fn journal_totals_skip_malformed_lines() {
        let journal = concat!(
            "{\"at\":\"2026-01-01T00:00:00Z\",\"bytes\":100,\"removed\":2}\n",
            "not an entry\n",
            "{\"at\":\"2026-01-02T00:00:00Z\",\"bytes\":50,\"removed\":1,\"failed\":1}\n",
        );
        let activity = summarize_journal(journal.as_bytes());
        assert_eq!(activity.total_bytes, 150);
        assert_eq!(activity.total_removed, 3);
        assert_eq!(activity.unknown_bytes, 150);
        assert_eq!(activity.unknown_removed, 3);
        assert_eq!(activity.trashed_bytes, 0);
        assert_eq!(activity.deleted_bytes, 0);
        assert_eq!(activity.session_count, 2);
        assert_eq!(activity.last_at.as_deref(), Some("2026-01-02T00:00:00Z"));
    }

    #[test]
    fn journal_page_returns_newest_first_and_paginates() {
        let journal = concat!(
            "{\"at\":\"2026-01-01T00:00:00Z\",\"mode\":\"trash\",\"bytes\":100,\"removed\":1}\n",
            "bad json\n",
            "{\"at\":\"2026-01-02T00:00:00Z\",\"mode\":\"permanent\",\"bytes\":200,\"removed\":2}\n",
            "{\"at\":\"2026-01-03T00:00:00Z\",\"mode\":\"trash_empty\",\"bytes\":300,\"removed\":3}\n",
        );
        let page1 = read_journal_page(journal.as_bytes(), 0, 2);
        assert_eq!(page1.total, 3);
        assert!(page1.has_more);
        assert_eq!(page1.entries.len(), 2);
        assert_eq!(page1.entries[0].at, "2026-01-03T00:00:00Z");
        assert_eq!(page1.entries[0].mode, "trash_empty");
        assert_eq!(page1.entries[1].at, "2026-01-02T00:00:00Z");

        let page2 = read_journal_page(journal.as_bytes(), 2, 2);
        assert!(!page2.has_more);
        assert_eq!(page2.entries.len(), 1);
        assert_eq!(page2.entries[0].at, "2026-01-01T00:00:00Z");

        let activity = summarize_journal(journal.as_bytes());
        assert_eq!(activity.trashed_bytes, 100);
        assert_eq!(activity.deleted_bytes, 500);
    }

    #[test]
    fn custom_thresholds_adjust_large_file_detection() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/custom-thresh"), 0, 0, 0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        tree.insert_entry(
            root,
            NewEntry {
                name: b"medium.bin".to_vec(),
                kind: EntryKind::File,
                size: 120 * 1024 * 1024,
                allocated: 120 * 1024 * 1024,
                mtime: now,
                flags: 0,
            },
        );
        let default_scan = scan_tree_for_cleanup(&tree, "s1", &structural());
        assert!(default_scan.items.is_empty());

        let custom = CleanupThresholds {
            large_file_bytes: 100 * 1024 * 1024,
            ..CleanupThresholds::default()
        };
        let custom_scan = scan_tree_for_cleanup_with_thresholds(&tree, "s1", &structural(), custom);
        assert_eq!(custom_scan.items.len(), 1);
        assert_eq!(custom_scan.items[0].category, CleanupCategory::LargeFiles);
    }

    #[test]
    fn filters_journal_entries_to_scope_roots() {
        let journal = concat!(
            "{\"at\":\"2026-01-01T00:00:00Z\",\"bytes\":150,\"removed\":2,\"failed\":1,\"mode\":\"trash\",\"items\":[{\"path\":\"/Users/me/Downloads/a.zip\",\"allocated\":100},{\"path\":\"/Users/me/Music/b.mp3\",\"allocated\":50}]}\n",
            "{\"at\":\"2026-01-02T00:00:00Z\",\"bytes\":40,\"removed\":1,\"mode\":\"permanent\",\"items\":[{\"path\":\"/Users/me/Other/c.bin\",\"allocated\":40}]}\n",
            "{\"at\":\"2026-01-03T00:00:00Z\",\"bytes\":300,\"removed\":3,\"mode\":\"trash_empty\"}\n",
        );
        let entries = read_journal_entries(journal.as_bytes());
        let scoped =
            filter_journal_entries(entries.clone(), &[PathBuf::from("/Users/me/Downloads")]);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].bytes, 100);
        assert_eq!(scoped[0].removed, 1);
        assert_eq!(scoped[0].failed, 0);
        assert_eq!(scoped[0].items.len(), 1);
        assert_eq!(scoped[0].items[0].path, "/Users/me/Downloads/a.zip");

        let multi = filter_journal_entries(
            entries.clone(),
            &[
                PathBuf::from("/Users/me/Downloads"),
                PathBuf::from("/Users/me/Music"),
            ],
        );
        assert_eq!(multi.len(), 1);
        assert_eq!(multi[0].bytes, 150);
        assert_eq!(multi[0].removed, 2);
        assert_eq!(multi[0].failed, 1);

        let boundary = filter_journal_entries(entries.clone(), &[PathBuf::from("/Users/me/Down")]);
        assert!(boundary.is_empty());

        let activity = summarize_entries(&scoped);
        assert_eq!(activity.trashed_bytes, 100);
        assert_eq!(activity.session_count, 1);

        let all = filter_journal_entries(entries.clone(), &[]);
        assert_eq!(all.len(), 3);

        let page = journal_page_from_entries(scoped, 0, 10);
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].bytes, 100);
    }

    #[test]
    fn journal_splits_bytes_by_delete_mode() {
        let journal = concat!(
            "{\"at\":\"2026-01-01T00:00:00Z\",\"bytes\":100,\"removed\":2,\"mode\":\"trash\"}\n",
            "{\"at\":\"2026-01-02T00:00:00Z\",\"bytes\":50,\"removed\":1,\"mode\":\"permanent\"}\n",
            "{\"at\":\"2026-01-03T00:00:00Z\",\"bytes\":25,\"removed\":1}\n",
        );
        let activity = summarize_journal(journal.as_bytes());
        assert_eq!(activity.trashed_bytes, 100);
        assert_eq!(activity.trashed_removed, 2);
        assert_eq!(activity.deleted_bytes, 50);
        assert_eq!(activity.deleted_removed, 1);
        assert_eq!(activity.unknown_bytes, 25);
        assert_eq!(activity.unknown_removed, 1);
        assert_eq!(activity.total_bytes, 175);
        assert_eq!(activity.total_removed, 4);
        assert_eq!(activity.session_count, 3);
    }

    #[test]
    fn a_line_with_an_unfamiliar_mode_stays_unknown() {
        let journal =
            "{\"at\":\"2026-01-01T00:00:00Z\",\"bytes\":7,\"removed\":1,\"mode\":\"shred\"}\n";
        let activity = summarize_journal(journal.as_bytes());
        assert_eq!(activity.unknown_bytes, 7);
        assert_eq!(activity.trashed_bytes, 0);
        assert_eq!(activity.deleted_bytes, 0);
        assert_eq!(activity.total_bytes, 7);
    }

    #[test]
    fn empty_journal_has_no_activity() {
        let activity = summarize_journal("".as_bytes());
        assert_eq!(activity.total_bytes, 0);
        assert_eq!(activity.session_count, 0);
        assert_eq!(activity.last_at, None);
    }

    #[test]
    fn summary_record_round_trips_and_clears() {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-summary-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("last-summary.json");
        let record = CleanupSummaryRecord::from_scan(&summary_scan(), Vec::new());

        write_summary(&path, &record).unwrap();
        let read = read_summary(&path).expect("record");
        assert_eq!(read.scan_id, "scan-1");
        assert_eq!(read.bytes, 4096);

        clear_summary(&path);
        assert!(read_summary(&path).is_none());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn fake_home(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dustbunny-cleanup-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn platform_env(kind: PlatformKind, home: &Path, apps: &[(&str, &str)]) -> CleanupEnvironment {
        let known = KnownDirs::for_test(kind, home);
        let profile = PlatformProfile::standard(kind, &known);
        let installed = InstalledApps::from_entries(
            apps.iter()
                .map(|(id, name)| ((*id).to_owned(), (*name).to_owned())),
        );
        CleanupEnvironment::for_profile(profile, installed, Vec::new())
    }

    fn nested(fixture: &mut Fixture, names: &[&str]) -> NodeId {
        let mut current = fixture.root;
        for name in names {
            current = fixture.dir(current, name);
        }
        current
    }

    fn category(scan: &CleanupScan, name: &str) -> Option<CleanupCategory> {
        item(scan, name).map(|item| item.category)
    }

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
        let scan = scan_tree_for_cleanup(&tree, "scan", &structural());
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

    #[test]
    fn whole_directories_are_protected_but_their_contents_are_not() {
        for unit in ["/Applications", "/Users", "/home"] {
            assert!(is_protected_unit(Path::new(unit)), "{unit}");
        }
        for inside in [
            "/Applications/Example.app",
            "/Users/me/Library/Caches/com.acme.App",
            "/home/me/Downloads",
        ] {
            assert!(!is_protected_unit(Path::new(inside)), "{inside}");
        }
    }

    #[test]
    fn the_home_directory_cannot_be_removed_as_a_whole() {
        let home = crate::volumes::home_dir().expect("home directory");
        let root = home
            .ancestors()
            .last()
            .expect("filesystem root")
            .to_path_buf();
        #[cfg(windows)]
        let data = PathBuf::from(r"C:\dustbunny-cleanup-unit-test");
        #[cfg(not(windows))]
        let data = PathBuf::from("/dustbunny-cleanup-unit-test");
        let validator = CleanupValidator::new(&[root], &data, &[]);

        let err = validator.validate(&home).unwrap_err();
        assert!(err.to_string().contains("as a whole"), "{err}");
        assert!(
            validator.validate(&std::env::temp_dir()).is_ok(),
            "cleaning inside a whole directory stays allowed"
        );
    }

    struct Fixture {
        tree: Tree,
        root: NodeId,
    }

    impl Fixture {
        fn new() -> Self {
            Self::at(Path::new("/fixture"))
        }

        fn at(path: &Path) -> Self {
            let mut tree = Tree::new();
            let root = tree.add_scan_root(path, 0, 0, 1_700_000_000);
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

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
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

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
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

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
        assert!(scan.truncated);
        assert_eq!(
            scan.truncated_categories,
            vec![CleanupCategory::DeveloperArtifacts]
        );
        assert_eq!(scan.items.len(), MAX_CLEANUP_ITEMS);
        let summary = scan
            .categories
            .iter()
            .find(|summary| summary.category == CleanupCategory::DeveloperArtifacts)
            .unwrap();
        assert_eq!(summary.count, MAX_CLEANUP_ITEMS);
    }

    #[test]
    fn cap_flags_only_the_categories_that_lost_items() {
        let now = now_seconds();
        let old = now - 40 * 24 * 60 * 60;
        let mut fixture = Fixture::new();
        let root = fixture.root;
        fixture.file(root, "disk.vhdx", 2 * LARGE_FILE_BYTES, now);
        for index in 0..=MAX_CLEANUP_ITEMS {
            fixture.file(root, &format!("tiny-{index}.log"), 1024, old);
        }

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
        assert_eq!(
            item(&scan, "disk.vhdx").map(|item| item.category),
            Some(CleanupCategory::LargeFiles)
        );
        assert!(scan.truncated);
        assert_eq!(scan.truncated_categories, vec![CleanupCategory::Logs]);
    }

    #[test]
    fn cap_keeps_largest_items_across_late_subtrees() {
        let now = now_seconds();
        let old = now - 40 * 24 * 60 * 60;
        let mut fixture = Fixture::new();
        let root = fixture.root;
        let early = fixture.dir(root, "a-early");
        for index in 0..MAX_CLEANUP_ITEMS {
            fixture.file(early, &format!("tiny-{index}.log"), 1024, old);
        }
        let late = fixture.dir(root, "z-late");
        fixture.file(late, "huge.log", 200 * 1024 * 1024, old);

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
        assert!(scan.truncated);
        assert_eq!(scan.items.len(), MAX_CLEANUP_ITEMS);
        assert!(
            scan.items.iter().any(|entry| entry.name == "huge.log"),
            "largest late-DFS item must displace smaller entries"
        );
    }

    #[test]
    fn old_downloads_skips_zero_allocated_placeholders() {
        let now = now_seconds();
        let old = now - 40 * 24 * 60 * 60;
        let mut fixture = Fixture::new();
        let root = fixture.root;
        let downloads = fixture.dir(root, "Downloads");
        fixture
            .tree
            .insert_entry(
                downloads,
                NewEntry {
                    name: b"placeholder.dmg".to_vec(),
                    kind: EntryKind::File,
                    flags: 0,
                    size: 50 * 1024 * 1024,
                    allocated: 0,
                    mtime: old,
                },
            )
            .unwrap();
        fixture.file(downloads, "real.dmg", 4096, old);

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
        assert!(item(&scan, "placeholder.dmg").is_none());
        assert_eq!(
            item(&scan, "real.dmg").map(|entry| entry.category),
            Some(CleanupCategory::OldDownloads)
        );
    }

    #[test]
    fn validate_path_blocks_sibling_prefix_and_user_protected_paths() {
        let base = std::env::temp_dir().join(format!("dustbunny-val-{}", uuid::Uuid::now_v7()));
        let scan_root = base.join("project");
        let sibling_root = base.join("project2");
        let data_dir = base.join("data");
        let kept_dir = scan_root.join("keep");
        fs::create_dir_all(&kept_dir).unwrap();
        fs::create_dir_all(&sibling_root).unwrap();
        fs::create_dir_all(&data_dir).unwrap();

        let inside_file = scan_root.join("ok.txt");
        let sibling_file = sibling_root.join("escape.txt");
        let kept_file = kept_dir.join("secret.txt");
        fs::write(&inside_file, b"ok").unwrap();
        fs::write(&sibling_file, b"no").unwrap();
        fs::write(&kept_file, b"keep").unwrap();

        let roots = vec![scan_root.clone()];
        let user_protected = vec![kept_dir.clone()];

        assert!(
            validate_path_for_cleanup_with_protected(
                &inside_file,
                &roots,
                &data_dir,
                &user_protected
            )
            .is_ok()
        );
        assert!(
            validate_path_for_cleanup_with_protected(
                &sibling_file,
                &roots,
                &data_dir,
                &user_protected
            )
            .is_err(),
            "sibling prefix must not bypass scope"
        );
        assert!(
            validate_path_for_cleanup_with_protected(
                &kept_file,
                &roots,
                &data_dir,
                &user_protected
            )
            .is_err(),
            "user protected file must be refused"
        );

        #[cfg(unix)]
        {
            let broken_link = scan_root.join("broken-link");
            std::os::unix::fs::symlink(base.join("does-not-exist"), &broken_link).unwrap();
            assert!(
                validate_path_for_cleanup_with_protected(
                    &broken_link,
                    &roots,
                    &data_dir,
                    &user_protected
                )
                .is_ok(),
                "broken symlink inside scope should validate cleanly"
            );

            let external_link = scan_root.join("ext-link");
            std::os::unix::fs::symlink(&sibling_file, &external_link).unwrap();
            assert!(
                validate_path_for_cleanup_with_protected(
                    &external_link,
                    &roots,
                    &data_dir,
                    &user_protected
                )
                .is_ok(),
                "unlinking a symlink inside scope does not follow its target"
            );

            let dir_link = scan_root.join("dir-link");
            std::os::unix::fs::symlink(&sibling_root, &dir_link).unwrap();
            assert!(
                validate_path_for_cleanup_with_protected(
                    &dir_link.join("escape.txt"),
                    &roots,
                    &data_dir,
                    &user_protected
                )
                .is_err(),
                "file accessed through a symlinked directory outside scope must be refused"
            );
        }

        let _ = fs::remove_dir_all(base);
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

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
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
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &structural(), &options);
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

        let scan = scan_tree_for_cleanup_with_duplicates(
            &tree,
            "scan",
            &structural(),
            &DuplicateOptions::default(),
        );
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
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &structural(), &options);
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
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &structural(), &options);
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
        for name in ["one.bin", "two.bin", "three.bin"] {
            write_sparse(&root.join(name), 11 * 1024 * 1024);
        }

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        for name in ["one.bin", "two.bin", "three.bin"] {
            insert_file(&mut tree, scan_root, name, 11 * 1024 * 1024, 1_600_000_000);
        }

        let options = DuplicateOptions::default();
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &structural(), &options);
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

        let scan = scan_tree_for_cleanup(&tree, "scan", &structural());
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
        let scan = scan_tree_for_cleanup_with_duplicates(&tree, "scan", &structural(), &options);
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
    #[test]
    fn splits_the_macos_cache_root_and_classifies_children() {
        let home = fake_home("mac-cache");
        let environment = platform_env(
            PlatformKind::Macos,
            &home,
            &[
                ("com.claude.desktop", "Claude"),
                ("com.acme.Here", "Acme Here"),
            ],
        );
        let mut fixture = Fixture::at(&home);
        let library = nested(&mut fixture, &["Library"]);
        let caches = fixture.dir(library, "Caches");
        fixture.dir(caches, "Claude");
        fixture.dir(caches, "org.swift.swiftpm");
        fixture.dir(caches, "com.apple.Safari");
        fixture.dir(caches, "CloudKit");
        fixture.dir(caches, "com.acme.Gone");
        fixture.dir(caches, "com.acme.Here");
        let recent = now_seconds();
        fixture.entry(caches, "com.acme.Young", EntryKind::Directory, 0, recent);

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert!(item(&scan, "Caches").is_none());
        assert_eq!(category(&scan, "Claude"), Some(CleanupCategory::AiTools));
        assert_eq!(
            category(&scan, "org.swift.swiftpm"),
            Some(CleanupCategory::DeveloperArtifacts)
        );
        assert_eq!(
            category(&scan, "com.apple.Safari"),
            Some(CleanupCategory::Caches)
        );
        assert_eq!(
            category(&scan, "CloudKit"),
            Some(CleanupCategory::SystemData)
        );
        assert_eq!(
            category(&scan, "com.acme.Gone"),
            Some(CleanupCategory::AppLeftovers)
        );
        assert_eq!(
            category(&scan, "com.acme.Here"),
            Some(CleanupCategory::Caches)
        );
        assert_eq!(
            category(&scan, "com.acme.Young"),
            Some(CleanupCategory::Caches)
        );
        assert!(
            scan.items
                .iter()
                .all(|item| item.safety != SafetyLevel::Safe)
        );
    }

    #[test]
    fn keeps_ai_conversations_and_cleans_their_caches() {
        let home = fake_home("mac-ai");
        let environment = platform_env(
            PlatformKind::Macos,
            &home,
            &[("com.claude.desktop", "Claude")],
        );
        let mut fixture = Fixture::at(&home);
        let library = nested(&mut fixture, &["Library"]);
        let support = fixture.dir(library, "Application Support");
        let claude = fixture.dir(support, "Claude");
        fixture.dir(claude, "Cache");
        fixture.dir(claude, "logs");
        let conversations = fixture.dir(claude, "conversations");
        fixture.file(conversations, "chat.json", 1024, now_seconds());

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(category(&scan, "Cache"), Some(CleanupCategory::AiTools));
        assert_eq!(category(&scan, "logs"), Some(CleanupCategory::AiTools));
        assert!(item(&scan, "conversations").is_none());
        assert!(item(&scan, "chat.json").is_none());
    }

    #[test]
    fn treats_an_uninstalled_ai_app_data_dir_as_leftover() {
        let home = fake_home("mac-ai-gone");
        let environment = platform_env(PlatformKind::Macos, &home, &[("com.other.App", "Other")]);
        let mut fixture = Fixture::at(&home);
        let library = nested(&mut fixture, &["Library"]);
        let support = fixture.dir(library, "Application Support");
        fixture.dir(support, "Claude");

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(
            category(&scan, "Claude"),
            Some(CleanupCategory::AppLeftovers)
        );
    }

    #[test]
    fn classifies_diagnostics_and_old_logs() {
        let home = fake_home("mac-logs");
        let environment = platform_env(PlatformKind::Macos, &home, &[]);
        let mut fixture = Fixture::at(&home);
        let library = nested(&mut fixture, &["Library"]);
        let logs = fixture.dir(library, "Logs");
        fixture.dir(logs, "DiagnosticReports");
        let old = now_seconds() - 40 * 24 * 60 * 60;
        fixture.file(logs, "app.log", 64, old);

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(
            category(&scan, "DiagnosticReports"),
            Some(CleanupCategory::SystemData)
        );
        assert_eq!(category(&scan, "app.log"), Some(CleanupCategory::Logs));
        assert_eq!(
            item(&scan, "app.log").map(|item| item.safety),
            Some(SafetyLevel::Safe)
        );
    }

    #[test]
    fn classifies_linux_cache_config_and_flatpak_paths() {
        let home = fake_home("linux");
        let environment = platform_env(
            PlatformKind::Linux,
            &home,
            &[
                ("com.acme.Here", "Acme Here"),
                ("org.gnome.Here", "GNOME Here"),
            ],
        );
        let mut fixture = Fixture::at(&home);
        let root = fixture.root;
        let cache = fixture.dir(root, ".cache");
        fixture.dir(cache, "huggingface");
        fixture.dir(cache, "pip");
        fixture.dir(cache, "fontconfig");
        fixture.dir(cache, "com.acme.Gone");
        fixture.dir(cache, "com.acme.Here");
        let config = fixture.dir(root, ".config");
        fixture.dir(config, "com.acme.Gone");
        fixture.dir(config, "com.acme.Here");
        let app_data = nested(&mut fixture, &[".var", "app"]);
        fixture.dir(app_data, "org.gnome.Gone");
        fixture.dir(app_data, "org.gnome.Here");
        let pnpm = nested(&mut fixture, &[".local", "share", "pnpm"]);
        fixture.dir(pnpm, "store");
        let ollama = nested(&mut fixture, &[".ollama"]);
        fixture.dir(ollama, "models");

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(
            category(&scan, "huggingface"),
            Some(CleanupCategory::AiTools)
        );
        assert_eq!(
            category(&scan, "pip"),
            Some(CleanupCategory::DeveloperArtifacts)
        );
        assert_eq!(
            category(&scan, "fontconfig"),
            Some(CleanupCategory::SystemData)
        );
        assert_eq!(
            category(&scan, "org.gnome.Gone"),
            Some(CleanupCategory::AppLeftovers)
        );
        assert_eq!(
            category(&scan, "store"),
            Some(CleanupCategory::DeveloperArtifacts)
        );
        assert_eq!(category(&scan, "models"), Some(CleanupCategory::AiTools));
        assert!(
            scan.items
                .iter()
                .any(|item| item.path.contains("com.acme.Gone"))
        );
        assert!(!scan.items.iter().any(|item| item.name == "org.gnome.Here"));
    }

    #[test]
    fn classifies_windows_support_and_exact_roots() {
        let home = fake_home("windows");
        let environment = platform_env(
            PlatformKind::Windows,
            &home,
            &[("Claude", "Claude"), ("Spotify", "Spotify")],
        );
        let mut fixture = Fixture::at(&home);
        let root = fixture.root;
        let appdata = fixture.dir(root, "AppData");
        let local = fixture.dir(appdata, "Local");
        let claude = fixture.dir(local, "Claude");
        fixture.dir(claude, "Cache");
        fixture.dir(local, "CrashDumps");
        fixture.dir(local, "npm-cache");
        fixture.dir(local, "Temp");
        fixture.dir(local, "GoneApp");
        fixture.dir(local, "Spotify");
        let microsoft = fixture.dir(local, "Microsoft");
        let windows = fixture.dir(microsoft, "Windows");
        fixture.dir(windows, "WER");
        let explorer = fixture.dir(windows, "Explorer");
        fixture.file(explorer, "thumbcache_1.db", 1024, now_seconds());
        fixture.file(explorer, "other.txt", 1024, now_seconds());
        let packages = fixture.dir(local, "Packages");
        fixture.dir(packages, "Microsoft.WindowsCalculator_x");
        let programs = fixture.dir(local, "Programs");
        fixture.dir(programs, "SomeApp");
        let roaming = fixture.dir(appdata, "Roaming");
        fixture.dir(roaming, "GoneApp");
        fixture.dir(roaming, "Spotify");

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(category(&scan, "Cache"), Some(CleanupCategory::AiTools));
        assert_eq!(
            category(&scan, "CrashDumps"),
            Some(CleanupCategory::SystemData)
        );
        assert_eq!(
            category(&scan, "npm-cache"),
            Some(CleanupCategory::DeveloperArtifacts)
        );
        assert_eq!(category(&scan, "Temp"), Some(CleanupCategory::Temp));
        assert_eq!(category(&scan, "WER"), Some(CleanupCategory::SystemData));
        assert_eq!(
            category(&scan, "thumbcache_1.db"),
            Some(CleanupCategory::SystemData)
        );
        assert!(item(&scan, "other.txt").is_none());
        assert_eq!(
            scan.items
                .iter()
                .filter(|item| item.name == "GoneApp")
                .count(),
            2
        );
        assert!(!scan.items.iter().any(|item| item.name == "Spotify"));
        assert!(
            !scan
                .items
                .iter()
                .any(|item| item.name.starts_with("Microsoft.WindowsCalculator"))
        );
    }

    #[test]
    fn disables_leftovers_when_the_catalog_is_unavailable() {
        let home = fake_home("no-catalog");
        let environment = platform_env(PlatformKind::Macos, &home, &[]);
        let mut fixture = Fixture::at(&home);
        let library = nested(&mut fixture, &["Library"]);
        let caches = fixture.dir(library, "Caches");
        fixture.dir(caches, "com.acme.Gone");
        let support = fixture.dir(library, "Application Support");
        fixture.dir(support, "GoneApp");

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(
            category(&scan, "com.acme.Gone"),
            Some(CleanupCategory::Caches)
        );
        assert!(item(&scan, "GoneApp").is_none());
        assert!(
            !scan
                .categories
                .iter()
                .any(|summary| summary.category == CleanupCategory::AppLeftovers)
        );
    }

    #[test]
    fn detects_platform_roots_when_scanning_above_home() {
        let home = fake_home("above");
        let parent = home.parent().unwrap().to_path_buf();
        let environment = platform_env(PlatformKind::Macos, &home, &[]);
        let mut fixture = Fixture::at(&parent);
        let home_name = home.file_name().unwrap().to_str().unwrap();
        let home_node = fixture.dir(fixture.root, home_name);
        let library = fixture.dir(home_node, "Library");
        let caches = fixture.dir(library, "Caches");
        fixture.dir(caches, "Claude");

        let scan = scan_tree_for_cleanup(&fixture.tree, "scan", &environment);
        assert_eq!(category(&scan, "Claude"), Some(CleanupCategory::AiTools));
    }

    fn trash_plan(paths: &[String]) -> CleanupPlan {
        CleanupPlan {
            token: "token".to_owned(),
            scan_id: "scan".to_owned(),
            total_allocated: paths.len() as u64 * 10,
            warnings: Vec::new(),
            blocked: Vec::new(),
            items: paths
                .iter()
                .enumerate()
                .map(|(index, path)| CleanupPlanItem {
                    node_id: index as NodeId,
                    path: path.clone(),
                    path_b64: crate::store::encode_path(Path::new(path)),
                    resolved_b64: String::new(),
                    category: CleanupCategory::Caches,
                    safety: SafetyLevel::Review,
                    allocated: 10,
                    is_dir: false,
                })
                .collect(),
        }
    }

    #[test]
    fn trash_reports_items_that_vanished_instead_of_dropping_the_plan() {
        let dir = std::env::temp_dir().join(format!("dustbunny-trash-{}", std::process::id()));
        let plan = trash_plan(&[
            dir.join("gone-a").display().to_string(),
            dir.join("gone-b").display().to_string(),
        ]);

        let result = trash_paths(&plan);

        assert_eq!(result.removed, 0);
        assert_eq!(result.failed, 2);
        assert_eq!(result.bytes, 0);
        assert!(
            result
                .errors
                .iter()
                .all(|error| error.message.contains("no longer exists"))
        );
    }

    #[test]
    fn trash_sends_a_typical_plan_as_one_command() {
        let paths: Vec<String> = (0..60)
            .map(|index| format!("/Users/me/Library/Caches/com.acme.App{index:02}/file.bin"))
            .collect();
        let plan = trash_plan(&paths);
        let pending: Vec<usize> = (0..plan.items.len()).collect();

        let batches = trash_batches(&plan.items, &pending);

        assert_eq!(batches, vec![0..60]);
    }

    #[test]
    fn trash_caps_a_command_at_its_item_limit() {
        let paths: Vec<String> = (0..1200).map(|index| format!("/tmp/f{index}")).collect();
        let plan = trash_plan(&paths);
        let pending: Vec<usize> = (0..plan.items.len()).collect();

        let batches = trash_batches(&plan.items, &pending);

        assert_eq!(batches, vec![0..500, 500..1000, 1000..1200]);
    }

    #[test]
    fn a_failed_trash_command_is_bisected_around_the_bad_item() {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-trash-bisect-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let dir = crate::paths::strip_verbatim(&fs::canonicalize(&dir).unwrap());
        let paths: Vec<String> = (0..64)
            .map(|index| {
                let path = dir.join(format!("item-{index:02}"));
                fs::write(&path, b"x").unwrap();
                path.display().to_string()
            })
            .collect();
        let bad = paths[37].clone();
        let plan = trash_plan(&paths);
        let mut calls = 0;
        let mut reports = Vec::new();

        let result = trash_paths_using(
            &plan,
            |progress| reports.push(progress),
            |batch| {
                calls += 1;
                if batch
                    .iter()
                    .any(|path| path.as_os_str() == OsStr::new(&bad))
                {
                    return Err("Finder refused an item".to_owned());
                }
                for path in batch {
                    fs::remove_file(path).unwrap();
                }
                Ok(())
            },
        );

        assert_eq!(result.removed, 63);
        assert_eq!(result.failed, 1);
        assert_eq!(result.errors[0].path, bad);
        assert!(calls <= 1 + 2 * 6, "bisection took {calls} commands");
        assert_eq!(
            reports.last(),
            Some(&TrashProgress {
                done: 64,
                total: 64
            })
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn app_uninstall_validation_applies_the_user_protect_list() {
        let root = temp_root("app-protect");
        let launch_agents = root.join("LaunchAgents");
        fs::create_dir_all(&launch_agents).unwrap();
        let target = launch_agents.join("com.acme.agent.plist");
        fs::write(&target, b"plist").unwrap();
        let roots = vec![launch_agents.clone()];
        let data_dir = temp_root("app-protect-data");
        fs::create_dir_all(&data_dir).unwrap();

        validate_app_uninstall_path_with_protected(&target, &roots, &data_dir, &[])
            .expect("an unprotected app path is allowed inside its root");
        let refused = validate_app_uninstall_path_with_protected(
            &target,
            &roots,
            &data_dir,
            std::slice::from_ref(&target),
        );
        assert!(
            matches!(refused, Err(Error::Safety(_))),
            "a user-protected path must be refused: {refused:?}"
        );
        assert!(target.exists());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data_dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_executes_the_encoded_path_not_the_lossy_display_name() {
        use std::os::unix::ffi::OsStrExt;
        let dir = temp_root("lossy-delete");
        fs::create_dir_all(&dir).unwrap();
        let dir = fs::canonicalize(&dir).unwrap();
        let real = dir.join("real-caf\u{E9}.txt");
        let decoy = dir.join("decoy-caf\u{FFFD}.txt");
        fs::write(&real, b"real").unwrap();
        fs::write(&decoy, b"decoy").unwrap();
        // The display string is lossy, so it can name a different sibling; the
        // encoded bytes are what the plan actually approved.
        let item = CleanupPlanItem {
            node_id: 0,
            path: decoy.display().to_string(),
            path_b64: crate::store::encode_path(&real),
            resolved_b64: String::new(),
            category: CleanupCategory::Caches,
            safety: SafetyLevel::Safe,
            allocated: 4,
            is_dir: false,
        };
        let plan = CleanupPlan {
            token: "token".to_owned(),
            scan_id: "scan".to_owned(),
            items: vec![item],
            total_allocated: 4,
            warnings: Vec::new(),
            blocked: Vec::new(),
        };

        let mut trashed: Option<Vec<u8>> = None;
        let result = trash_paths_using(
            &plan,
            |_| {},
            |paths| {
                trashed = paths
                    .first()
                    .map(|path| path.as_os_str().as_bytes().to_vec());
                Ok(())
            },
        );
        assert_eq!(result.removed, 1);
        assert_eq!(trashed, Some(real.as_os_str().as_bytes().to_vec()));

        let result = delete_paths_permanently(&plan);
        assert_eq!(result.removed, 1);
        assert!(!real.exists());
        assert!(
            decoy.exists(),
            "the lossy display name must not delete its sibling"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn plan_from_selection_separates_protected_items_into_blocked() {
        let root = temp_root("plan-blocked");
        let data = temp_root("plan-blocked-data");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&data).unwrap();
        let safe = root.join("safe.tmp");
        let kept = root.join("protected.txt");
        fs::write(&safe, b"1234").unwrap();
        fs::write(&kept, b"5678").unwrap();

        let validator = CleanupValidator::new(
            std::slice::from_ref(&root),
            &data,
            std::slice::from_ref(&kept),
        );
        let selection = PlanSelection {
            checked: vec![(1, safe.clone()), (2, kept.clone())],
            selected: vec![(1, safe, 4, false), (2, kept, 4, false)],
        };
        let plan = plan_from_selection("scan", selection, &validator).unwrap();

        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].node_id, 1);
        assert_eq!(plan.total_allocated, 4);
        assert_eq!(plan.blocked.len(), 1);
        assert_eq!(plan.blocked[0].node_id, 2);
        assert!(plan.blocked[0].reason.contains("protected"));

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    #[test]
    fn deletion_refuses_a_target_whose_parent_became_a_symlink() {
        let root = temp_root("swapped-parent");
        fs::create_dir_all(&root).unwrap();
        let cache = root.join("cache");
        let keep = root.join("keep");
        fs::create_dir_all(&cache).unwrap();
        fs::create_dir_all(&keep).unwrap();
        fs::write(cache.join("item.txt"), b"planned").unwrap();
        fs::write(keep.join("item.txt"), b"keep me").unwrap();
        let planned = cache.join("item.txt");
        let root = fs::canonicalize(&root).unwrap();
        let planned = fs::canonicalize(&planned).unwrap();
        let cache = root.join("cache");
        let keep = root.join("keep");
        let data_dir = temp_root("swapped-parent-data");
        fs::create_dir_all(&data_dir).unwrap();
        let validator = CleanupValidator::new(std::slice::from_ref(&root), &data_dir, &[]);
        let selection = PlanSelection {
            checked: vec![(1, planned.clone())],
            selected: vec![(0, planned.clone(), 4, false)],
        };
        let plan = plan_from_selection("scan", selection, &validator).unwrap();

        let mut commands = 0usize;
        let result = trash_paths_using(
            &plan,
            |_| {},
            |_| {
                commands += 1;
                Ok(())
            },
        );
        assert_eq!((result.removed, result.failed, commands), (1, 0, 1));

        fs::rename(&cache, root.join("cache-old")).unwrap();
        std::os::unix::fs::symlink(&keep, &cache).unwrap();

        let mut commands = 0usize;
        let result = trash_paths_using(
            &plan,
            |_| {},
            |_| {
                commands += 1;
                Ok(())
            },
        );
        assert_eq!((result.removed, result.failed, commands), (0, 1, 0));

        let result = delete_paths_permanently(&plan);
        assert_eq!((result.removed, result.failed), (0, 1));
        assert!(
            keep.join("item.txt").is_file(),
            "must not delete through the swapped parent"
        );
        assert!(root.join("cache-old/item.txt").is_file());
        let _ = fs::remove_dir_all(root);
    }

    fn mirror_dir(tree: &mut Tree, parent: NodeId, dir: &Path) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap())
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let file_type = entry.file_type().unwrap();
            let kind = crate::platform::entry_kind(file_type);
            let id = tree
                .insert_entry(
                    parent,
                    NewEntry {
                        name: crate::paths::OsBytes::from_os(&entry.file_name()).0,
                        kind,
                        flags: 0,
                        size: 1,
                        allocated: 1,
                        mtime: 0,
                    },
                )
                .unwrap();
            if kind == EntryKind::Directory {
                mirror_dir(tree, id, &entry.path());
            }
        }
    }

    fn mirrored_outline(root: &Path) -> RemovalOutline {
        let mut tree = Tree::new();
        let id = tree.add_scan_root(root, 0, 0, 0);
        mirror_dir(&mut tree, id, root);
        removal_outline(&tree, id)
    }

    fn delete_with_progress(
        root: &Path,
        outline: RemovalOutline,
    ) -> (CleanupResult, Vec<DeleteProgress>) {
        let mut plan = trash_plan(&[root.display().to_string()]);
        plan.items[0].is_dir = true;
        let mut reports = Vec::new();
        let result = delete_paths_permanently_with_progress(&plan, &[outline], |progress| {
            reports.push(progress)
        });
        (result, reports)
    }

    #[test]
    fn permanent_delete_reports_entry_progress_from_zero_to_total() {
        let root = temp_root("delete-progress");
        fs::create_dir_all(root.join("nested/deeper")).unwrap();
        fs::write(root.join("one.txt"), b"1").unwrap();
        fs::write(root.join("nested/two.txt"), b"2").unwrap();
        fs::write(root.join("nested/deeper/three.txt"), b"3").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("missing"), root.join("nested/link")).unwrap();
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let outline = mirrored_outline(&root);
        #[cfg(unix)]
        let total = 7;
        #[cfg(not(unix))]
        let total = 6;
        assert_eq!(outline.total(), total);

        let (result, reports) = delete_with_progress(&root, outline);

        assert_eq!((result.removed, result.failed), (1, 0));
        assert!(!root.exists());
        assert_eq!(reports.first(), Some(&DeleteProgress { done: 0, total }));
        assert_eq!(reports.last(), Some(&DeleteProgress { done: total, total }));
        assert!(reports.windows(2).all(|pair| pair[0].done <= pair[1].done));
    }

    #[cfg(unix)]
    #[test]
    fn permanent_delete_with_progress_does_not_follow_tree_symlinks() {
        let root = temp_root("delete-progress-symlink");
        fs::create_dir_all(root.join("tree/nested")).unwrap();
        fs::create_dir_all(root.join("outside")).unwrap();
        fs::write(root.join("outside/keep.txt"), b"keep").unwrap();
        fs::write(root.join("tree/nested/real.txt"), b"real").unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("tree/nested/link")).unwrap();
        let tree = crate::paths::strip_verbatim(&fs::canonicalize(root.join("tree")).unwrap());
        let outline = mirrored_outline(&tree);

        let (result, reports) = delete_with_progress(&tree, outline);

        assert_eq!((result.removed, result.failed), (1, 0));
        assert!(!tree.exists());
        assert!(root.join("outside/keep.txt").is_file());
        assert_eq!(reports.last(), Some(&DeleteProgress { done: 4, total: 4 }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn permanent_delete_with_progress_removes_a_large_tree() {
        let root = temp_root("delete-progress-large");
        fs::create_dir_all(root.join("bulk")).unwrap();
        let files = 1500;
        for index in 0..files {
            fs::write(root.join("bulk").join(format!("f{index}")), b"x").unwrap();
        }
        fs::write(root.join("top.txt"), b"x").unwrap();
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let outline = mirrored_outline(&root);
        let total = files as u64 + 3;
        assert_eq!(outline.total(), total);

        let (result, reports) = delete_with_progress(&root, outline);

        assert_eq!((result.removed, result.failed), (1, 0));
        assert!(!root.exists());
        assert_eq!(reports.first(), Some(&DeleteProgress { done: 0, total }));
        assert_eq!(reports.last(), Some(&DeleteProgress { done: total, total }));
    }

    #[test]
    fn permanent_delete_with_progress_survives_entries_that_changed_since_the_scan() {
        let root = temp_root("delete-progress-churn");
        fs::create_dir_all(root.join("bulk/sub")).unwrap();
        for index in 0..1500 {
            fs::write(root.join("bulk").join(format!("f{index}")), b"x").unwrap();
        }
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let outline = mirrored_outline(&root);
        fs::remove_file(root.join("bulk/f0")).unwrap();
        fs::remove_dir(root.join("bulk/sub")).unwrap();
        fs::write(root.join("bulk/new-after-scan"), b"new").unwrap();
        fs::create_dir_all(root.join("bulk/new-dir")).unwrap();
        fs::write(root.join("bulk/new-dir/inner"), b"new").unwrap();

        let (result, _) = delete_with_progress(&root, outline);

        assert_eq!(
            (result.removed, result.failed),
            (1, 0),
            "{:?}",
            result.errors
        );
        assert!(!root.exists());
    }

    #[test]
    fn permanent_delete_with_progress_removes_read_only_files() {
        let root = temp_root("delete-progress-readonly");
        fs::create_dir_all(root.join("bulk")).unwrap();
        for index in 0..1500 {
            let path = root.join("bulk").join(format!("f{index}"));
            fs::write(&path, b"x").unwrap();
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&path, permissions).unwrap();
        }
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let outline = mirrored_outline(&root);

        let (result, _) = delete_with_progress(&root, outline);

        assert_eq!(
            (result.removed, result.failed),
            (1, 0),
            "{:?}",
            result.errors
        );
        assert!(!root.exists());
    }

    #[test]
    fn permanent_delete_without_an_outline_counts_each_item_once() {
        let root = temp_root("delete-progress-no-outline");
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(root.join("nested/file"), b"x").unwrap();
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let mut plan = trash_plan(&[root.display().to_string()]);
        plan.items[0].is_dir = true;
        let mut reports = Vec::new();

        let result =
            delete_paths_permanently_with_progress(&plan, &[], |progress| reports.push(progress));

        assert_eq!((result.removed, result.failed), (1, 0));
        assert!(!root.exists());
        assert_eq!(reports.last(), Some(&DeleteProgress { done: 1, total: 1 }));
    }

    #[test]
    fn trash_splits_a_command_that_would_outgrow_the_argument_limit() {
        let long = format!("/tmp/{}", "a".repeat(TRASH_BATCH_BYTES));
        let plan = trash_plan(&[long.clone(), long.clone(), long]);
        let pending: Vec<usize> = (0..plan.items.len()).collect();

        let batches = trash_batches(&plan.items, &pending);

        assert_eq!(batches.len(), 3);
        assert!(batches.iter().all(|batch| batch.len() == 1));
    }

    #[test]
    fn trash_batches_never_exceed_the_command_budget_when_they_split() {
        let long = format!("/tmp/{}", "b".repeat(TRASH_BATCH_BYTES / 2));
        let plan = trash_plan(&vec![long; 5]);
        let pending: Vec<usize> = (0..plan.items.len()).collect();

        let batches = trash_batches(&plan.items, &pending);

        assert!(batches.len() > 1);
        assert_eq!(
            batches.iter().map(std::ops::Range::len).sum::<usize>(),
            plan.items.len()
        );
        for batch in &batches {
            let bytes: usize = batch
                .clone()
                .map(|index| plan.items[index].path.len() + 16)
                .sum();
            assert!(batch.len() == 1 || bytes <= TRASH_BATCH_BYTES);
        }
    }

    #[test]
    fn classifies_installers_and_honors_glob_and_category_ignore_rules() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let mut fixture = Fixture::new();
        fixture.file(fixture.root, "Xcode.dmg", 4 * 1024 * 1024, now);
        fixture.file(fixture.root, "Setup.msi", 2 * 1024 * 1024, now);
        fixture.dir(fixture.root, "empty-dir");

        let mut scan = scan_tree_for_cleanup(&fixture.tree, "scan", &structural());
        assert_eq!(
            item(&scan, "Xcode.dmg").map(|entry| entry.category),
            Some(CleanupCategory::Installers)
        );
        assert_eq!(
            item(&scan, "Setup.msi").map(|entry| entry.category),
            Some(CleanupCategory::Installers)
        );

        let clutter =
            crate::duplicates::structural_clutter(&fixture.tree, crate::scan::ScanStatus::Complete);
        apply_structural_clutter(&fixture.tree, &mut scan, clutter, &structural());
        assert_eq!(
            item(&scan, "empty-dir").map(|entry| entry.category),
            Some(CleanupCategory::Structural)
        );

        let env_glob = CleanupEnvironment::for_profile(
            crate::cleanup_env::PlatformProfile::empty(crate::cleanup_env::PlatformKind::current()),
            crate::cleanup_env::InstalledApps::default(),
            vec![PathBuf::from("*.msi")],
        );
        let glob_scan = scan_tree_for_cleanup(&fixture.tree, "scan", &env_glob);
        assert!(item(&glob_scan, "Xcode.dmg").is_some());
        assert!(item(&glob_scan, "Setup.msi").is_none());

        let env_cat = CleanupEnvironment::for_profile(
            crate::cleanup_env::PlatformProfile::empty(crate::cleanup_env::PlatformKind::current()),
            crate::cleanup_env::InstalledApps::default(),
            vec![PathBuf::from("category:installers")],
        );
        let cat_scan = scan_tree_for_cleanup(&fixture.tree, "scan", &env_cat);
        assert!(item(&cat_scan, "Xcode.dmg").is_none());
        assert!(item(&cat_scan, "Setup.msi").is_none());
    }

    #[test]
    fn windows_app_uninstall_carveout_allows_app_subdirs_and_blocks_system_roots() {
        assert!(is_allowed_windows_app_subpath(Path::new(
            r"C:\Program Files\Acme Editor"
        )));
        assert!(is_allowed_windows_app_subpath(Path::new(
            r"C:\Program Files (x86)\Legacy Tool\bin"
        )));
        assert!(is_allowed_windows_app_subpath(Path::new(
            r"D:\ProgramData\Acme"
        )));
        assert!(!is_allowed_windows_app_subpath(Path::new(
            r"C:\Program Files"
        )));
        assert!(!is_allowed_windows_app_subpath(Path::new(
            r"C:\Program Files (x86)"
        )));
        assert!(!is_allowed_windows_app_subpath(Path::new(
            r"C:\Program Files\Common Files\System"
        )));
        assert!(!is_allowed_windows_app_subpath(Path::new(
            r"C:\Program Files\WindowsApps\Foo"
        )));
        assert!(!is_allowed_windows_app_subpath(Path::new(
            r"C:\Windows\System32\foo.dll"
        )));
        assert!(!is_allowed_windows_app_subpath(Path::new(
            r"C:\ProgramData"
        )));
    }

    #[test]
    fn macos_system_library_carveout_allows_third_party_companions_and_blocks_apple() {
        assert!(is_allowed_macos_system_library_subpath(Path::new(
            "/Library/Application Support/Acme"
        )));
        assert!(is_allowed_macos_system_library_subpath(Path::new(
            "/Library/LaunchDaemons/com.acme.helper.plist"
        )));
        assert!(is_allowed_macos_system_library_subpath(Path::new(
            "/Library/Audio/Plug-Ins/Components/AcmeSynth.component"
        )));
        assert!(!is_allowed_macos_system_library_subpath(Path::new(
            "/Library"
        )));
        assert!(!is_allowed_macos_system_library_subpath(Path::new(
            "/Library/Application Support"
        )));
        assert!(!is_allowed_macos_system_library_subpath(Path::new(
            "/Library/LaunchDaemons/com.apple.foo.plist"
        )));
        assert!(!is_allowed_macos_system_library_subpath(Path::new(
            "/Library/Application Support/Apple/Foo"
        )));
        assert!(!is_allowed_macos_system_library_subpath(Path::new(
            "/System/Library/LaunchDaemons/foo.plist"
        )));
    }
}
