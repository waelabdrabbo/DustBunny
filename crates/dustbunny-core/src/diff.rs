//! History comparison between two scan snapshots.
//!
//! Files and directories are matched by name inside their parent. Added and
//! removed subtrees are summarized rather than enumerated, and only the
//! largest changes are retained for the UI ledger.

use crate::catalog::TypeChange;
use crate::catalog::{CatalogChange, MAX_DIRS, MAX_FILES, compare_entries, compare_types};
use crate::platform::EntryKind;
use crate::store::SnapshotMeta;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Copy, Debug)]
struct RankedChange {
    key: u64,
    change: ChangeKind,
    base_id: NodeId,
    target_id: NodeId,
}

impl RankedChange {
    fn materialize(self, base: &Tree, target: &Tree) -> DiffChange {
        match self.change {
            ChangeKind::Changed => {
                let base_node = &base.nodes[self.base_id as usize];
                let target_node = &target.nodes[self.target_id as usize];
                DiffChange {
                    path: target.display_path(self.target_id),
                    name: target.name(self.target_id),
                    kind: "file".to_owned(),
                    is_dir: false,
                    change: ChangeKind::Changed,
                    base_allocated: base_node.allocated,
                    target_allocated: target_node.allocated,
                    delta: target_node.allocated as i64 - base_node.allocated as i64,
                    base_size: base_node.size,
                    target_size: target_node.size,
                }
            }
            ChangeKind::Removed => {
                let node = &base.nodes[self.base_id as usize];
                let is_dir = node.kind == EntryKind::Directory;
                DiffChange {
                    path: base.display_path(self.base_id),
                    name: base.name(self.base_id),
                    kind: if is_dir { "dir" } else { "file" }.to_owned(),
                    is_dir,
                    change: ChangeKind::Removed,
                    base_allocated: node.allocated,
                    target_allocated: 0,
                    delta: -(node.allocated as i64),
                    base_size: node.size,
                    target_size: 0,
                }
            }
            ChangeKind::Added => {
                let node = &target.nodes[self.target_id as usize];
                let is_dir = node.kind == EntryKind::Directory;
                DiffChange {
                    path: target.display_path(self.target_id),
                    name: target.name(self.target_id),
                    kind: if is_dir { "dir" } else { "file" }.to_owned(),
                    is_dir,
                    change: ChangeKind::Added,
                    base_allocated: 0,
                    target_allocated: node.allocated,
                    delta: node.allocated as i64,
                    base_size: 0,
                    target_size: node.size,
                }
            }
        }
    }
}

impl PartialEq for RankedChange {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for RankedChange {}

impl PartialOrd for RankedChange {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedChange {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key.cmp(&other.key)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiffChange {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub is_dir: bool,
    pub change: ChangeKind,
    pub base_allocated: u64,
    pub target_allocated: u64,
    pub delta: i64,
    pub base_size: u64,
    pub target_size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiffSummary {
    pub base_id: String,
    pub target_id: String,
    pub base_created_at: String,
    pub target_created_at: String,
    pub base_roots: Vec<String>,
    pub target_roots: Vec<String>,
    pub base_totals: crate::store::SnapshotTotals,
    pub target_totals: crate::store::SnapshotTotals,
    pub net_bytes: i64,
    pub added_bytes: u64,
    pub removed_bytes: u64,
    pub added_files: u64,
    pub removed_files: u64,
    pub changed_files: u64,
    pub added_dirs: u64,
    pub removed_dirs: u64,
    pub matched_roots: usize,
    pub added_roots: Vec<String>,
    pub removed_roots: Vec<String>,
    pub scope_mismatch: bool,
    pub coverage_mismatch: bool,
    pub changes: Vec<DiffChange>,
    pub truncated: bool,
}

pub fn compare_snapshots(
    base_meta: &SnapshotMeta,
    base_tree: &Tree,
    target_meta: &SnapshotMeta,
    target_tree: &Tree,
) -> DiffSummary {
    let base_roots = base_tree.scan_roots();
    let target_roots = target_tree.scan_roots();
    let mut base_root_map: HashMap<Vec<u8>, NodeId> = HashMap::new();
    for root in &base_roots {
        base_root_map.insert(base_tree.path_bytes(*root), *root);
    }
    let mut target_root_map: HashMap<Vec<u8>, NodeId> = HashMap::new();
    for root in &target_roots {
        target_root_map.insert(target_tree.path_bytes(*root), *root);
    }
    let mut summary = DiffSummary {
        base_id: base_meta.id.clone(),
        target_id: target_meta.id.clone(),
        base_created_at: base_meta.created_at.clone(),
        target_created_at: target_meta.created_at.clone(),
        base_roots: base_meta
            .roots
            .iter()
            .map(|root| root.display_path.clone())
            .collect(),
        target_roots: target_meta
            .roots
            .iter()
            .map(|root| root.display_path.clone())
            .collect(),
        base_totals: base_meta.totals.clone(),
        target_totals: target_meta.totals.clone(),
        net_bytes: target_meta.totals.allocated as i64 - base_meta.totals.allocated as i64,
        added_bytes: 0,
        removed_bytes: 0,
        added_files: 0,
        removed_files: 0,
        changed_files: 0,
        added_dirs: 0,
        removed_dirs: 0,
        matched_roots: 0,
        added_roots: Vec::new(),
        removed_roots: Vec::new(),
        scope_mismatch: false,
        coverage_mismatch: false,
        changes: Vec::new(),
        truncated: false,
    };
    let mut heap: BinaryHeap<Reverse<RankedChange>> = BinaryHeap::with_capacity(201);

    for (path, base_root) in &base_root_map {
        if let Some(target_root) = target_root_map.get(path) {
            summary.matched_roots += 1;
            diff_dirs(
                base_tree,
                *base_root,
                target_tree,
                *target_root,
                &mut summary,
                &mut heap,
            );
        } else {
            let node = &base_tree.nodes[*base_root as usize];
            summary
                .removed_roots
                .push(base_tree.display_path(*base_root));
            summary.removed_files += node.file_count as u64;
            summary.removed_dirs += node.dir_count.saturating_sub(1) as u64;
            summary.removed_bytes = summary.removed_bytes.saturating_add(node.allocated);
            push_change(
                &mut heap,
                RankedChange {
                    key: node.allocated,
                    change: ChangeKind::Removed,
                    base_id: *base_root,
                    target_id: 0,
                },
            );
        }
    }
    for (path, target_root) in &target_root_map {
        if !base_root_map.contains_key(path) {
            let node = &target_tree.nodes[*target_root as usize];
            summary
                .added_roots
                .push(target_tree.display_path(*target_root));
            summary.added_files += node.file_count as u64;
            summary.added_dirs += node.dir_count.saturating_sub(1) as u64;
            summary.added_bytes = summary.added_bytes.saturating_add(node.allocated);
            push_change(
                &mut heap,
                RankedChange {
                    key: node.allocated,
                    change: ChangeKind::Added,
                    base_id: 0,
                    target_id: *target_root,
                },
            );
        }
    }

    summary.scope_mismatch = summary.matched_roots != base_root_map.len()
        || summary.matched_roots != target_root_map.len();
    let base_coverage = base_meta.coverage.scope_completeness;
    let target_coverage = target_meta.coverage.scope_completeness;
    summary.coverage_mismatch = (base_coverage - target_coverage).abs() > 0.005
        || base_meta.coverage.canceled
        || target_meta.coverage.canceled
        || base_meta.coverage.confidence != target_meta.coverage.confidence;
    summary.truncated = heap.len() >= 200;
    let mut changes: Vec<DiffChange> = heap
        .into_iter()
        .map(|Reverse(ranked)| ranked.materialize(base_tree, target_tree))
        .collect();
    changes.sort_by_key(|a| std::cmp::Reverse(a.delta.abs()));
    summary.changes = changes;
    summary
}

fn diff_dirs(
    base: &Tree,
    base_root_dir: NodeId,
    target: &Tree,
    target_root_dir: NodeId,
    summary: &mut DiffSummary,
    heap: &mut BinaryHeap<Reverse<RankedChange>>,
) {
    let mut stack = vec![(base_root_dir, target_root_dir)];
    let mut target_children: HashMap<&[u8], NodeId> = HashMap::new();
    while let Some((base_dir, target_dir)) = stack.pop() {
        let base_raw = base.children(base_dir);
        let target_raw = target.children(target_dir);
        if target_raw.is_empty() {
            for &base_id in base_raw {
                if !base.nodes[base_id as usize].dead {
                    remove_subtree_summary(base, base_id, summary, heap);
                }
            }
            continue;
        }
        if base_raw.is_empty() {
            for &target_id in target_raw {
                if !target.nodes[target_id as usize].dead {
                    add_subtree_summary(target, target_id, summary, heap);
                }
            }
            continue;
        }

        target_children.clear();
        if target_children.capacity() < target_raw.len() {
            target_children.reserve(target_raw.len() - target_children.capacity());
        }
        for &id in target_raw {
            if !target.nodes[id as usize].dead {
                target_children.insert(target.name_bytes(id), id);
            }
        }

        for &base_id in base_raw {
            let base_node = &base.nodes[base_id as usize];
            if base_node.dead {
                continue;
            }
            match target_children.remove(base.name_bytes(base_id)) {
                Some(target_id) => {
                    let target_node = &target.nodes[target_id as usize];
                    if base_node.kind == EntryKind::Directory
                        && target_node.kind == EntryKind::Directory
                    {
                        stack.push((base_id, target_id));
                    } else if base_node.kind != EntryKind::Directory
                        && target_node.kind != EntryKind::Directory
                    {
                        let base_alloc = base_node.allocated;
                        let target_alloc = target_node.allocated;
                        if base_alloc != target_alloc
                            || base_node.size != target_node.size
                            || base_node.mtime != target_node.mtime
                        {
                            summary.changed_files += 1;
                            let delta = target_alloc as i64 - base_alloc as i64;
                            push_change(
                                heap,
                                RankedChange {
                                    key: delta.unsigned_abs(),
                                    change: ChangeKind::Changed,
                                    base_id,
                                    target_id,
                                },
                            );
                        }
                    } else {
                        remove_subtree_summary(base, base_id, summary, heap);
                        add_subtree_summary(target, target_id, summary, heap);
                    }
                }
                None => {
                    remove_subtree_summary(base, base_id, summary, heap);
                }
            }
        }
        for (_, target_id) in target_children.drain() {
            add_subtree_summary(target, target_id, summary, heap);
        }
    }
}

fn remove_subtree_summary(
    tree: &Tree,
    id: NodeId,
    summary: &mut DiffSummary,
    heap: &mut BinaryHeap<Reverse<RankedChange>>,
) {
    let node = &tree.nodes[id as usize];
    if node.kind == EntryKind::Directory {
        summary.removed_files += node.file_count as u64;
        summary.removed_dirs += node.dir_count.saturating_sub(1) as u64;
    } else {
        summary.removed_files += 1;
    }
    summary.removed_bytes = summary.removed_bytes.saturating_add(node.allocated);
    push_change(
        heap,
        RankedChange {
            key: node.allocated,
            change: ChangeKind::Removed,
            base_id: id,
            target_id: 0,
        },
    );
}

fn add_subtree_summary(
    tree: &Tree,
    id: NodeId,
    summary: &mut DiffSummary,
    heap: &mut BinaryHeap<Reverse<RankedChange>>,
) {
    let node = &tree.nodes[id as usize];
    if node.kind == EntryKind::Directory {
        summary.added_files += node.file_count as u64;
        summary.added_dirs += node.dir_count.saturating_sub(1) as u64;
    } else {
        summary.added_files += 1;
    }
    summary.added_bytes = summary.added_bytes.saturating_add(node.allocated);
    push_change(
        heap,
        RankedChange {
            key: node.allocated,
            change: ChangeKind::Added,
            base_id: 0,
            target_id: id,
        },
    );
}

fn push_change(heap: &mut BinaryHeap<Reverse<RankedChange>>, ranked: RankedChange) {
    if heap.len() < 200 {
        heap.push(Reverse(ranked));
    } else if let Some(Reverse(smallest)) = heap.peek()
        && ranked.key > smallest.key
    {
        heap.pop();
        heap.push(Reverse(ranked));
    }
}

/// A comparison built from the numbers each run recorded. History keeps no
/// tree anymore, so this compares measurements rather than files: two runs of
/// the same location, with their scope and options disclosed, plus whatever
/// their catalogs can still name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryComparison {
    pub base_id: String,
    pub target_id: String,
    pub base_created_at: String,
    pub target_created_at: String,
    pub base_roots: Vec<String>,
    pub target_roots: Vec<String>,
    pub base_totals: crate::store::SnapshotTotals,
    pub target_totals: crate::store::SnapshotTotals,
    pub net_allocated: i64,
    pub net_logical: i64,
    pub file_delta: i64,
    pub dir_delta: i64,
    pub base_duration_ms: u64,
    pub target_duration_ms: u64,
    pub scope_mismatch: bool,
    pub options_mismatch: bool,
    pub coverage_mismatch: bool,
    pub base_coverage: crate::store::CoverageSummary,
    pub target_coverage: crate::store::CoverageSummary,
    /// False when either run was recorded without a catalog, so the rows below
    /// are empty because nothing was recorded, not because nothing changed.
    pub detail_recorded: bool,
    /// True when both snapshots had full trees available and the folder/file
    /// change rows came from an exact tree diff rather than top-entry catalogs.
    #[serde(default)]
    pub exact_tree_diff: bool,
    pub folder_changes: Vec<CatalogChange>,
    pub file_changes: Vec<CatalogChange>,
    pub type_changes: Vec<TypeChange>,
}

pub fn compare_history(base: &SnapshotMeta, target: &SnapshotMeta) -> HistoryComparison {
    let base_roots = record_roots(base);
    let target_roots = record_roots(target);
    let mut base_sorted = base_roots.clone();
    base_sorted.sort();
    let mut target_sorted = target_roots.clone();
    target_sorted.sort();
    let detail_recorded = base.catalog.is_some() && target.catalog.is_some();
    let (folder_changes, file_changes, type_changes) = match (&base.catalog, &target.catalog) {
        (Some(base_catalog), Some(target_catalog)) => (
            compare_entries(&base_catalog.dirs, &target_catalog.dirs, MAX_DIRS),
            compare_entries(&base_catalog.files, &target_catalog.files, MAX_FILES),
            compare_types(&base_catalog.types, &target_catalog.types),
        ),
        _ => (Vec::new(), Vec::new(), Vec::new()),
    };

    HistoryComparison {
        base_id: base.id.clone(),
        target_id: target.id.clone(),
        base_created_at: base.created_at.clone(),
        target_created_at: target.created_at.clone(),
        base_roots,
        target_roots,
        base_totals: base.totals.clone(),
        target_totals: target.totals.clone(),
        net_allocated: target.totals.allocated as i64 - base.totals.allocated as i64,
        net_logical: target.totals.logical as i64 - base.totals.logical as i64,
        file_delta: target.totals.files as i64 - base.totals.files as i64,
        dir_delta: target.totals.dirs as i64 - base.totals.dirs as i64,
        base_duration_ms: base.duration_ms,
        target_duration_ms: target.duration_ms,
        scope_mismatch: base_sorted != target_sorted,
        options_mismatch: options_differ(&base.scope, &target.scope),
        coverage_mismatch: access_differs(base, target)
            || base.coverage.confidence != target.coverage.confidence,
        base_coverage: base.coverage.clone(),
        target_coverage: target.coverage.clone(),
        detail_recorded,
        exact_tree_diff: false,
        folder_changes,
        file_changes,
        type_changes,
    }
}

/// Upgrade a history comparison with an exact tree diff when both trees are
/// available (loaded in memory or retained via pinned `keep_tree`).
pub fn compare_history_with_trees(
    base_meta: &SnapshotMeta,
    base_tree: &Tree,
    target_meta: &SnapshotMeta,
    target_tree: &Tree,
) -> HistoryComparison {
    let mut comparison = compare_history(base_meta, target_meta);
    let summary = compare_snapshots(base_meta, base_tree, target_meta, target_tree);
    let mut folder_changes = Vec::new();
    let mut file_changes = Vec::new();
    for change in summary.changes {
        let entry = CatalogChange {
            path: change.path,
            base_allocated: change.base_allocated,
            target_allocated: change.target_allocated,
            delta: change.delta,
        };
        if change.is_dir {
            folder_changes.push(entry);
        } else {
            file_changes.push(entry);
        }
    }
    if base_meta.catalog.is_none() || target_meta.catalog.is_none() {
        let base_types = base_meta
            .catalog
            .as_ref()
            .map(|catalog| catalog.types.clone())
            .unwrap_or_else(|| crate::catalog::build(base_tree).types);
        let target_types = target_meta
            .catalog
            .as_ref()
            .map(|catalog| catalog.types.clone())
            .unwrap_or_else(|| crate::catalog::build(target_tree).types);
        comparison.type_changes = compare_types(&base_types, &target_types);
    }
    comparison.folder_changes = folder_changes;
    comparison.file_changes = file_changes;
    comparison.detail_recorded = true;
    comparison.exact_tree_diff = true;
    comparison
}

fn record_roots(meta: &SnapshotMeta) -> Vec<String> {
    meta.roots
        .iter()
        .map(|root| root.display_path.clone())
        .collect()
}

/// Folders a run could not read, recovered from the share it could.
fn unread_dirs(meta: &SnapshotMeta) -> Option<f64> {
    let share = meta.coverage.scope_completeness;
    (share > 0.0).then(|| f64::from(meta.totals.dirs) * (1.0 / share - 1.0))
}

/// Whether two runs could read clearly different parts of the same scope. The
/// share alone hides a disk-access grant, which opens a few hundred folders out
/// of hundreds of thousands, so the number of unread folders counts as well.
pub(crate) fn access_differs(base: &SnapshotMeta, target: &SnapshotMeta) -> bool {
    const SHARE_TOLERANCE: f64 = 0.005;
    const UNREAD_TOLERANCE: f64 = 10.0;
    const UNREAD_TOLERANCE_SHARE: f64 = 0.1;
    if (base.coverage.scope_completeness - target.coverage.scope_completeness).abs()
        > SHARE_TOLERANCE
    {
        return true;
    }
    match (unread_dirs(base), unread_dirs(target)) {
        (Some(base), Some(target)) => {
            let tolerance = (base.max(target) * UNREAD_TOLERANCE_SHARE).max(UNREAD_TOLERANCE);
            (base - target).abs() > tolerance
        }
        (base, target) => base.is_some() != target.is_some(),
    }
}

pub(crate) fn options_differ(
    base: &crate::coverage::ScanScope,
    target: &crate::coverage::ScanScope,
) -> bool {
    base.include_hidden != target.include_hidden
        || base.cross_filesystems != target.cross_filesystems
        || base.follow_symlinks != target.follow_symlinks
        || base.exclude_patterns != target.exclude_patterns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogEntry, ScanCatalog, TypeTotal};
    use crate::filetypes::FileType;
    use crate::platform::EntryKind;
    use crate::store::{CoverageSummary, LiveStateMeta};
    use crate::tree::NewEntry;
    use std::path::Path;

    fn meta(id: &str, tree: &Tree) -> SnapshotMeta {
        SnapshotMeta {
            format: 1,
            tree_format: 1,
            id: id.to_owned(),
            app_version: "test".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            finished_at: None,
            updated_at: None,
            status: crate::scan::ScanStatus::Complete,
            roots: vec![],
            scope: crate::coverage::ScanScope {
                roots: vec![],
                exclude_patterns: vec![],
                include_hidden: true,
                cross_filesystems: false,
                follow_symlinks: false,
            },
            options: crate::scan::ScanOptions::default(),
            totals: crate::store::SnapshotTotals {
                logical: tree.total_logical,
                allocated: tree.total_allocated,
                files: tree.total_files,
                dirs: tree.total_dirs,
            },
            coverage: CoverageSummary {
                scope_completeness: 1.0,
                volume_coverage: None,
                volume_used_bytes: 0,
                confidence: crate::coverage::Confidence::High,
                issue_count: 0,
                canceled: false,
            },
            duration_ms: 0,
            pinned: false,
            keep_tree: false,
            tree_bytes: None,
            live: LiveStateMeta::default(),
            origin: crate::source::ScanOrigin::Local,
            catalog: None,
        }
    }

    fn tree(items: &[(&str, u64)]) -> Tree {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/root"), 0, 0, 1);
        for (name, size) in items {
            tree.insert_entry(
                root,
                NewEntry {
                    name: name.as_bytes().to_vec(),
                    kind: EntryKind::File,
                    flags: 0,
                    size: *size,
                    allocated: *size,
                    mtime: 1,
                },
            );
        }
        tree
    }

    #[test]
    fn reports_added_removed_and_changed() {
        let base = tree(&[("a.bin", 100), ("b.bin", 200)]);
        let target = tree(&[("b.bin", 500), ("c.bin", 300)]);
        let summary = compare_snapshots(
            &meta("base", &base),
            &base,
            &meta("target", &target),
            &target,
        );
        assert_eq!(summary.added_files, 1);
        assert_eq!(summary.removed_files, 1);
        assert_eq!(summary.changed_files, 1);
        assert_eq!(summary.added_bytes, 300);
        assert_eq!(summary.removed_bytes, 100);
        assert_eq!(summary.net_bytes, 500);
        assert!(summary.changes.iter().any(|change| change.name == "c.bin"));
    }

    #[test]
    fn compares_recorded_numbers() {
        let tree = tree(&[("a.bin", 100)]);
        let record_root = || crate::coverage::RootCoverage {
            display_path: "/tmp/root".into(),
            path_b64: String::new(),
            volume_id: None,
            is_volume_root: false,
            source: crate::source::RootSource::Local,
            read_only: false,
            read_only_mount: false,
        };
        let mut base = meta("base", &tree);
        base.roots = vec![record_root()];
        base.duration_ms = 1000;
        let mut target = meta("target", &tree);
        target.roots = base.roots.clone();
        target.totals.allocated += 500;
        target.totals.files += 2;
        target.duration_ms = 2000;
        target.coverage.scope_completeness = 0.9;

        let comparison = compare_history(&base, &target);
        assert_eq!(comparison.net_allocated, 500);
        assert_eq!(comparison.file_delta, 2);
        assert!(!comparison.scope_mismatch);
        assert!(comparison.coverage_mismatch);
        assert_eq!(comparison.target_duration_ms, 2000);

        target.scope.include_hidden = false;
        assert!(compare_history(&base, &target).options_mismatch);
    }

    #[test]
    fn compares_catalogs_when_both_runs_recorded_one() {
        let tree = tree(&[("a.bin", 100)]);
        let mut base = meta("base", &tree);
        base.catalog = Some(ScanCatalog {
            dirs: vec![CatalogEntry {
                path: "/tmp/root/Pictures".into(),
                allocated: 100,
            }],
            files: vec![CatalogEntry {
                path: "/tmp/root/Pictures/a.jpg".into(),
                allocated: 100,
            }],
            types: vec![TypeTotal {
                file_type: FileType::Image,
                bytes: 100,
                files: 1,
            }],
        });
        let mut target = meta("target", &tree);
        target.catalog = Some(ScanCatalog {
            dirs: vec![CatalogEntry {
                path: "/tmp/root/Pictures".into(),
                allocated: 40,
            }],
            files: vec![
                CatalogEntry {
                    path: "/tmp/root/Pictures/a.jpg".into(),
                    allocated: 40,
                },
                CatalogEntry {
                    path: "/tmp/root/Pictures/b.mov".into(),
                    allocated: 300,
                },
            ],
            types: vec![
                TypeTotal {
                    file_type: FileType::Video,
                    bytes: 300,
                    files: 1,
                },
                TypeTotal {
                    file_type: FileType::Image,
                    bytes: 40,
                    files: 1,
                },
            ],
        });

        let comparison = compare_history(&base, &target);
        assert!(comparison.detail_recorded);
        assert_eq!(comparison.folder_changes.len(), 1);
        assert_eq!(comparison.folder_changes[0].delta, -60);
        // Ordered by the size of the change, biggest first.
        assert_eq!(comparison.file_changes.len(), 2);
        assert_eq!(comparison.file_changes[0].path, "/tmp/root/Pictures/b.mov");
        assert_eq!(comparison.file_changes[0].delta, 300);
        assert_eq!(comparison.type_changes.len(), 2);
        assert_eq!(comparison.type_changes[0].file_type, FileType::Video);
        assert_eq!(comparison.type_changes[1].delta, -60);

        // A run recorded without a catalog leaves the rows empty on purpose.
        target.catalog = None;
        let comparison = compare_history(&base, &target);
        assert!(!comparison.detail_recorded);
        assert!(comparison.folder_changes.is_empty());
        assert!(comparison.file_changes.is_empty());
        assert!(comparison.type_changes.is_empty());
    }

    #[test]
    fn a_disk_access_grant_marks_the_coverage_as_different() {
        let mut base = meta("base", &Tree::new());
        base.totals.dirs = 405_026;
        base.coverage.scope_completeness = 405_026.0 / 405_564.0;
        let mut target = meta("target", &Tree::new());
        target.totals.dirs = 446_616;
        target.coverage.scope_completeness = 446_616.0 / 446_617.0;
        target.coverage.confidence = base.coverage.confidence;
        assert!(compare_history(&base, &target).coverage_mismatch);
        assert!(!compare_history(&target, &target).coverage_mismatch);
    }
}
