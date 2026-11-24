//! Persistent whole-disk name/metadata index ("Dust Index").
//!
//! For now the index is a compact scan tree persisted under the search data
//! directory. It intentionally has no history entry: rebuilding it is cheap
//! and users configure which local roots it covers.

use crate::coverage::RootCoverage;
use crate::error::{Error, Result};
use crate::scan::{ScanOptions, ScanStatus};
use crate::store::{SnapshotTotals, read_tree_file, write_tree_file};
use crate::tree::Tree;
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
