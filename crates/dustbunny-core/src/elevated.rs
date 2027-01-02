//! Bringing what an elevated scan read into the app's own scan: the folders it
//! was refused, or a whole drive.

use crate::coverage::{HiddenKind, IssueKind, compute_confidence, scope_completeness};
use crate::platform::{EntryKind, FLAG_DENIED, FLAG_PARTIAL, FLAG_SCAN_ROOT};
use crate::scan::{PreparedScan, ScanOutcome, ScanProgress, ScanStatus};
use crate::store::{LoadedSnapshot, encode_path};
use crate::tree::{NewEntry, NodeId, Tree};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

const MAX_ISSUES: usize = 500;

/// The folders the scan could not list.
pub fn refused_dirs(tree: &Tree) -> Vec<PathBuf> {
    tree.nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            !node.dead && node.kind == EntryKind::Directory && node.flags & FLAG_DENIED != 0
        })
        .map(|(id, _)| tree.path(id as NodeId))
        .collect()
}

/// Whether an elevated scan can stand in for the whole of `prepared`.
pub fn check(prepared: &PreparedScan, scanned: &LoadedSnapshot) -> crate::Result<()> {
    let roots = scanned.tree.scan_roots();
    let covers = roots.len() == prepared.roots.len()
        && prepared.roots.iter().all(|root| {
            roots.contains(&root.node_id) && scanned.tree.path(root.node_id) == root.path
        });
    if scanned.meta.status != ScanStatus::Complete || !covers {
        return Err(crate::Error::internal(
            "the administrator scan did not cover the drive",
        ));
    }
    Ok(())
}

/// Take over an elevated scan of everything `prepared` covers. Entries the
/// scan had listed before keep their ids.
pub fn adopt(prepared: &PreparedScan, scanned: LoadedSnapshot) -> crate::Result<ScanOutcome> {
    check(prepared, &scanned)?;
    let LoadedSnapshot {
        meta,
        tree: mut scanned_tree,
        mut coverage,
    } = scanned;
    coverage.scope = prepared.scope.clone();
    let mut outcome = ScanOutcome {
        scan_id: prepared.id.to_string(),
        status: meta.status,
        progress: ScanProgress {
            status: meta.status,
            ..ScanProgress::default()
        },
        duration_ms: coverage.duration_ms,
        coverage,
    };
    let mut tree = prepared
        .tree
        .write()
        .map_err(|_| crate::Error::internal("scan tree lock poisoned"))?;
    scanned_tree.keep_ids_of(&tree);
    *tree = scanned_tree;
    refresh_progress(&mut outcome, &tree);
    drop(tree);
    if let Ok(mut slot) = prepared.progress.lock() {
        *slot = outcome.progress.clone();
    }
    Ok(outcome)
}

/// Put what an elevated scan read under the folders this scan was refused, and
/// bring the outcome's totals and coverage in line with the merged tree.
pub fn graft(
    prepared: &PreparedScan,
    outcome: &mut ScanOutcome,
    elevated: &LoadedSnapshot,
) -> crate::Result<()> {
    let mut tree = prepared
        .tree
        .write()
        .map_err(|_| crate::Error::internal("scan tree lock poisoned"))?;
    let allocated_before = tree.total_allocated;
    let mut retried = HashSet::new();
    for source in elevated.tree.scan_roots() {
        let path = elevated.tree.path(source);
        let Some(target) = tree.find_by_path(&path) else {
            continue;
        };
        if tree.nodes[target as usize].flags & FLAG_DENIED == 0 {
            continue;
        }
        retried.insert(encode_path(&path));
        let flags = elevated.tree.nodes[source as usize].flags;
        if flags & FLAG_DENIED != 0 {
            continue;
        }
        tree.set_flag(target, FLAG_DENIED, false);
        tree.mark_flag(target, flags & !(FLAG_SCAN_ROOT | FLAG_PARTIAL));
        copy_children(&elevated.tree, source, &mut tree, target);
    }
    tree.refresh_partial();

    let added = tree.total_allocated.saturating_sub(allocated_before);
    let again = retried.len() as u64;
    let more = &elevated.coverage.counts;
    let coverage = &mut outcome.coverage;
    let counts = &mut coverage.counts;
    counts.dirs_visited += more.dirs_visited;
    counts.dirs_denied = counts.dirs_denied.saturating_sub(again) + more.dirs_denied;
    counts.dirs_errored += more.dirs_errored;
    counts.files += more.files;
    counts.symlinks += more.symlinks;
    counts.special += more.special;
    counts.hardlinks += more.hardlinks;
    counts.cow_clones += more.cow_clones;
    counts.cow_shared_bytes += more.cow_shared_bytes;
    counts.placeholders += more.placeholders;
    counts.excluded_entries += more.excluded_entries;
    counts.skipped_mounts += more.skipped_mounts;
    counts.mount_aliases += more.mount_aliases;
    counts.errors = counts.errors.saturating_sub(again) + more.errors;

    coverage.issues.retain(|issue| {
        issue.kind != IssueKind::PermissionDenied || !retried.contains(&issue.path_b64)
    });
    let room = MAX_ISSUES.saturating_sub(coverage.issues.len());
    coverage
        .issues
        .extend(elevated.coverage.issues.iter().take(room).cloned());
    coverage.issue_count =
        coverage.issue_count.saturating_sub(again) + elevated.coverage.issue_count;

    coverage.bytes.logical = tree.total_logical;
    coverage.bytes.allocated = tree.total_allocated;
    coverage.scope_completeness = scope_completeness(
        coverage.counts.dirs_visited,
        coverage.counts.dirs_denied,
        coverage.counts.dirs_errored,
    );
    coverage.confidence = compute_confidence(
        coverage.scope_completeness,
        outcome.status != ScanStatus::Complete,
        coverage.counts.dirs_visited,
    );
    if coverage.volume_used_bytes > 0 {
        let share = added as f64 / coverage.volume_used_bytes as f64;
        coverage.volume_coverage = coverage.volume_coverage.map(|covered| covered + share);
        for row in &mut coverage.hidden {
            if row.kind == HiddenKind::Unreadable {
                row.bytes = row.bytes.saturating_sub(added);
            }
        }
        coverage.hidden.retain(|row| row.bytes > 0);
    }
    coverage.duration_ms += elevated.coverage.duration_ms;
    outcome.duration_ms = coverage.duration_ms;

    refresh_progress(outcome, &tree);
    drop(tree);
    if let Ok(mut slot) = prepared.progress.lock() {
        *slot = outcome.progress.clone();
    }
    Ok(())
}

/// Bring the outcome's progress in line with its coverage and the tree.
fn refresh_progress(outcome: &mut ScanOutcome, tree: &Tree) {
    let progress = &mut outcome.progress;
    let counts = &outcome.coverage.counts;
    progress.dirs_visited = counts.dirs_visited;
    progress.dirs_denied = counts.dirs_denied;
    progress.dirs_errored = counts.dirs_errored;
    progress.files = counts.files;
    progress.symlinks = counts.symlinks;
    progress.special = counts.special;
    progress.hardlinks = counts.hardlinks;
    progress.cow_clones = counts.cow_clones;
    progress.cow_shared_bytes = counts.cow_shared_bytes;
    progress.placeholders = counts.placeholders;
    progress.excluded_entries = counts.excluded_entries;
    progress.skipped_mounts = counts.skipped_mounts;
    progress.errors = counts.errors;
    progress.logical = tree.total_logical;
    progress.allocated = tree.total_allocated;
    progress.total_files = tree.total_files;
    progress.total_dirs = tree.total_dirs;
    progress.elapsed_ms = outcome.duration_ms;
    if outcome.duration_ms > 0 {
        progress.files_per_sec = progress.files as f64 / (outcome.duration_ms as f64 / 1000.0);
    }
}

fn copy_children(from: &Tree, source: NodeId, into: &mut Tree, target: NodeId) {
    let mut queue = VecDeque::from([(source, target)]);
    while let Some((source, target)) = queue.pop_front() {
        let children: Vec<NodeId> = from
            .children(source)
            .iter()
            .copied()
            .filter(|&child| !from.nodes[child as usize].dead)
            .collect();
        let entries: Vec<NewEntry> = children
            .iter()
            .map(|&child| {
                let node = &from.nodes[child as usize];
                let is_dir = node.kind == EntryKind::Directory;
                NewEntry {
                    name: from.name_bytes(child).to_vec(),
                    kind: node.kind,
                    flags: node.flags & !FLAG_PARTIAL,
                    size: if is_dir { 0 } else { node.size },
                    allocated: if is_dir { 0 } else { node.allocated },
                    mtime: node.mtime,
                }
            })
            .collect();
        let inserted = into.insert_entries_batch(target, entries);
        queue.extend(
            children
                .into_iter()
                .zip(inserted)
                .filter(|&(child, _)| from.is_dir(child)),
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::scan::{ScanRequest, prepare_scan, run_scan};
    use crate::store::SnapshotStore;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn scan(root: &Path) -> (PreparedScan, ScanOutcome) {
        let prepared = prepare_scan(ScanRequest::new(vec![root.to_path_buf()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        (prepared, outcome)
    }

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_refused_folder_is_filled_from_the_elevated_scan() {
        let dir = std::env::temp_dir().join(format!("dustbunny-graft-{}", uuid::Uuid::now_v7()));
        let root = dir.join("root");
        let locked = root.join("locked");
        fs::create_dir_all(locked.join("deep/er")).unwrap();
        fs::write(root.join("open.txt"), vec![1u8; 5000]).unwrap();
        fs::write(locked.join("a.bin"), vec![2u8; 9000]).unwrap();
        fs::write(locked.join("deep/er/b.bin"), vec![3u8; 70_000]).unwrap();
        mode(&locked, 0o000);
        if fs::read_dir(&locked).is_ok() {
            mode(&locked, 0o755);
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        let (prepared, mut outcome) = scan(&root);
        let refused = refused_dirs(&prepared.tree.read().unwrap());
        mode(&locked, 0o755);
        assert_eq!(refused, vec![crate::paths::canonicalize(&locked).unwrap()]);
        assert_eq!(outcome.coverage.counts.dirs_denied, 1);

        let store = SnapshotStore::open(Some(dir.join("data"))).unwrap();
        let (again, again_outcome) = scan(&locked);
        let meta = store
            .save_scan(&again, &again_outcome, &crate::now_rfc3339())
            .unwrap();
        graft(&prepared, &mut outcome, &store.load(&meta.id).unwrap()).unwrap();

        let (whole, whole_outcome) = scan(&root);
        let merged = prepared.tree.read().unwrap();
        let whole = whole.tree.read().unwrap();
        assert!(merged.ensure_consistent());
        assert_eq!(merged.total_logical, whole.total_logical);
        assert_eq!(merged.total_allocated, whole.total_allocated);
        assert_eq!(merged.total_files, whole.total_files);
        assert_eq!(merged.total_dirs, whole.total_dirs);
        let deep = refused[0].join("deep").join("er").join("b.bin");
        assert!(merged.find_by_path(&deep).is_some());
        assert!(refused_dirs(&merged).is_empty());
        assert!(
            merged
                .nodes
                .iter()
                .all(|node| node.flags & FLAG_PARTIAL == 0)
        );
        let (got, want) = (&outcome.coverage.counts, &whole_outcome.coverage.counts);
        assert_eq!(got.dirs_visited, want.dirs_visited);
        assert_eq!(got.dirs_denied, 0);
        assert_eq!(got.files, want.files);
        assert_eq!(got.errors, 0);
        assert_eq!(outcome.coverage.issue_count, 0);
        assert!(outcome.coverage.issues.is_empty());
        assert_eq!(outcome.coverage.scope_completeness, 1.0);
        assert_eq!(outcome.progress.allocated, whole.total_allocated);
        drop(merged);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod adopt_tests {
    use super::*;
    use crate::scan::{ScanRequest, prepare_scan, run_scan};
    use crate::store::SnapshotStore;
    use std::path::Path;

    fn fixture(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-adopt-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        std::fs::create_dir_all(dir.join("files").join("sub")).unwrap();
        dir
    }

    fn scanned(root: &Path, store: &Path) -> LoadedSnapshot {
        let prepared = prepare_scan(ScanRequest::new(vec![root.to_path_buf()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        let store = SnapshotStore::open(Some(store.to_path_buf())).unwrap();
        let meta = store
            .save_scan(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let mut snapshot = store.load(&meta.id).unwrap();
        let links = prepared.tree.read().unwrap().link_groups();
        snapshot.tree.restore_link_groups(links);
        snapshot
    }

    #[test]
    fn an_adopted_scan_replaces_the_tree_and_keeps_its_hard_links() {
        let dir = fixture("links");
        let root = dir.join("files");
        std::fs::write(root.join("a.bin"), vec![1u8; 200_000]).unwrap();
        std::fs::hard_link(root.join("a.bin"), root.join("sub").join("b.bin")).unwrap();
        let snapshot = scanned(&root, &dir.join("data"));
        let prepared = prepare_scan(ScanRequest::new(vec![root])).unwrap();

        let outcome = adopt(&prepared, snapshot).unwrap();

        assert_eq!(outcome.scan_id, prepared.id.to_string());
        assert_eq!(outcome.progress.files, 2);
        assert_eq!(outcome.progress.hardlinks, 1);
        let mut tree = prepared.tree.write().unwrap();
        let billed = tree.total_allocated;
        assert!(billed >= 200_000 && billed == outcome.progress.allocated);
        let first = (0..tree.nodes.len() as NodeId)
            .find(|&id| {
                tree.nodes[id as usize].kind == EntryKind::File
                    && tree.nodes[id as usize].allocated > 0
            })
            .unwrap();
        tree.remove_subtree(first);
        assert_eq!(tree.total_allocated, billed);
        drop(tree);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_was_listed_before_keeps_its_id() {
        let dir = fixture("ids");
        let root = dir.join("files");
        std::fs::write(root.join("sub").join("kept.bin"), vec![1u8; 9000]).unwrap();
        std::fs::write(root.join("gone.bin"), vec![1u8; 7000]).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        run_scan(&prepared, |_| {}).unwrap();
        let find = |tree: &Tree, name: &str| {
            (0..tree.nodes.len() as NodeId)
                .find(|&id| tree.node(id).is_some() && tree.name(id) == name)
        };
        let before = prepared.tree.read().unwrap().clone();
        let gone = find(&before, "gone.bin").unwrap();
        std::fs::remove_file(root.join("gone.bin")).unwrap();
        std::fs::create_dir(root.join("a new one")).unwrap();
        std::fs::write(root.join("a new one").join("new.bin"), vec![1u8; 5000]).unwrap();

        adopt(&prepared, scanned(&root, &dir.join("data"))).unwrap();

        let tree = prepared.tree.read().unwrap();
        for name in ["sub", "kept.bin"] {
            assert_eq!(find(&tree, name), find(&before, name));
        }
        assert!(tree.node(gone).is_none());
        let new = find(&tree, "new.bin").unwrap();
        assert!(new as usize >= before.nodes.len());
        assert_eq!(tree.path(new), root.join("a new one").join("new.bin"));
        assert_eq!(tree.total_files, 2);
        assert_eq!(tree.total_logical, 14_000);
        let live = tree.nodes.iter().filter(|node| !node.dead).count();
        assert_eq!(tree.nodes.len() - live, tree.dead_count as usize);
        drop(tree);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_scan_of_another_folder_is_not_adopted() {
        let dir = fixture("other");
        let snapshot = scanned(&dir.join("files").join("sub"), &dir.join("data"));
        let prepared = prepare_scan(ScanRequest::new(vec![dir.join("files")])).unwrap();

        assert!(adopt(&prepared, snapshot).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
