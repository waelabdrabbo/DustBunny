//! Versioned, crash-safe scan snapshot storage.

use crate::coverage::{Confidence, CoverageReport, LiveCoverage, RootCoverage, ScanScope};
use crate::error::{Error, Result};
use crate::paths::{OsBytes, path_key};
use crate::scan::{PreparedScan, ScanOptions, ScanOutcome, ScanStatus};
use crate::tree::Tree;
use crate::{SNAPSHOT_FORMAT_VERSION, TREE_FORMAT_VERSION};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const TREE_MAGIC: &[u8; 8] = b"DUSTTREE";
const META_FILE: &str = "meta.json";
const TREE_FILE: &str = "tree.bin";
const COVERAGE_FILE: &str = "coverage.json";
const LIVE_FILE: &str = "live.log";

#[derive(Clone, Debug)]
pub struct DataPaths {
    pub root: PathBuf,
    pub scans: PathBuf,
    pub search: PathBuf,
    pub logs: PathBuf,
    pub settings_file: PathBuf,
    pub cli_dir: PathBuf,
}

impl DataPaths {
    pub fn resolve(root: Option<PathBuf>) -> Self {
        let root = root.unwrap_or_else(crate::default_data_dir);
        Self {
            scans: root.join("scans"),
            search: root.join("search"),
            logs: root.join("logs"),
            settings_file: root.join("settings.json"),
            cli_dir: root.join("bin"),
            root,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        for dir in [
            &self.root,
            &self.scans,
            &self.search,
            &self.logs,
            &self.cli_dir,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotTotals {
    pub logical: u64,
    pub allocated: u64,
    pub files: u32,
    pub dirs: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoverageSummary {
    pub scope_completeness: f64,
    pub volume_coverage: Option<f64>,
    #[serde(default)]
    pub volume_used_bytes: u64,
    pub confidence: Confidence,
    pub issue_count: u64,
    pub canceled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveStateMeta {
    pub enabled: bool,
    pub state: String,
    pub added: u64,
    pub removed: u64,
    pub modified: u64,
    pub net_allocated: i64,
    pub updated_at: Option<String>,
}

impl Default for LiveStateMeta {
    fn default() -> Self {
        Self {
            enabled: false,
            state: "off".to_owned(),
            added: 0,
            removed: 0,
            modified: 0,
            net_allocated: 0,
            updated_at: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotMeta {
    pub format: u32,
    pub tree_format: u32,
    pub id: String,
    pub app_version: String,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub updated_at: Option<String>,
    pub status: ScanStatus,
    pub roots: Vec<RootCoverage>,
    pub scope: ScanScope,
    pub options: ScanOptions,
    pub totals: SnapshotTotals,
    pub coverage: CoverageSummary,
    pub duration_ms: u64,
    pub pinned: bool,
    pub live: LiveStateMeta,
    /// What a comparison can still name without the tree. Records written
    /// before the catalog existed have none.
    #[serde(default)]
    pub catalog: Option<crate::catalog::ScanCatalog>,
}

impl SnapshotMeta {
    pub fn display_roots(&self) -> String {
        self.roots
            .iter()
            .map(|root| root.display_path.clone())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Clone, Debug)]
pub struct LoadedSnapshot {
    pub meta: SnapshotMeta,
    pub tree: Tree,
    pub coverage: CoverageReport,
}

#[derive(Clone, Debug)]
pub struct SnapshotStore {
    pub paths: DataPaths,
}

impl SnapshotStore {
    pub fn open(root: Option<PathBuf>) -> Result<Self> {
        let paths = DataPaths::resolve(root);
        paths.ensure()?;
        Ok(Self { paths })
    }

    pub fn snapshot_dir(&self, id: &str) -> PathBuf {
        self.paths.scans.join(id)
    }

    /// Persist a finished scan including its tree. Used by the CLI, which can
    /// reopen saved scans.
    pub fn save_scan(
        &self,
        prepared: &PreparedScan,
        outcome: &ScanOutcome,
        finished_at: &str,
    ) -> Result<SnapshotMeta> {
        self.save(prepared, outcome, finished_at, true)
    }

    /// Persist a finished scan as a history record: meta and coverage, no tree.
    /// The desktop app keeps scans in memory for the session and stores only
    /// the numbers, so a later launch never has to read a multi-hundred-MB tree.
    pub fn save_record(
        &self,
        prepared: &PreparedScan,
        outcome: &ScanOutcome,
        finished_at: &str,
    ) -> Result<SnapshotMeta> {
        self.save(prepared, outcome, finished_at, false)
    }

    fn save(
        &self,
        prepared: &PreparedScan,
        outcome: &ScanOutcome,
        finished_at: &str,
        include_tree: bool,
    ) -> Result<SnapshotMeta> {
        let id = prepared.id.to_string();
        let final_dir = self.snapshot_dir(&id);
        if final_dir.exists() {
            return Err(Error::Internal(format!("snapshot {id} already exists")));
        }
        let tmp_dir = self.paths.scans.join(format!(".tmp-{id}"));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir)?;
        let result = (|| -> Result<SnapshotMeta> {
            let tree = prepared
                .tree
                .read()
                .map_err(|_| Error::Internal("scan tree lock poisoned".into()))?;
            let meta = SnapshotMeta {
                format: SNAPSHOT_FORMAT_VERSION,
                tree_format: TREE_FORMAT_VERSION,
                id: id.clone(),
                app_version: crate::APP_VERSION.to_owned(),
                created_at: prepared
                    .started_at
                    .format(&Rfc3339)
                    .unwrap_or_else(|_| crate::now_rfc3339()),
                finished_at: Some(finished_at.to_owned()),
                updated_at: Some(finished_at.to_owned()),
                status: outcome.status,
                roots: prepared.scope.roots.clone(),
                scope: prepared.scope.clone(),
                options: prepared.options.clone(),
                totals: SnapshotTotals {
                    logical: tree.total_logical,
                    allocated: tree.total_allocated,
                    files: tree.total_files,
                    dirs: tree.total_dirs,
                },
                coverage: CoverageSummary {
                    scope_completeness: outcome.coverage.scope_completeness,
                    volume_coverage: outcome.coverage.volume_coverage,
                    volume_used_bytes: outcome.coverage.volume_used_bytes,
                    confidence: outcome.coverage.confidence,
                    issue_count: outcome.coverage.issue_count,
                    canceled: outcome.coverage.canceled,
                },
                duration_ms: outcome.duration_ms,
                pinned: false,
                live: LiveStateMeta {
                    enabled: prepared.options.live_updates,
                    state: if prepared.options.live_updates {
                        "pending".to_owned()
                    } else {
                        "off".to_owned()
                    },
                    ..LiveStateMeta::default()
                },
                catalog: Some(crate::catalog::build(&tree)),
            };
            if include_tree {
                write_tree_atomic(&tmp_dir.join(TREE_FILE), &tree)?;
            }
            fs::write(
                tmp_dir.join(COVERAGE_FILE),
                serde_json::to_vec_pretty(&outcome.coverage)?,
            )?;
            write_json_atomic(&tmp_dir.join(META_FILE), &meta)?;
            Ok(meta)
        })();
        match result {
            Ok(meta) => {
                fs::rename(&tmp_dir, &final_dir)?;
                Ok(meta)
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                Err(err)
            }
        }
    }

    pub fn has_tree(&self, id: &str) -> bool {
        self.snapshot_dir(id).join(TREE_FILE).is_file()
    }

    pub fn load(&self, id: &str) -> Result<LoadedSnapshot> {
        let dir = self.snapshot_dir(id);
        if !dir.is_dir() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        let meta: SnapshotMeta = read_json(&dir.join(META_FILE))?;
        if meta.format > SNAPSHOT_FORMAT_VERSION {
            return Err(Error::UnsupportedFormat(format!(
                "snapshot format {} is newer than this app supports ({SNAPSHOT_FORMAT_VERSION})",
                meta.format
            )));
        }
        let tree_path = dir.join(TREE_FILE);
        if !tree_path.is_file() {
            return Err(Error::NotFound(format!(
                "scan {id} is kept as a history record; scan again to view its results"
            )));
        }
        let tree = read_tree(&tree_path)?;
        let coverage: CoverageReport = read_json(&dir.join(COVERAGE_FILE))?;
        Ok(LoadedSnapshot {
            meta,
            tree,
            coverage,
        })
    }

    pub fn load_meta(&self, id: &str) -> Result<SnapshotMeta> {
        let path = self.snapshot_dir(id).join(META_FILE);
        read_json(&path)
    }

    pub fn load_coverage(&self, id: &str) -> Result<CoverageReport> {
        let path = self.snapshot_dir(id).join(COVERAGE_FILE);
        read_json(&path)
    }

    pub fn list(&self) -> Result<Vec<SnapshotMeta>> {
        let mut metas = Vec::new();
        if !self.paths.scans.is_dir() {
            return Ok(metas);
        }
        for entry in fs::read_dir(&self.paths.scans)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let meta_path = entry.path().join(META_FILE);
            if !meta_path.is_file() {
                continue;
            }
            match read_json::<SnapshotMeta>(&meta_path) {
                Ok(meta) => metas.push(meta),
                Err(err) => {
                    tracing::warn!(?err, path = %meta_path.display(), "skipping unreadable snapshot")
                }
            }
        }
        metas.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(metas)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let dir = self.snapshot_dir(id);
        if !dir.exists() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<SnapshotMeta> {
        let dir = self.snapshot_dir(id);
        let path = dir.join(META_FILE);
        let mut meta: SnapshotMeta = read_json(&path)?;
        meta.pinned = pinned;
        write_json_atomic(&path, &meta)?;
        Ok(meta)
    }

    pub fn update_live(&self, id: &str, live: &LiveCoverage, totals: SnapshotTotals) -> Result<()> {
        let dir = self.snapshot_dir(id);
        let path = dir.join(META_FILE);
        let mut meta: SnapshotMeta = read_json(&path)?;
        meta.live = LiveStateMeta {
            enabled: live.enabled,
            state: live.state.clone(),
            added: live.added,
            removed: live.removed,
            modified: live.modified,
            net_allocated: live.net_allocated,
            updated_at: live.updated_at.clone(),
        };
        meta.updated_at = Some(crate::now_rfc3339());
        meta.totals = totals;
        write_json_atomic(&path, &meta)?;
        Ok(())
    }

    pub fn live_log_path(&self, id: &str) -> PathBuf {
        self.snapshot_dir(id).join(LIVE_FILE)
    }

    /// Persist the current live totals over the snapshot, and refresh its tree
    /// when this snapshot keeps one. History records update their numbers only.
    pub fn persist_live(
        &self,
        id: &str,
        tree: &Tree,
        totals: SnapshotTotals,
        live: &LiveStateMeta,
    ) -> Result<()> {
        self.persist_live_inner(id, tree, totals, live, false)
    }

    /// [`Self::persist_live`] plus a fresh file-type catalog. The catalog walks
    /// the whole tree, so live batches ask for it on a slower cadence than the
    /// totals; cleanup results rebuild it because they removed entries.
    pub fn persist_live_catalog(
        &self,
        id: &str,
        tree: &Tree,
        totals: SnapshotTotals,
        live: &LiveStateMeta,
    ) -> Result<()> {
        self.persist_live_inner(id, tree, totals, live, true)
    }

    fn persist_live_inner(
        &self,
        id: &str,
        tree: &Tree,
        totals: SnapshotTotals,
        live: &LiveStateMeta,
        rebuild_catalog: bool,
    ) -> Result<()> {
        let dir = self.snapshot_dir(id);
        let meta_path = dir.join(META_FILE);
        if !meta_path.is_file() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        let tree_path = dir.join(TREE_FILE);
        if tree_path.is_file() {
            write_tree_atomic(&tree_path, tree)?;
        }
        let mut meta: SnapshotMeta = read_json(&meta_path)?;
        meta.totals = totals;
        meta.live = live.clone();
        if rebuild_catalog || meta.catalog.is_none() {
            meta.catalog = Some(crate::catalog::build(tree));
        }
        meta.updated_at = Some(crate::now_rfc3339());
        write_json_atomic(&meta_path, &meta)?;
        Ok(())
    }

    /// One-time migration for history-only storage: drop persisted scan trees
    /// and live journals, keeping each snapshot's meta and coverage. Returns
    /// how many snapshots changed and how many bytes were freed.
    pub fn drop_saved_trees(&self) -> Result<(usize, u64)> {
        let mut changed = 0usize;
        let mut freed = 0u64;
        for meta in self.list()? {
            let dir = self.snapshot_dir(&meta.id);
            let mut removed = false;
            for name in [TREE_FILE, LIVE_FILE] {
                let path = dir.join(name);
                let Ok(metadata) = fs::metadata(&path) else {
                    continue;
                };
                if fs::remove_file(&path).is_ok() {
                    freed = freed.saturating_add(metadata.len());
                    removed = true;
                }
            }
            if removed {
                changed += 1;
            }
        }
        Ok((changed, freed))
    }

    /// Remove snapshots beyond the retention limits. Pinned snapshots are kept.
    pub fn apply_retention(&self, max_scans: usize, max_age_days: u64) -> Result<usize> {
        let metas = self.list()?;
        let mut removable: Vec<&SnapshotMeta> = metas.iter().filter(|m| !m.pinned).collect();
        let now = OffsetDateTime::now_utc();
        let mut removed = 0usize;
        let mut kept = metas.iter().filter(|m| m.pinned).count();
        for meta in removable.drain(..) {
            let too_old = OffsetDateTime::parse(&meta.created_at, &Rfc3339)
                .map(|created| (now - created).whole_days() >= max_age_days as i64)
                .unwrap_or(false);
            if too_old || kept >= max_scans {
                self.delete(&meta.id)?;
                removed += 1;
            } else {
                kept += 1;
            }
        }
        Ok(removed)
    }

    pub fn total_bytes(&self) -> u64 {
        let Ok(metas) = self.list() else {
            return 0;
        };
        let mut total = 0u64;
        for meta in metas {
            let dir = self.snapshot_dir(&meta.id);
            let tree = dir.join(TREE_FILE);
            if let Ok(metadata) = fs::metadata(tree) {
                total = total.saturating_add(metadata.len());
            }
            for name in [META_FILE, COVERAGE_FILE, LIVE_FILE] {
                if let Ok(metadata) = fs::metadata(dir.join(name)) {
                    total = total.saturating_add(metadata.len());
                }
            }
        }
        total
    }

    pub fn resolve_snapshot_id(&self, id: &str) -> Result<String> {
        if id == "latest" {
            self.list()?
                .into_iter()
                .next()
                .map(|meta| meta.id)
                .ok_or_else(|| Error::NotFound("no scans yet".into()))
        } else if self.snapshot_dir(id).is_dir() {
            Ok(id.to_owned())
        } else {
            Err(Error::NotFound(format!("scan snapshot {id}")))
        }
    }
}

pub fn write_tree_file(path: &Path, tree: &Tree) -> Result<()> {
    write_tree_atomic(path, tree)
}

pub fn read_tree_file(path: &Path) -> Result<Tree> {
    read_tree(path)
}

fn write_tree_atomic(path: &Path, tree: &Tree) -> Result<()> {
    let uncompressed = postcard::to_stdvec(tree)
        .map_err(|err| Error::Internal(format!("cannot encode scan tree: {err}")))?;
    let compressed = zstd::stream::encode_all(std::io::Cursor::new(&uncompressed), 3)
        .map_err(|err| Error::Internal(format!("cannot compress scan tree: {err}")))?;
    let crc = crc32fast::hash(&compressed);
    let mut out = Vec::with_capacity(24 + compressed.len());
    out.extend_from_slice(TREE_MAGIC);
    out.extend_from_slice(&TREE_FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(uncompressed.len() as u64).to_le_bytes());
    out.extend_from_slice(&compressed);
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&out)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_tree(path: &Path) -> Result<Tree> {
    let bytes = fs::read(path)?;
    if bytes.len() < 24 {
        return Err(Error::DataCorrupt("scan tree is truncated".into()));
    }
    if &bytes[..8] != TREE_MAGIC {
        return Err(Error::DataCorrupt(
            "scan tree has a bad magic header".into(),
        ));
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().expect("slice length"));
    if version > TREE_FORMAT_VERSION {
        return Err(Error::UnsupportedFormat(format!(
            "scan tree format {version} is newer than supported ({TREE_FORMAT_VERSION})"
        )));
    }
    let crc = u32::from_le_bytes(bytes[12..16].try_into().expect("slice length"));
    let uncompressed_len = u64::from_le_bytes(bytes[16..24].try_into().expect("slice length"));
    if uncompressed_len > 8 * 1024 * 1024 * 1024 {
        return Err(Error::DataCorrupt("scan tree is unreasonably large".into()));
    }
    let compressed = &bytes[24..];
    if crc32fast::hash(compressed) != crc {
        return Err(Error::DataCorrupt("scan tree checksum mismatch".into()));
    }
    let decoded = zstd::stream::decode_all(std::io::Cursor::new(compressed))
        .map_err(|err| Error::DataCorrupt(format!("cannot decompress scan tree: {err}")))?;
    if decoded.len() as u64 != uncompressed_len {
        return Err(Error::DataCorrupt("scan tree length mismatch".into()));
    }
    postcard::from_bytes(&decoded)
        .map_err(|err| Error::DataCorrupt(format!("cannot decode scan tree: {err}")))
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    fs::rename(tmp, path)?;
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let bytes = fs::read(path)?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Encode a path for the JSON-facing coverage report. Kept here so the scanner
/// and search results use exactly the same convention.
pub fn encode_path(path: &Path) -> String {
    BASE64.encode(OsBytes::from_path(path).0)
}

/// Decode a path produced by [`encode_path`].
pub fn decode_path(encoded: &str) -> Result<PathBuf> {
    let bytes = BASE64
        .decode(encoded)
        .map_err(|err| Error::Internal(format!("invalid path encoding: {err}")))?;
    Ok(PathBuf::from(OsBytes::from(bytes).as_os_str()))
}

/// Metadata used by tests and diagnostics.
pub fn is_inside(path: &Path, root: &Path) -> bool {
    let path = path_key(path);
    let root = path_key(root);
    root.is_empty() || path == root || path.starts_with(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::EntryKind;
    use crate::scan::{PreparedScan, ScanOutcome, ScanRequest, prepare_scan, run_scan};
    use crate::tree::NewEntry;

    fn temp_root(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "dustbunny-store-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn saves_and_loads_snapshot() {
        let root = temp_root("save");
        fs::write(root.join("a.txt"), b"hello").unwrap();
        fs::create_dir_all(root.join("nested")).unwrap();
        let mut file = fs::File::create(root.join("nested/b.bin")).unwrap();
        file.write_all(&vec![7u8; 1024]).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        let data = temp_root("data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let finished = crate::now_rfc3339();
        let meta = store.save_scan(&prepared, &outcome, &finished).unwrap();
        assert_eq!(meta.id, prepared.id.to_string());
        assert!(store.snapshot_dir(&meta.id).is_dir());
        let loaded = store.load(&meta.id).unwrap();
        assert_eq!(loaded.meta.id, meta.id);
        assert_eq!(loaded.tree.total_files, meta.totals.files);
        assert_eq!(loaded.coverage.counts.files, outcome.progress.files);
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].created_at.as_str() >= "2020");
        store.set_pinned(&meta.id, true).unwrap();
        assert!(store.list().unwrap()[0].pinned);
        store.delete(&meta.id).unwrap();
        assert!(store.list().unwrap().is_empty());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    fn prepared_fixture(name: &str) -> (PreparedScan, ScanOutcome, PathBuf) {
        let root = temp_root(name);
        fs::write(root.join("a.txt"), b"hello").unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        (prepared, outcome, root)
    }

    #[test]
    fn saves_record_without_tree() {
        let (prepared, outcome, root) = prepared_fixture("record");
        let data = temp_root("record-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_record(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let dir = store.snapshot_dir(&meta.id);
        assert!(!dir.join("tree.bin").exists());
        assert!(dir.join("meta.json").is_file());
        assert!(dir.join("coverage.json").is_file());
        assert!(!store.has_tree(&meta.id));
        assert!(matches!(store.load(&meta.id), Err(Error::NotFound(_))));
        // The record keeps enough to name what a comparison changed.
        let catalog = meta.catalog.as_ref().expect("catalog");
        assert!(catalog.files[0].path.ends_with("/a.txt"));
        assert_eq!(
            catalog.types[0].file_type,
            crate::filetypes::FileType::Document
        );

        let totals = SnapshotTotals {
            logical: 12,
            allocated: 34,
            files: 5,
            dirs: 6,
        };
        {
            let tree = prepared.tree.read().unwrap();
            store
                .persist_live(&meta.id, &tree, totals.clone(), &meta.live)
                .unwrap();
        }
        let updated = store.load_meta(&meta.id).unwrap();
        assert_eq!(updated.totals.allocated, 34);
        assert!(!dir.join("tree.bin").exists());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn live_persist_rebuilds_the_catalog_only_when_asked() {
        let (prepared, outcome, root) = prepared_fixture("catalog");
        let data = temp_root("catalog-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_record(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let types = |meta: &SnapshotMeta| meta.catalog.as_ref().unwrap().types.len();

        {
            let mut tree = prepared.tree.write().unwrap();
            let scan_root = tree.scan_roots()[0];
            tree.insert_entry(
                scan_root,
                NewEntry {
                    name: b"still.png".to_vec(),
                    kind: EntryKind::File,
                    flags: 0,
                    size: 16,
                    allocated: 4096,
                    mtime: 1,
                },
            )
            .unwrap();
        }
        let totals = SnapshotTotals {
            logical: 21,
            allocated: 6144,
            files: 2,
            dirs: 1,
        };
        {
            let tree = prepared.tree.read().unwrap();
            store
                .persist_live(&meta.id, &tree, totals.clone(), &meta.live)
                .unwrap();
        }
        let totals_only = store.load_meta(&meta.id).unwrap();
        {
            let tree = prepared.tree.read().unwrap();
            store
                .persist_live_catalog(&meta.id, &tree, totals, &meta.live)
                .unwrap();
        }
        let with_catalog = store.load_meta(&meta.id).unwrap();

        assert_eq!(types(&totals_only), types(&meta));
        assert_eq!(with_catalog.totals.allocated, 6144);
        assert!(types(&with_catalog) > types(&meta));
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn drops_saved_trees_and_keeps_records() {
        let (prepared, outcome, root) = prepared_fixture("drop");
        let data = temp_root("drop-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_scan(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        assert!(store.has_tree(&meta.id));

        let (changed, freed) = store.drop_saved_trees().unwrap();
        assert_eq!(changed, 1);
        assert!(freed > 0);
        assert!(!store.has_tree(&meta.id));
        assert!(store.load_meta(&meta.id).is_ok());
        assert!(matches!(store.load(&meta.id), Err(Error::NotFound(_))));
        assert_eq!(store.drop_saved_trees().unwrap(), (0, 0));

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn rejects_missing_snapshot() {
        let data = temp_root("missing");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        assert!(matches!(store.load("nope"), Err(Error::NotFound(_))));
        let _ = fs::remove_dir_all(data);
    }
}
