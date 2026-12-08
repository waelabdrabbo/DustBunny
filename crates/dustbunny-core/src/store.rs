//! Versioned, crash-safe scan snapshot storage.

use crate::coverage::{Confidence, CoverageReport, RootCoverage, ScanScope};
use crate::error::{Error, Result};
use crate::paths::{OsBytes, path_key};
use crate::scan::{PreparedScan, ScanOptions, ScanOutcome, ScanStatus};
use crate::source::ScanOrigin;
use crate::tree::Tree;
use crate::{SNAPSHOT_FORMAT_VERSION, TREE_FORMAT_VERSION};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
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
    #[serde(default)]
    pub keep_tree: bool,
    #[serde(default)]
    pub tree_bytes: Option<u64>,
    /// Changes a watcher or a cleanup applied after the scan finished. The
    /// totals above stay as the scan measured them.
    pub live: LiveStateMeta,
    /// Where this run read from. Records written before remote scans existed
    /// are local.
    #[serde(default)]
    pub origin: ScanOrigin,
    /// What a comparison can still name without the tree. Records written
    /// before the catalog existed have none.
    #[serde(default)]
    pub catalog: Option<crate::catalog::ScanCatalog>,
}

/// Where a run looked: its roots as a set with trailing separators dropped, so
/// `A, B` and `B, A` are one location. `None` when a run has no roots, which
/// leaves it a location of its own. The interface's `locationKey` matches this.
pub fn location_key<'a>(roots: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut keys: Vec<&str> = roots
        .into_iter()
        .map(|root| root.trim_end_matches(['/', '\\']))
        .collect();
    if keys.is_empty() {
        return None;
    }
    keys.sort_unstable();
    Some(keys.join("\n"))
}

impl SnapshotMeta {
    pub fn location_key(&self) -> Option<String> {
        location_key(self.roots.iter().map(|root| root.display_path.as_str()))
    }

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
    meta_lock: Arc<Mutex<()>>,
}

impl SnapshotStore {
    pub fn open(root: Option<PathBuf>) -> Result<Self> {
        let paths = DataPaths::resolve(root);
        paths.ensure()?;
        Ok(Self {
            paths,
            meta_lock: Arc::new(Mutex::new(())),
        })
    }

    /// Serialise a record's meta read-modify-write so two updates of the same
    /// record cannot each read the same version and overwrite one another.
    fn lock_meta(&self) -> Result<MutexGuard<'_, ()>> {
        self.meta_lock
            .lock()
            .map_err(|_| Error::Internal("snapshot meta lock poisoned".into()))
    }

    pub fn snapshot_dir(&self, id: &str) -> PathBuf {
        self.paths.scans.join(id)
    }

    /// The directory a record id names, refusing an id that could resolve
    /// outside the scans root. Record ids and API callers are not trusted.
    fn checked_snapshot_dir(&self, id: &str) -> Result<PathBuf> {
        if !plain_snapshot_id(id) {
            return Err(Error::InvalidPath(format!(
                "scan snapshot id must be a single directory name: {id}"
            )));
        }
        Ok(self.snapshot_dir(id))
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
                keep_tree: false,
                tree_bytes: None,
                live: LiveStateMeta {
                    enabled: prepared.options.live_updates,
                    state: if prepared.options.live_updates {
                        "pending".to_owned()
                    } else {
                        "off".to_owned()
                    },
                    ..LiveStateMeta::default()
                },
                catalog: Some(crate::catalog::build_with(
                    &tree,
                    prepared.origin.is_remote(),
                )),
                origin: prepared.origin.clone(),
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
        self.checked_snapshot_dir(id)
            .map(|dir| dir.join(TREE_FILE).is_file())
            .unwrap_or(false)
    }

    pub fn load(&self, id: &str) -> Result<LoadedSnapshot> {
        let dir = self.checked_snapshot_dir(id)?;
        if !dir.is_dir() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        let meta: SnapshotMeta = read_snapshot_meta(&dir)?;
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
        let coverage = read_coverage(&dir.join(COVERAGE_FILE))?;
        Ok(LoadedSnapshot {
            meta,
            tree,
            coverage,
        })
    }

    pub fn load_meta(&self, id: &str) -> Result<SnapshotMeta> {
        let dir = self.checked_snapshot_dir(id)?;
        read_snapshot_meta(&dir)
    }

    pub fn load_coverage(&self, id: &str) -> Result<CoverageReport> {
        let path = self.checked_snapshot_dir(id)?.join(COVERAGE_FILE);
        read_coverage(&path)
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
            match read_snapshot_meta(&entry.path()) {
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
        let dir = self.checked_snapshot_dir(id)?;
        if !dir.exists() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<SnapshotMeta> {
        let dir = self.checked_snapshot_dir(id)?;
        let _guard = self.lock_meta()?;
        let path = dir.join(META_FILE);
        let mut meta: SnapshotMeta = read_json(&path)?;
        meta.pinned = pinned;
        if !pinned && meta.keep_tree {
            meta.keep_tree = false;
            meta.tree_bytes = None;
            let _ = fs::remove_file(dir.join(TREE_FILE));
        }
        write_json_atomic(&path, &meta)?;
        Ok(meta)
    }

    /// Keep or drop a record's tree. The tree comes serialized by
    /// [`encode_tree`], so the caller can release its lock before the write.
    pub fn set_keep_tree(
        &self,
        id: &str,
        keep: bool,
        tree: Option<&EncodedTree>,
    ) -> Result<SnapshotMeta> {
        let dir = self.checked_snapshot_dir(id)?;
        let _guard = self.lock_meta()?;
        let path = dir.join(META_FILE);
        let mut meta: SnapshotMeta = read_json(&path)?;
        let tree_path = dir.join(TREE_FILE);
        if keep {
            if let Some(tree) = tree {
                write_encoded_tree_file(&tree_path, tree)?;
            } else if !tree_path.is_file() {
                return Err(Error::NotFound(
                    "the scan tree is no longer in memory; rescan to retain its tree".to_owned(),
                ));
            }
            meta.pinned = true;
            meta.keep_tree = true;
            meta.tree_bytes = fs::metadata(&tree_path).ok().map(|m| m.len());
        } else {
            meta.keep_tree = false;
            meta.tree_bytes = None;
            let _ = fs::remove_file(&tree_path);
        }
        write_json_atomic(&path, &meta)?;
        Ok(meta)
    }

    pub fn live_log_path(&self, id: &str) -> PathBuf {
        self.snapshot_dir(id).join(LIVE_FILE)
    }

    /// Persist what a watcher observed since the scan finished. The measurement
    /// the scan recorded — totals and catalog — stays as written, so comparing
    /// two runs compares what each of them measured; only the live block and
    /// its timestamp move. A caller that already holds the tree passes it,
    /// serialized by [`encode_tree`], so a snapshot that keeps one stays
    /// current.
    pub fn persist_live_state(
        &self,
        id: &str,
        live: &LiveStateMeta,
        tree: Option<&EncodedTree>,
    ) -> Result<()> {
        let dir = self.checked_snapshot_dir(id)?;
        let _guard = self.lock_meta()?;
        let meta_path = dir.join(META_FILE);
        if !meta_path.is_file() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        if let Some(tree) = tree {
            let tree_path = dir.join(TREE_FILE);
            if tree_path.is_file() {
                write_encoded_tree_file(&tree_path, tree)?;
            }
        }
        let mut meta: SnapshotMeta = read_json(&meta_path)?;
        meta.live = live.clone();
        meta.updated_at = Some(crate::now_rfc3339());
        write_json_atomic(&meta_path, &meta)?;
        Ok(())
    }

    /// Whether this snapshot still carries a tree file that has to move with
    /// the record. Desktop records keep only their measurement.
    pub fn keeps_tree(&self, id: &str) -> bool {
        self.checked_snapshot_dir(id)
            .map(|dir| dir.join(TREE_FILE).is_file())
            .unwrap_or(false)
    }

    /// Rewrite a snapshot that keeps a tree after its entries changed, so the
    /// tree on disk and the totals and catalog rolled up from it stay in step.
    /// History records have no tree; they keep their measurement and use
    /// [`Self::persist_live_state`].
    pub fn persist_snapshot(
        &self,
        id: &str,
        tree: &Tree,
        totals: SnapshotTotals,
        live: &LiveStateMeta,
    ) -> Result<()> {
        let dir = self.checked_snapshot_dir(id)?;
        let _guard = self.lock_meta()?;
        let meta_path = dir.join(META_FILE);
        if !meta_path.is_file() {
            return Err(Error::NotFound(format!("scan snapshot {id}")));
        }
        write_tree_atomic(&dir.join(TREE_FILE), tree)?;
        let mut meta: SnapshotMeta = read_json(&meta_path)?;
        meta.totals = totals;
        meta.catalog = Some(crate::catalog::build(tree));
        meta.live = live.clone();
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
        if !self.paths.scans.is_dir() {
            return Ok((changed, freed));
        }
        for entry in fs::read_dir(&self.paths.scans)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let dir = entry.path();
            let meta_path = dir.join(META_FILE);
            if !meta_path.is_file() {
                continue;
            }
            if let Ok(meta) = read_json::<SnapshotMeta>(&meta_path)
                && meta.pinned
                && meta.keep_tree
            {
                continue;
            }
            if let Some(bytes) = drop_tree_files(&dir) {
                freed = freed.saturating_add(bytes);
                changed += 1;
            }
        }
        Ok((changed, freed))
    }

    /// Launch housekeeping in one pass over the records, reading each meta
    /// once: with `drop_trees`, the history-only migration of
    /// [`Self::drop_saved_trees`]; then the retention of
    /// [`Self::apply_retention`].
    pub fn startup_housekeeping(
        &self,
        drop_trees: bool,
        max_scans: usize,
        max_age_days: u64,
    ) -> Result<Housekeeping> {
        let mut report = Housekeeping::default();
        let mut metas = Vec::new();
        if !self.paths.scans.is_dir() {
            return Ok(report);
        }
        for entry in fs::read_dir(&self.paths.scans)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() || entry.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            let dir = entry.path();
            let meta_path = dir.join(META_FILE);
            if !meta_path.is_file() {
                continue;
            }
            let meta = read_snapshot_meta(&dir);
            let keeps_tree = meta
                .as_ref()
                .is_ok_and(|meta| meta.pinned && meta.keep_tree);
            if drop_trees && !keeps_tree {
                let freed = drop_tree_files(&dir);
                if freed.is_some() {
                    report.trees_dropped += 1;
                }
                report.bytes_freed = report.bytes_freed.saturating_add(freed.unwrap_or(0));
            }
            match meta {
                Ok(meta) => metas.push(meta),
                Err(err) => {
                    tracing::warn!(?err, path = %meta_path.display(), "skipping unreadable snapshot")
                }
            }
        }
        metas.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        report.expired = self.retain(&metas, max_scans, max_age_days)?;
        Ok(report)
    }

    /// Remove snapshots beyond the retention limits. Pinned snapshots are kept.
    pub fn apply_retention(&self, max_scans: usize, max_age_days: u64) -> Result<usize> {
        self.retain(&self.list()?, max_scans, max_age_days)
    }

    /// Retention over `metas`, newest first.
    fn retain(&self, metas: &[SnapshotMeta], max_scans: usize, max_age_days: u64) -> Result<usize> {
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

    /// Stored scans and the bytes their records occupy, in one directory pass.
    pub fn usage(&self) -> Result<(usize, u64)> {
        let mut count = 0usize;
        let mut bytes = 0u64;
        if !self.paths.scans.is_dir() {
            return Ok((count, bytes));
        }
        for entry in fs::read_dir(&self.paths.scans)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let dir = entry.path();
            if !dir.join(META_FILE).is_file() {
                continue;
            }
            count += 1;
            for name in [TREE_FILE, META_FILE, COVERAGE_FILE, LIVE_FILE] {
                if let Ok(metadata) = fs::metadata(dir.join(name)) {
                    bytes = bytes.saturating_add(metadata.len());
                }
            }
        }
        Ok((count, bytes))
    }

    pub fn total_bytes(&self) -> u64 {
        self.usage().map(|(_, bytes)| bytes).unwrap_or(0)
    }

    pub fn resolve_snapshot_id(&self, id: &str) -> Result<String> {
        if id == "latest" {
            self.list()?
                .into_iter()
                .next()
                .map(|meta| meta.id)
                .ok_or_else(|| Error::NotFound("no scans yet".into()))
        } else if self.checked_snapshot_dir(id)?.is_dir() {
            Ok(id.to_owned())
        } else {
            Err(Error::NotFound(format!("scan snapshot {id}")))
        }
    }
}

/// What [`SnapshotStore::startup_housekeeping`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Housekeeping {
    pub trees_dropped: usize,
    pub bytes_freed: u64,
    pub expired: usize,
}

/// Snapshot ids name one directory directly under the scans root. Anything
/// else — an absolute path, a separator, a parent component — is refused
/// before a read or a removal.
fn plain_snapshot_id(id: &str) -> bool {
    let mut components = Path::new(id).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// Read a record's meta and pin its id to the directory it lives in. The id
/// field is data from disk while retention deletes by id, so the directory the
/// record was found in is the only id that can be trusted.
fn read_snapshot_meta(dir: &Path) -> Result<SnapshotMeta> {
    let mut meta: SnapshotMeta = read_json(&dir.join(META_FILE))?;
    if let Some(name) = dir.file_name() {
        meta.id = name.to_string_lossy().into_owned();
    }
    for root in meta.roots.iter_mut().chain(meta.scope.roots.iter_mut()) {
        root.strip_verbatim();
    }
    Ok(meta)
}

fn read_coverage(path: &Path) -> Result<CoverageReport> {
    let mut coverage: CoverageReport = read_json(path)?;
    coverage.strip_verbatim();
    Ok(coverage)
}

/// Remove a record's tree and live journal. Returns the bytes freed, or `None`
/// when there was nothing to remove.
fn drop_tree_files(dir: &Path) -> Option<u64> {
    let mut freed = None;
    for name in [TREE_FILE, LIVE_FILE] {
        let path = dir.join(name);
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if fs::remove_file(&path).is_ok() {
            freed = Some(freed.unwrap_or(0u64).saturating_add(metadata.len()));
        }
    }
    freed
}

pub fn write_tree_file(path: &Path, tree: &Tree) -> Result<()> {
    write_tree_atomic(path, tree)
}

/// A tree's uncompressed payload, taken while its lock is held so the
/// compression and sync that follow run without it.
#[derive(Clone, Debug)]
pub struct EncodedTree(Vec<u8>);

impl EncodedTree {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Serialize a tree for [`write_encoded_tree_file`] and the store calls that
/// take an [`EncodedTree`]. This is the only part of a save that needs the
/// tree; it costs a fraction of the compression and sync.
pub fn encode_tree(tree: &Tree) -> Result<EncodedTree> {
    postcard::to_allocvec(tree)
        .map(EncodedTree)
        .map_err(|err| Error::Internal(format!("cannot encode scan tree: {err}")))
}

/// Write an [`EncodedTree`] in the same format as [`write_tree_file`].
pub fn write_encoded_tree_file(path: &Path, encoded: &EncodedTree) -> Result<()> {
    write_compressed_tree(path, |out| {
        out.write_all(&encoded.0)?;
        Ok(())
    })
}

pub fn read_tree_file(path: &Path) -> Result<Tree> {
    read_tree(path)
}

const TREE_HEADER_LEN: u64 = 24;

/// The most a tree's payload plausibly grows over its compressed file; a
/// header beyond this is corrupt rather than a very large scan.
const TREE_MAX_EXPANSION: u64 = 512;
/// Fixed file overhead dominates the ratio on small trees.
const TREE_MIN_LENGTH_LIMIT: u64 = 64 * 1024 * 1024;
/// Capacity reserved before reading; the rest grows from the decompressed
/// stream instead of trusting the header.
const TREE_INITIAL_CAPACITY: u64 = 1024 * 1024;

fn tree_length_limit(compressed_len: u64) -> u64 {
    compressed_len
        .saturating_mul(TREE_MAX_EXPANSION)
        .max(TREE_MIN_LENGTH_LIMIT)
}

struct CrcWriter<W: Write> {
    inner: W,
    hasher: crc32fast::Hasher,
}

impl<W: Write> Write for CrcWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.hasher.update(&buf[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

struct CountingWriter<W: Write> {
    inner: W,
    bytes: u64,
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.bytes = self.bytes.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn write_tree_atomic(path: &Path, tree: &Tree) -> Result<()> {
    write_compressed_tree(path, |out| {
        postcard::to_io(tree, out)
            .map_err(|err| Error::Internal(format!("cannot encode scan tree: {err}")))?;
        Ok(())
    })
}

/// Compression workers for a tree file. zstd's multithreaded mode writes the
/// same frame format, so readers do not change.
fn compression_workers() -> u32 {
    std::thread::available_parallelism()
        .map(|count| count.get().min(4) as u32)
        .unwrap_or(1)
}

/// Write a tree file whose uncompressed payload `encode` produces: header,
/// zstd stream, checksum, then `sync_all` before the rename.
fn write_compressed_tree(
    path: &Path,
    encode: impl FnOnce(&mut dyn Write) -> Result<()>,
) -> Result<()> {
    let tmp = temp_sibling(path);
    let result = (|| -> Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&[0; TREE_HEADER_LEN as usize])?;
        let writer = CrcWriter {
            inner: file,
            hasher: crc32fast::Hasher::new(),
        };
        let mut encoder = zstd::stream::write::Encoder::new(writer, 3)?;
        let workers = compression_workers();
        if workers > 1 {
            encoder.multithread(workers)?;
        }
        let buffered = std::io::BufWriter::with_capacity(256 * 1024, encoder);
        let mut counting = CountingWriter {
            inner: buffered,
            bytes: 0,
        };
        encode(&mut counting)?;
        let uncompressed_len = counting.bytes;
        let encoder = counting
            .inner
            .into_inner()
            .map_err(|err| Error::Io(err.into_error()))?;
        let mut writer = encoder.finish()?;
        let crc = writer.hasher.finalize();
        let file = &mut writer.inner;
        file.seek(SeekFrom::Start(0))?;
        let mut header = [0u8; TREE_HEADER_LEN as usize];
        header[..8].copy_from_slice(TREE_MAGIC);
        header[8..12].copy_from_slice(&TREE_FORMAT_VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&crc.to_le_bytes());
        header[16..24].copy_from_slice(&uncompressed_len.to_le_bytes());
        file.write_all(&header)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

struct CrcReader<R: Read> {
    inner: R,
    hasher: crc32fast::Hasher,
}

impl<R: Read> Read for CrcReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.hasher.update(&buf[..read]);
        Ok(read)
    }
}

/// Read a tree file, decompressing the stream as it is read so the compressed
/// bytes are never held in memory beside the payload.
fn read_tree(path: &Path) -> Result<Tree> {
    let mut file = fs::File::open(path)?;
    let mut header = [0u8; TREE_HEADER_LEN as usize];
    file.read_exact(&mut header)
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::UnexpectedEof => {
                Error::DataCorrupt("scan tree is truncated".into())
            }
            _ => Error::Io(err),
        })?;
    if &header[..8] != TREE_MAGIC {
        return Err(Error::DataCorrupt(
            "scan tree has a bad magic header".into(),
        ));
    }
    let version = u32::from_le_bytes(header[8..12].try_into().expect("slice length"));
    if version > TREE_FORMAT_VERSION {
        return Err(Error::UnsupportedFormat(format!(
            "scan tree format {version} is newer than supported ({TREE_FORMAT_VERSION})"
        )));
    }
    let crc = u32::from_le_bytes(header[12..16].try_into().expect("slice length"));
    let uncompressed_len = u64::from_le_bytes(header[16..24].try_into().expect("slice length"));
    if uncompressed_len > 8 * 1024 * 1024 * 1024 {
        return Err(Error::DataCorrupt("scan tree is unreasonably large".into()));
    }
    let compressed_len = file.metadata()?.len().saturating_sub(TREE_HEADER_LEN);
    if uncompressed_len > tree_length_limit(compressed_len) {
        return Err(Error::DataCorrupt(format!(
            "scan tree claims {uncompressed_len} bytes, beyond what its compressed size can hold"
        )));
    }
    let checked = CrcReader {
        inner: file,
        hasher: crc32fast::Hasher::new(),
    };
    let corrupt =
        |err: std::io::Error| Error::DataCorrupt(format!("cannot decompress scan tree: {err}"));
    let mut decoder = zstd::stream::read::Decoder::new(checked).map_err(corrupt)?;
    let mut decoded = Vec::with_capacity(uncompressed_len.min(TREE_INITIAL_CAPACITY) as usize);
    (&mut decoder)
        .take(uncompressed_len.saturating_add(1))
        .read_to_end(&mut decoded)
        .map_err(corrupt)?;
    let mut checked = decoder.finish().into_inner();
    std::io::copy(&mut checked, &mut std::io::sink())?;
    if checked.hasher.finalize() != crc {
        return Err(Error::DataCorrupt("scan tree checksum mismatch".into()));
    }
    if decoded.len() as u64 != uncompressed_len {
        return Err(Error::DataCorrupt("scan tree length mismatch".into()));
    }
    postcard::from_bytes(&decoded)
        .map_err(|err| Error::DataCorrupt(format!("cannot decode scan tree: {err}")))
}

/// A sibling of `path` that no other writer in this process uses, so
/// concurrent atomic writes never meet inside one temporary file. The process
/// id keeps separate processes apart and the sequence keeps writers inside
/// this one apart.
fn temp_sibling(path: &Path) -> PathBuf {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    path.with_extension(format!("{}.{sequence}.tmp", std::process::id()))
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let tmp = temp_sibling(path);
    let result = (|| -> Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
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
    Ok(OsBytes::from(bytes).into_path_buf())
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

    #[test]
    fn location_key_treats_roots_as_a_set() {
        assert_eq!(location_key(["/b", "/a/"]), location_key(["/a", "/b"]));
        assert_eq!(
            location_key(["/Users/me/Downloads//"]).as_deref(),
            Some("/Users/me/Downloads")
        );
        assert_eq!(location_key([r"C:\Data\"]).as_deref(), Some(r"C:\Data"));
        assert_ne!(location_key(["/a"]), location_key(["/a", "/b"]));
        assert_eq!(location_key(std::iter::empty()), None);
    }

    fn sample_tree(files: usize) -> Tree {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/data"), 0, 0, 0);
        for index in 0..files {
            tree.insert_entry(
                root,
                NewEntry {
                    name: format!("file-{index}.bin").into_bytes(),
                    kind: EntryKind::File,
                    flags: 0,
                    size: index as u64,
                    allocated: 4096,
                    mtime: 1,
                },
            )
            .unwrap();
        }
        tree
    }

    #[test]
    fn encoded_and_streamed_tree_files_round_trip() {
        let data = temp_root("tree-io");
        let tree = sample_tree(20_000);
        let streamed = data.join("streamed.bin");
        let encoded = data.join("encoded.bin");
        write_tree_file(&streamed, &tree).unwrap();
        write_encoded_tree_file(&encoded, &encode_tree(&tree).unwrap()).unwrap();
        for path in [&streamed, &encoded] {
            let loaded = read_tree_file(path).unwrap();
            assert_eq!(loaded.nodes.len(), tree.nodes.len());
            assert_eq!(loaded.names, tree.names);
            assert_eq!(loaded.total_allocated, tree.total_allocated);
        }

        let mut bytes = fs::read(&encoded).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        fs::write(&encoded, &bytes).unwrap();
        assert!(matches!(
            read_tree_file(&encoded),
            Err(Error::DataCorrupt(_))
        ));
        fs::write(&encoded, &bytes[..10]).unwrap();
        assert!(matches!(
            read_tree_file(&encoded),
            Err(Error::DataCorrupt(_))
        ));
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn a_tree_length_hint_beyond_the_compressed_size_is_refused() {
        let data = temp_root("tree-length");
        fs::create_dir_all(&data).unwrap();
        let path = data.join("tree.bin");
        write_tree_file(&path, &sample_tree(8)).unwrap();

        let mut bytes = fs::read(&path).unwrap();
        let claimed = 8u64 * 1024 * 1024 * 1024;
        bytes[16..24].copy_from_slice(&claimed.to_le_bytes());
        fs::write(&path, &bytes).unwrap();

        match read_tree_file(&path) {
            Err(Error::DataCorrupt(message)) => assert!(
                message.contains("compressed"),
                "a length beyond the compressed size must be refused as such: {message}"
            ),
            other => panic!("expected DataCorrupt, got {other:?}"),
        }
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn startup_housekeeping_drops_trees_and_applies_retention_in_one_pass() {
        let data = temp_root("housekeeping-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let mut ids = Vec::new();
        let mut roots = Vec::new();
        for name in ["hk-a", "hk-b", "hk-c"] {
            let (prepared, outcome, root) = prepared_fixture(name);
            let meta = store
                .save_scan(&prepared, &outcome, &crate::now_rfc3339())
                .unwrap();
            ids.push(meta.id);
            roots.push(root);
        }
        let kept = store
            .set_keep_tree(&ids[0], true, Some(&encode_tree(&sample_tree(3)).unwrap()))
            .unwrap();
        assert!(kept.pinned && kept.keep_tree);

        let report = store.startup_housekeeping(true, 2, 365).unwrap();
        assert_eq!(report.trees_dropped, 2);
        assert!(report.bytes_freed > 0);
        assert_eq!(report.expired, 1);
        assert!(store.has_tree(&ids[0]));
        let left = store.list().unwrap();
        assert_eq!(left.len(), 2);
        assert!(left.iter().any(|meta| meta.id == ids[0]));
        assert!(
            left.iter()
                .all(|meta| meta.id == ids[0] || !store.has_tree(&meta.id))
        );

        let _ = fs::remove_dir_all(data);
        for root in roots {
            let _ = fs::remove_dir_all(root);
        }
    }

    fn prepared_fixture(name: &str) -> (PreparedScan, ScanOutcome, PathBuf) {
        let root = temp_root(name);
        fs::write(root.join("a.txt"), b"hello").unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        (prepared, outcome, root)
    }

    #[test]
    fn loads_format_one_records_as_local() {
        let (prepared, outcome, root) = prepared_fixture("v1");
        let data = temp_root("v1-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_record(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let path = store.snapshot_dir(&meta.id).join(META_FILE);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["format"] = serde_json::json!(1);
        if let Some(object) = value.as_object_mut() {
            object.remove("origin");
        }
        fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        let loaded = store.load_meta(&meta.id).unwrap();
        assert_eq!(loaded.format, 1);
        assert_eq!(loaded.origin, crate::source::ScanOrigin::Local);
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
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
        assert!(Path::new(&catalog.files[0].path).ends_with("a.txt"));
        assert_eq!(
            catalog.types[0].file_type,
            crate::filetypes::FileType::Document
        );

        let live = LiveStateMeta {
            enabled: true,
            state: "watching".to_owned(),
            removed: 1,
            net_allocated: -34,
            updated_at: Some(crate::now_rfc3339()),
            ..LiveStateMeta::default()
        };
        store.persist_live_state(&meta.id, &live, None).unwrap();
        let updated = store.load_meta(&meta.id).unwrap();
        assert_eq!(updated.live.removed, 1);
        assert_eq!(updated.live.net_allocated, -34);
        assert!(updated.updated_at.is_some());
        assert!(!dir.join("tree.bin").exists());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn tree_snapshots_keep_the_tree_and_numbers_together() {
        let (prepared, outcome, root) = prepared_fixture("snapshot-update");
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let data = temp_root("snapshot-update-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_scan(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        assert!(store.has_tree(&meta.id));

        fs::remove_file(root.join("a.txt")).unwrap();
        let mut tree = prepared.tree.write().unwrap();
        let file = tree.find_by_path(&root.join("a.txt")).unwrap();
        tree.remove_subtree(file);
        let totals = SnapshotTotals {
            logical: tree.total_logical,
            allocated: tree.total_allocated,
            files: tree.total_files,
            dirs: tree.total_dirs,
        };
        store
            .persist_snapshot(&meta.id, &tree, totals.clone(), &meta.live)
            .unwrap();
        drop(tree);

        let loaded = store.load(&meta.id).unwrap();
        assert_eq!(loaded.meta.totals.files, totals.files);
        assert_eq!(loaded.tree.total_files, totals.files);
        assert!(
            !loaded
                .meta
                .catalog
                .as_ref()
                .unwrap()
                .files
                .iter()
                .any(|entry| entry.path.ends_with("a.txt"))
        );
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn live_state_leaves_the_measurement_alone() {
        let (prepared, outcome, root) = prepared_fixture("measurement");
        let data = temp_root("measurement-data");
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
        let live = LiveStateMeta {
            enabled: true,
            state: "watching".to_owned(),
            added: 1,
            net_allocated: 4096,
            updated_at: Some(crate::now_rfc3339()),
            ..LiveStateMeta::default()
        };
        store.persist_live_state(&meta.id, &live, None).unwrap();
        let updated = store.load_meta(&meta.id).unwrap();

        assert_eq!(updated.totals.allocated, meta.totals.allocated);
        assert_eq!(updated.totals.files, meta.totals.files);
        assert_eq!(types(&updated), types(&meta));
        assert_eq!(updated.catalog.as_ref().unwrap().files.len(), 1);
        assert_eq!(updated.live.added, 1);
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn a_cleanup_reads_as_a_change_between_two_scans() {
        let root = temp_root("cleanup-compare");
        fs::write(root.join("big.iso"), vec![9u8; 8192]).unwrap();
        fs::write(root.join("keep.txt"), b"keep").unwrap();
        let root = crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
        let big = root.join("big.iso");
        let data = temp_root("cleanup-compare-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();

        let first = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&first, |_| {}).unwrap();
        let base = store
            .save_record(&first, &outcome, &crate::now_rfc3339())
            .unwrap();

        // Trash the file: the scan's tree drops it and its record logs the
        // removal, while the measurement the scan made stays in place.
        fs::remove_file(&big).unwrap();
        let live = LiveStateMeta {
            enabled: true,
            state: "watching".to_owned(),
            removed: 1,
            net_allocated: -8192,
            updated_at: Some(crate::now_rfc3339()),
            ..LiveStateMeta::default()
        };
        {
            let mut tree = first.tree.write().unwrap();
            let id = tree.find_by_path(&big).unwrap();
            tree.remove_subtree(id);
            assert!(tree.ensure_consistent());
            store
                .persist_live_state(&base.id, &live, Some(&encode_tree(&tree).unwrap()))
                .unwrap();
        }

        let second = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&second, |_| {}).unwrap();
        let target = store
            .save_record(&second, &outcome, &crate::now_rfc3339())
            .unwrap();

        let comparison = crate::diff::compare_history(&store.load_meta(&base.id).unwrap(), &target);
        assert_eq!(comparison.file_delta, -1);
        assert_eq!(
            comparison.net_allocated,
            target.totals.allocated as i64 - base.totals.allocated as i64
        );
        assert!(comparison.net_allocated < 0);
        assert!(
            comparison
                .file_changes
                .iter()
                .any(|change| change.path.ends_with("big.iso"))
        );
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

    #[test]
    fn refuses_snapshot_ids_that_leave_the_store() {
        let data = temp_root("traversal-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let victim = data.join("victim");
        fs::create_dir_all(&victim).unwrap();
        fs::write(victim.join("keep.txt"), b"keep").unwrap();

        for id in ["../victim", "/abs", "..", "sub/dir"] {
            assert!(
                matches!(store.delete(id), Err(Error::InvalidPath(_))),
                "delete({id}) must be refused"
            );
            assert!(
                matches!(store.load(id), Err(Error::InvalidPath(_))),
                "load({id}) must be refused"
            );
        }
        assert!(victim.join("keep.txt").is_file());
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn retention_removes_the_record_directory_not_a_forged_meta_id() {
        let (prepared, outcome, root) = prepared_fixture("forged-id");
        let data = temp_root("forged-id-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_record(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let record = store.snapshot_dir(&meta.id);
        let victim = data.join("victim");
        fs::create_dir_all(&victim).unwrap();
        fs::write(victim.join("keep.txt"), b"keep").unwrap();

        let path = record.join(META_FILE);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["id"] = serde_json::json!("../victim");
        fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();

        assert_eq!(store.list().unwrap()[0].id, meta.id);
        assert_eq!(store.apply_retention(0, 365).unwrap(), 1);
        assert!(
            victim.join("keep.txt").is_file(),
            "a forged meta id must not remove anything outside the store"
        );
        assert!(!record.exists());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn preserves_pinned_keep_tree_and_drops_on_unpin() {
        let (prepared, outcome, root) = prepared_fixture("keep-tree");
        let data = temp_root("keep-tree-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_scan(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let _ = store.drop_saved_trees().unwrap();
        assert!(!store.has_tree(&meta.id));

        let tree = prepared.tree.read().unwrap();
        let kept = store
            .set_keep_tree(&meta.id, true, Some(&encode_tree(&tree).unwrap()))
            .unwrap();
        drop(tree);
        assert!(kept.pinned);
        assert!(kept.keep_tree);
        assert!(kept.tree_bytes.unwrap_or(0) > 0);
        assert!(store.has_tree(&meta.id));

        assert_eq!(store.drop_saved_trees().unwrap(), (0, 0));
        assert!(store.has_tree(&meta.id));

        let unpinned = store.set_pinned(&meta.id, false).unwrap();
        assert!(!unpinned.pinned);
        assert!(!unpinned.keep_tree);
        assert_eq!(unpinned.tree_bytes, None);
        assert!(!store.has_tree(&meta.id));

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn concurrent_meta_updates_keep_the_pin_and_live_state() {
        let (prepared, outcome, root) = prepared_fixture("meta-writers");
        let data = temp_root("meta-writers-data");
        let store = SnapshotStore::open(Some(data.clone())).unwrap();
        let meta = store
            .save_record(&prepared, &outcome, &crate::now_rfc3339())
            .unwrap();
        let id = meta.id.clone();
        let failures = std::sync::Mutex::new(Vec::new());
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let store = store.clone();
                let id = id.clone();
                let failures = &failures;
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    for round in 0..100u64 {
                        let result = if writer % 2 == 0 {
                            store.set_pinned(&id, true).map(|_| ())
                        } else {
                            let live = LiveStateMeta {
                                enabled: true,
                                state: format!("round-{round}"),
                                added: round,
                                updated_at: Some(crate::now_rfc3339()),
                                ..LiveStateMeta::default()
                            };
                            store.persist_live_state(&id, &live, None)
                        };
                        if let Err(err) = result {
                            failures.lock().unwrap().push(err.to_string());
                        }
                    }
                });
            }
        });
        let failures = failures.into_inner().unwrap();
        assert!(
            failures.is_empty(),
            "concurrent meta updates failed: {failures:?}"
        );
        let final_meta = store.load_meta(&id).unwrap();
        assert!(final_meta.pinned, "a pin was lost to a concurrent update");
        assert!(
            final_meta.live.enabled,
            "a live update was lost to a concurrent update"
        );
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn concurrent_atomic_json_writes_do_not_share_a_temp_file() {
        let data = temp_root("json-writers");
        let path = data.join("value.json");
        let failures = std::sync::Mutex::new(Vec::new());
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let path = &path;
                let failures = &failures;
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    for round in 0..40 {
                        let value = serde_json::json!({
                            "writer": writer,
                            "round": round,
                            "payload": "x".repeat(32 * 1024),
                        });
                        if let Err(err) = write_json_atomic(path, &value) {
                            failures.lock().unwrap().push(err.to_string());
                        }
                    }
                });
            }
        });
        let failures = failures.into_inner().unwrap();
        assert!(
            failures.is_empty(),
            "concurrent atomic writes failed: {failures:?}"
        );
        let text = fs::read_to_string(&path).unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("the renamed file holds one intact value");
        assert_eq!(value["payload"].as_str().unwrap().len(), 32 * 1024);
        let leftovers: Vec<String> = fs::read_dir(&data)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temporary files left behind: {leftovers:?}"
        );
        let _ = fs::remove_dir_all(data);
    }
}
