//! Persistent whole-disk name/metadata index ("Dust Index").
//!
//! For now the index is a compact scan tree persisted under the search data
//! directory. It intentionally has no history entry: rebuilding it is cheap
//! and users configure which local roots it covers.

use crate::coverage::RootCoverage;
use crate::error::{Error, Result};
use crate::platform::EntryKind;
use crate::scan::{ScanOptions, ScanStatus};
use crate::store::{
    EncodedTree, SnapshotTotals, read_tree_file, write_encoded_tree_file, write_tree_file,
};
use crate::tree::{NewEntry, NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const INDEX_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IndexMeta {
    pub format: u32,
    pub built_at: String,
    #[serde(default)]
    pub updated_at: Option<String>,
    pub roots: Vec<RootCoverage>,
    pub totals: SnapshotTotals,
    pub options: ScanOptions,
    pub duration_ms: u64,
    pub status: ScanStatus,
    pub coverage_completeness: f64,
    pub issue_count: u64,
}

#[derive(Clone, Debug)]
pub struct IndexStore {
    pub dir: PathBuf,
}

impl IndexStore {
    pub fn open(data_root: &Path) -> Result<Self> {
        let dir = data_root.join("search").join("index");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn meta_path(&self) -> PathBuf {
        self.dir.join("meta.json")
    }

    pub fn tree_path(&self) -> PathBuf {
        self.dir.join("tree.bin")
    }

    pub fn meta(&self) -> Result<Option<IndexMeta>> {
        let path = self.meta_path();
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = fs::read(&path)?;
        let meta: IndexMeta = serde_json::from_slice(&bytes)?;
        Ok(Some(meta))
    }

    pub fn load_tree(&self) -> Result<Option<Tree>> {
        let path = self.tree_path();
        if !path.is_file() {
            return Ok(None);
        }
        read_tree_file(&path).map(Some)
    }

    pub fn save(&self, meta: &IndexMeta, tree: &Tree) -> Result<()> {
        if meta.format > INDEX_FORMAT_VERSION {
            return Err(Error::UnsupportedFormat(format!(
                "index format {} is newer than supported ({INDEX_FORMAT_VERSION})",
                meta.format
            )));
        }
        fs::create_dir_all(&self.dir)?;
        write_tree_file(&self.tree_path(), tree)?;
        self.write_meta(meta)
    }

    /// Save a tree already serialized with [`crate::store::encode_tree`], so
    /// the caller holds no lock on the tree while it is compressed and synced.
    pub fn save_encoded(&self, meta: &IndexMeta, encoded: &EncodedTree) -> Result<()> {
        if meta.format > INDEX_FORMAT_VERSION {
            return Err(Error::UnsupportedFormat(format!(
                "index format {} is newer than supported ({INDEX_FORMAT_VERSION})",
                meta.format
            )));
        }
        fs::create_dir_all(&self.dir)?;
        write_encoded_tree_file(&self.tree_path(), encoded)?;
        self.write_meta(meta)
    }

    fn write_meta(&self, meta: &IndexMeta) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(meta)?;
        let tmp = self.meta_path().with_extension("tmp");
        {
            use std::io::Write;
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(tmp, self.meta_path())?;
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        if self.dir.is_dir() {
            fs::remove_dir_all(&self.dir)?;
        }
        fs::create_dir_all(&self.dir)?;
        Ok(())
    }

    pub fn built(&self) -> bool {
        self.meta_path().is_file() && self.tree_path().is_file()
    }
}

/// Whether enough of the tree is dead that persisting it should drop them.
pub fn needs_compaction(tree: &Tree) -> bool {
    !tree.nodes.is_empty() && (tree.dead_count as usize).saturating_mul(5) > tree.nodes.len()
}

/// A copy of `tree` holding only its live nodes, with the same entries, flags
/// and totals. Node ids change, so it is for persisting, not for a tree that
/// callers hold ids into.
pub fn compacted(tree: &Tree) -> Tree {
    let mut out = Tree::new();
    let old_root = tree.root_id;
    out.nodes[out.root_id as usize].flags = tree.nodes[old_root as usize].flags;
    out.nodes[out.root_id as usize].mtime = tree.nodes[old_root as usize].mtime;
    let mut queue: std::collections::VecDeque<(NodeId, NodeId)> =
        std::collections::VecDeque::from([(old_root, out.root_id)]);
    while let Some((old_dir, new_dir)) = queue.pop_front() {
        let live: Vec<NodeId> = tree
            .children(old_dir)
            .iter()
            .copied()
            .filter(|&child| !tree.nodes[child as usize].dead)
            .collect();
        let entries = live.iter().map(|&child| {
            let node = &tree.nodes[child as usize];
            let is_dir = node.kind == EntryKind::Directory;
            NewEntry {
                name: tree.name_bytes(child).to_vec(),
                kind: node.kind,
                flags: node.flags,
                size: if is_dir { 0 } else { node.size },
                allocated: if is_dir { 0 } else { node.allocated },
                mtime: node.mtime,
            }
        });
        let inserted = out.insert_entries_batch(new_dir, entries);
        for (old, new) in live.into_iter().zip(inserted) {
            if tree.nodes[old as usize].kind == EntryKind::Directory {
                queue.push_back((old, new));
            }
        }
    }
    out
}

/// Build metadata for a completed index scan.
pub fn meta_from_outcome(
    outcome: &crate::scan::ScanOutcome,
    roots: Vec<RootCoverage>,
    options: ScanOptions,
    totals: SnapshotTotals,
) -> IndexMeta {
    let now = crate::now_rfc3339();
    IndexMeta {
        format: INDEX_FORMAT_VERSION,
        built_at: now.clone(),
        updated_at: Some(now),
        roots,
        totals,
        options,
        duration_ms: outcome.duration_ms,
        status: outcome.status,
        coverage_completeness: outcome.coverage.scope_completeness,
        issue_count: outcome.coverage.issue_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_drops_dead_nodes_and_keeps_totals() {
        use crate::platform::FLAG_DENIED;
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/data"), 0, 0, 0);
        let entry = |name: &str, kind: EntryKind, allocated: u64| NewEntry {
            name: name.as_bytes().to_vec(),
            kind,
            flags: 0,
            size: allocated,
            allocated,
            mtime: 7,
        };
        let docs = tree
            .insert_entry(root, entry("docs", EntryKind::Directory, 0))
            .unwrap();
        tree.insert_entry(docs, entry("a.txt", EntryKind::File, 4096))
            .unwrap();
        let locked = tree
            .insert_entry(root, entry("locked", EntryKind::Directory, 0))
            .unwrap();
        tree.set_denied(locked);
        let mut doomed = Vec::new();
        for index in 0..20 {
            doomed.push(
                tree.insert_entry(root, entry(&format!("old-{index}"), EntryKind::File, 512))
                    .unwrap(),
            );
        }
        tree.remove_nodes(&doomed);
        assert!(needs_compaction(&tree));

        let compact = compacted(&tree);
        assert!(!needs_compaction(&compact));
        assert_eq!(compact.nodes.len(), 5);
        assert_eq!(compact.total_allocated, tree.total_allocated);
        assert_eq!(compact.total_files, tree.total_files);
        assert_eq!(compact.total_dirs, tree.total_dirs);
        assert!(compact.ensure_consistent());
        let file = compact
            .find_by_path(Path::new("/data/docs/a.txt"))
            .expect("live file kept");
        assert_eq!(compact.nodes[file as usize].mtime, 7);
        let locked = compact.find_by_path(Path::new("/data/locked")).unwrap();
        assert!(compact.nodes[locked as usize].flags & FLAG_DENIED != 0);
        assert!(compact.find_by_path(Path::new("/data/old-3")).is_none());
    }

    #[test]
    fn empty_store_reports_no_index() {
        let dir = std::env::temp_dir().join(format!(
            "dustbunny-index-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = IndexStore::open(&dir).unwrap();
        assert!(!store.built());
        assert!(store.meta().unwrap().is_none());
        assert!(store.load_tree().unwrap().is_none());
        store.clear().unwrap();
        let _ = fs::remove_dir_all(dir);
    }
}
