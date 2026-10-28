//! History comparison between two scan snapshots.
//!
//! Files and directories are matched by name inside their parent. Added and
//! removed subtrees are summarized rather than enumerated, and only the
//! largest changes are retained for the UI ledger.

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

#[derive(Clone, Debug)]
struct RankedChange {
    key: u64,
    change: DiffChange,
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
    let mut heap: BinaryHeap<Reverse<RankedChange>> = BinaryHeap::new();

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
                DiffChange {
                    path: base_tree.display_path(*base_root),
                    name: base_tree.name(*base_root),
                    kind: "dir".to_owned(),
                    is_dir: true,
                    change: ChangeKind::Removed,
                    base_allocated: node.allocated,
                    target_allocated: 0,
                    delta: -(node.allocated as i64),
                    base_size: node.size,
                    target_size: 0,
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
                DiffChange {
                    path: target_tree.display_path(*target_root),
                    name: target_tree.name(*target_root),
                    kind: "dir".to_owned(),
                    is_dir: true,
                    change: ChangeKind::Added,
                    base_allocated: 0,
                    target_allocated: node.allocated,
                    delta: node.allocated as i64,
                    base_size: 0,
                    target_size: node.size,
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
        .map(|Reverse(ranked)| ranked.change)
        .collect();
    changes.sort_by_key(|a| std::cmp::Reverse(a.delta.abs()));
    summary.changes = changes;
    summary
}

fn diff_dirs(
    base: &Tree,
    base_dir: NodeId,
    target: &Tree,
    target_dir: NodeId,
    summary: &mut DiffSummary,
    heap: &mut BinaryHeap<Reverse<RankedChange>>,
) {
    let base_children: HashMap<Vec<u8>, NodeId> = base
        .children(base_dir)
        .iter()
        .filter(|id| !base.nodes[**id as usize].dead)
        .map(|id| (base.name_bytes(*id).to_vec(), *id))
        .collect();
    let target_children: HashMap<Vec<u8>, NodeId> = target
        .children(target_dir)
        .iter()
        .filter(|id| !target.nodes[**id as usize].dead)
        .map(|id| (target.name_bytes(*id).to_vec(), *id))
        .collect();

    for (name, base_id) in &base_children {
        let base_node = &base.nodes[*base_id as usize];
        match target_children.get(name) {
            Some(target_id) => {
                let target_node = &target.nodes[*target_id as usize];
                if base_node.kind == EntryKind::Directory
                    && target_node.kind == EntryKind::Directory
                {
                    diff_dirs(base, *base_id, target, *target_id, summary, heap);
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
                            DiffChange {
                                path: target.display_path(*target_id),
                                name: target.name(*target_id),
                                kind: "file".to_owned(),
                                is_dir: false,
                                change: ChangeKind::Changed,
                                base_allocated: base_alloc,
                                target_allocated: target_alloc,
                                delta,
                                base_size: base_node.size,
                                target_size: target_node.size,
                            },
                        );
                    }
                } else {
                    remove_subtree_summary(base, *base_id, summary, heap);
                    add_subtree_summary(target, *target_id, summary, heap);
                }
            }
            None => {
                remove_subtree_summary(base, *base_id, summary, heap);
            }
        }
    }
    for (name, target_id) in &target_children {
        if !base_children.contains_key(name) {
            add_subtree_summary(target, *target_id, summary, heap);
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
        DiffChange {
            path: tree.display_path(id),
            name: tree.name(id),
            kind: if node.kind == EntryKind::Directory {
                "dir"
            } else {
                "file"
            }
            .to_owned(),
            is_dir: node.kind == EntryKind::Directory,
            change: ChangeKind::Removed,
            base_allocated: node.allocated,
            target_allocated: 0,
            delta: -(node.allocated as i64),
            base_size: node.size,
            target_size: 0,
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
        DiffChange {
            path: tree.display_path(id),
            name: tree.name(id),
            kind: if node.kind == EntryKind::Directory {
                "dir"
            } else {
                "file"
            }
            .to_owned(),
            is_dir: node.kind == EntryKind::Directory,
            change: ChangeKind::Added,
            base_allocated: 0,
            target_allocated: node.allocated,
            delta: node.allocated as i64,
            base_size: 0,
            target_size: node.size,
        },
    );
}

fn push_change(heap: &mut BinaryHeap<Reverse<RankedChange>>, change: DiffChange) {
    let key = change.delta.unsigned_abs();
    let ranked = RankedChange { key, change };
    if heap.len() < 200 {
        heap.push(Reverse(ranked));
    } else if let Some(Reverse(smallest)) = heap.peek()
        && key > smallest.key
    {
        heap.pop();
        heap.push(Reverse(ranked));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                confidence: crate::coverage::Confidence::High,
                issue_count: 0,
                canceled: false,
            },
            duration_ms: 0,
            pinned: false,
            live: LiveStateMeta::default(),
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
}
