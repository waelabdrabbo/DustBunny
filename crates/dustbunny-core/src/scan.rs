//! Parallel directory scanning into a shared, live-mutable tree.

use crate::coverage::{
    CoverageBytes, CoverageCounts, CoverageIssue, CoverageReport, IssueKind, LiveCoverage,
    PlatformSpace, RootCoverage, ScanScope, VolumeSpaceDetails, compute_confidence, hidden_space,
    scope_completeness, volume_share,
};
use crate::paths::{OsBytes, path_key};
use crate::platform::{
    EntryKind, EntryMeta, FLAG_COW_CLONE, FLAG_ERROR, FLAG_EXCLUDED, FLAG_HARDLINK_DUP,
    FLAG_HIDDEN, FLAG_PLACEHOLDER, FLAG_SPECIAL, FLAG_SYMLINK, NLINK_UNKNOWN, crosses_device,
    device_id, file_physical_extent, mount_usage,
};
use crate::source::{RemoteSpec, ScanOrigin, SshSecret};
use crate::tree::{NewEntry, NodeId, Tree};
use crate::volumes::{
    VolumeInfo, VolumeSnapshot, containing_volume, is_volume_root, list_volumes, skips_mount,
    snapshot_volumes,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use crossbeam_channel::{Receiver, Sender, bounded};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanOptions {
    pub include_hidden: bool,
    pub cross_filesystems: bool,
    pub follow_symlinks: bool,
    #[serde(default)]
    pub privileged: bool,
    pub exclude_patterns: Vec<String>,
    pub exclude_app_data: bool,
    pub workers: usize,
    pub live_updates: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            include_hidden: true,
            cross_filesystems: false,
            follow_symlinks: false,
            privileged: false,
            exclude_patterns: Vec::new(),
            exclude_app_data: true,
            workers: default_workers(),
            live_updates: true,
        }
    }
}

pub fn default_workers() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get().clamp(2, 8))
        .unwrap_or(4)
}

#[derive(Clone, Debug)]
pub struct ScanRequest {
    pub roots: Vec<PathBuf>,
    pub options: ScanOptions,
}

impl ScanRequest {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self {
            roots,
            options: ScanOptions::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStatus {
    Scanning,
    Complete,
    Canceled,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanProgress {
    pub status: ScanStatus,
    pub dirs_visited: u64,
    pub dirs_denied: u64,
    pub dirs_errored: u64,
    pub files: u64,
    pub symlinks: u64,
    pub special: u64,
    pub hardlinks: u64,
    #[serde(default)]
    pub cow_clones: u64,
    #[serde(default)]
    pub cow_shared_bytes: u64,
    pub placeholders: u64,
    pub excluded_entries: u64,
    pub skipped_mounts: u64,
    pub errors: u64,
    pub current_path: String,
    pub elapsed_ms: u64,
    pub files_per_sec: f64,
    pub logical: u64,
    pub allocated: u64,
    pub total_files: u32,
    pub total_dirs: u32,
    /// Directories found but not listed yet.
    #[serde(default)]
    pub dirs_pending: u64,
    /// Bytes the source reports in use, when it can say; zero otherwise.
    #[serde(default)]
    pub expected_bytes: u64,
}

impl Default for ScanProgress {
    fn default() -> Self {
        Self {
            status: ScanStatus::Scanning,
            dirs_visited: 0,
            dirs_denied: 0,
            dirs_errored: 0,
            files: 0,
            symlinks: 0,
            special: 0,
            hardlinks: 0,
            cow_clones: 0,
            cow_shared_bytes: 0,
            placeholders: 0,
            excluded_entries: 0,
            skipped_mounts: 0,
            errors: 0,
            current_path: String::new(),
            elapsed_ms: 0,
            files_per_sec: 0.0,
            logical: 0,
            allocated: 0,
            total_files: 0,
            total_dirs: 0,
            dirs_pending: 0,
            expected_bytes: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PreparedRoot {
    pub node_id: NodeId,
    pub path: PathBuf,
    pub volume_id: Option<String>,
    pub is_volume_root: bool,
    pub device: u64,
}

#[derive(Clone, Debug)]
pub struct PreparedScan {
    pub id: Uuid,
    pub roots: Vec<PreparedRoot>,
    pub options: ScanOptions,
    pub tree: Arc<RwLock<Tree>>,
    pub progress: Arc<Mutex<ScanProgress>>,
    pub cancel: Arc<AtomicBool>,
    pub volumes: Vec<VolumeInfo>,
    pub mounts: Arc<HashSet<Vec<u8>>>,
    pub scope: ScanScope,
    pub started_at: OffsetDateTime,
    pub origin: ScanOrigin,
    pub remote: Option<RemoteSpec>,
}

impl PreparedScan {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_canceled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    pub fn take_ssh_secret(&self) -> Option<SshSecret> {
        match &self.remote {
            Some(RemoteSpec::Ssh(ssh)) => ssh.take_secret(),
            _ => None,
        }
    }

    pub fn progress_snapshot(&self) -> ScanProgress {
        self.progress
            .lock()
            .map(|progress| progress.clone())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanOutcome {
    pub scan_id: String,
    pub status: ScanStatus,
    pub progress: ScanProgress,
    pub coverage: CoverageReport,
    pub duration_ms: u64,
}

#[derive(Clone, Debug)]
struct WorkerEntry {
    name: Vec<u8>,
    kind: EntryKind,
    flags: u16,
    size: u64,
    allocated: u64,
    mtime: i64,
    device: u64,
    identity: Option<(u64, u64)>,
    nlink: u64,
    shared: Option<SharedBlocks>,
    child_path: Option<PathBuf>,
    child_device: u64,
    child_may_contain_app_data: bool,
    child_may_contain_mount: bool,
}

#[derive(Clone, Debug)]
struct WorkerIssue {
    path: PathBuf,
    kind: IssueKind,
    message: Option<String>,
    is_dir_denied: bool,
}

#[derive(Debug)]
struct WorkerResult {
    parent_id: NodeId,
    entries: Vec<WorkerEntry>,
    issues: Vec<WorkerIssue>,
    read_error: bool,
    excluded_entries: u64,
    mount_aliases: u64,
    current_path: String,
    panicked: bool,
}

#[derive(Clone, Debug)]
struct Job {
    node_id: NodeId,
    path: PathBuf,
    device: u64,
    may_contain_app_data: bool,
    may_contain_mount: bool,
}

fn dir_may_contain_app_data(dir_key: &[u8], app_key: Option<&[u8]>) -> bool {
    app_key.is_some_and(|app| {
        crate::paths::key_is_under(dir_key, app) || crate::paths::key_is_under(app, dir_key)
    })
}

fn dir_may_contain_mount(dir_key: &[u8], mounts: &HashSet<Vec<u8>>) -> bool {
    mounts
        .iter()
        .any(|mount| mount.len() > dir_key.len() && crate::paths::key_is_under(mount, dir_key))
}

const COW_MIN_ALLOCATED_BYTES: u64 = 4096;

/// What identifies a copy-on-write clone's storage on one device: the clone ID
/// the listing reports, or the first physical extent when a probe found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SharedBlocks {
    CloneId(u64),
    Extent { offset: u64, length: u64 },
}

struct LinkedEntry {
    index: usize,
    identity: (u64, u64),
    allocated: u64,
    linked: bool,
}

struct ScanAccumulator {
    progress: ScanProgress,
    /// Every file that may have several links. A first entry whose link count
    /// the listing left out waits here with its allocation, and joins the
    /// tree's link groups once another entry of the file turns up.
    linked_files: HashMap<(u64, u64), Option<(NodeId, u64)>>,
    cow_extents_seen: HashSet<(u64, SharedBlocks)>,
    issues: Vec<CoverageIssue>,
    issue_count: u64,
    mount_aliases: u64,
    skipped_mounts: Vec<PathBuf>,
    started: Instant,
    last_emit: Instant,
}

impl ScanAccumulator {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            progress: ScanProgress::default(),
            linked_files: HashMap::new(),
            cow_extents_seen: HashSet::new(),
            issues: Vec::new(),
            issue_count: 0,
            mount_aliases: 0,
            skipped_mounts: Vec::new(),
            started: now,
            last_emit: now - Duration::from_secs(1),
        }
    }

    fn add_issue(&mut self, issue: CoverageIssue) {
        self.issue_count += 1;
        if self.issues.len() < 500 {
            self.issues.push(issue);
        }
    }
}

/// Validate and prepare a scan. This is cheap enough to call before spawning a
/// worker thread and gives the UI an immediate tree/roots to display.
pub fn prepare_scan(request: ScanRequest) -> crate::Result<PreparedScan> {
    let volumes = list_volumes();
    let mut mount_set: HashSet<Vec<u8>> = volumes
        .iter()
        .map(|volume| path_key(Path::new(&volume.mount)))
        .collect();
    mount_set.extend(crate::volumes::mount_points());
    prepare_scan_with_volumes(request, volumes, mount_set)
}

#[cfg(test)]
fn prepare_scan_with_mounts(
    request: ScanRequest,
    mount_set: HashSet<Vec<u8>>,
) -> crate::Result<PreparedScan> {
    prepare_scan_with_volumes(request, list_volumes(), mount_set)
}

fn prepare_scan_with_volumes(
    request: ScanRequest,
    volumes: Vec<VolumeInfo>,
    mount_set: HashSet<Vec<u8>>,
) -> crate::Result<PreparedScan> {
    if request.roots.is_empty() {
        return Err(crate::Error::InvalidPath("no scan root selected".into()));
    }
    let mut canonical = Vec::new();
    for root in &request.roots {
        let path = crate::paths::canonicalize(root).map_err(|err| {
            crate::Error::Io(std::io::Error::new(
                err.kind(),
                format!("cannot open scan root {}: {err}", root.display()),
            ))
        })?;
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_dir() {
            return Err(crate::Error::InvalidPath(format!(
                "{} is not a directory",
                path.display()
            )));
        }
        canonical.push(path);
    }
    canonical.sort_by_key(|path| (path.components().count(), path.clone()));
    canonical.dedup();
    let mut roots: Vec<PathBuf> = Vec::new();
    for path in canonical {
        if roots.iter().any(|existing| path.starts_with(existing)) {
            continue;
        }
        roots.push(path);
    }

    let mut options = request.options;
    options.workers = options.workers.clamp(1, 32);
    let mounts = Arc::new(mount_set);
    let mut tree = Tree::new();
    let mut prepared_roots = Vec::new();
    let mut root_coverages = Vec::new();
    let mut volume_snapshots = Vec::new();
    let mut seen_volumes = HashSet::new();

    for path in roots {
        let metadata = fs::symlink_metadata(&path)?;
        let volume = containing_volume(&path, &volumes).cloned();
        let whole_volume = volume
            .as_ref()
            .is_some_and(|volume| is_volume_root(&path, volume));
        if let Some(volume) = &volume
            && seen_volumes.insert(volume.id.clone())
        {
            volume_snapshots.push(VolumeSnapshot {
                volume_id: volume.id.clone(),
                name: volume.name.clone(),
                mount: volume.mount.clone(),
                file_system: volume.file_system.clone(),
                total_bytes: volume.total_bytes,
                available_bytes: volume.available_bytes,
                used_bytes: volume.used_bytes,
            });
        }
        let node_id = tree.add_scan_root(
            &path,
            0,
            0,
            metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0),
        );
        prepared_roots.push(PreparedRoot {
            node_id,
            path: path.clone(),
            volume_id: volume.as_ref().map(|v| v.id.clone()),
            is_volume_root: whole_volume,
            device: device_id(&metadata),
        });
        root_coverages.push(RootCoverage {
            display_path: path.display().to_string(),
            path_b64: BASE64.encode(OsBytes::from_path(&path).0),
            volume_id: volume.as_ref().map(|v| v.id.clone()),
            is_volume_root: whole_volume,
            source: crate::source::RootSource::Local,
            read_only: false,
            read_only_mount: crate::volumes::is_read_only_mount(&path),
        });
    }

    let scope = ScanScope {
        roots: root_coverages,
        exclude_patterns: options.exclude_patterns.clone(),
        include_hidden: options.include_hidden,
        cross_filesystems: options.cross_filesystems,
        follow_symlinks: options.follow_symlinks,
    };

    let root_count = prepared_roots.len() as u32;
    let progress = Arc::new(Mutex::new(ScanProgress {
        total_dirs: root_count,
        ..ScanProgress::default()
    }));
    let tree = Arc::new(RwLock::new(tree));
    let prepared = PreparedScan {
        id: Uuid::now_v7(),
        roots: prepared_roots,
        options,
        tree,
        progress,
        cancel: Arc::new(AtomicBool::new(false)),
        volumes,
        mounts,
        scope,
        started_at: OffsetDateTime::now_utc(),
        origin: ScanOrigin::Local,
        remote: None,
    };
    Ok(prepared)
}

/// Build a prepared scan for one remote root. The caller must have resolved
/// the remote path and supplied a matching origin.
pub fn prepare_remote_scan(
    origin: ScanOrigin,
    remote: RemoteSpec,
    options: ScanOptions,
) -> crate::Result<PreparedScan> {
    crate::remote::prepare(origin, remote, options)
}

pub fn run_scan<F>(
    prepared: &PreparedScan,
    #[allow(unused_mut)] mut on_progress: F,
) -> crate::Result<ScanOutcome>
where
    F: FnMut(&ScanProgress),
{
    if prepared.remote.is_some() {
        return crate::remote::run(prepared, on_progress);
    }
    #[cfg(windows)]
    if let Some(outcome) = scan_file_table(prepared, &mut on_progress)? {
        return Ok(outcome);
    }
    run_scan_inner(prepared, on_progress, read_directory)
}

/// The listing a worker runs for one job. A plain function pointer so tests can
/// supply a failing listing without a runtime hook.
type ListDir = fn(&Job, &WorkerContext, &mut DirListing, &mut Vec<u8>);

fn run_scan_inner<F>(
    prepared: &PreparedScan,
    mut on_progress: F,
    list: ListDir,
) -> crate::Result<ScanOutcome>
where
    F: FnMut(&ScanProgress),
{
    let mut accumulator = ScanAccumulator::new();
    let root_paths: Vec<PathBuf> = prepared
        .roots
        .iter()
        .map(|root| root.path.clone())
        .collect();
    let globs = Arc::new(exclude_globset(
        &root_paths,
        &prepared.options.exclude_patterns,
    )?);
    let app_data = if prepared.options.exclude_app_data {
        Some(crate::default_data_dir())
    } else {
        None
    };

    let workers = prepared.options.workers.clamp(1, 32);
    // Workers outrun the coordinator on a warm cache; a bounded pipeline turns
    // that into backpressure instead of queueing whole directories in memory.
    let capacity = workers * 4;
    let (job_tx, job_rx): (Sender<Job>, Receiver<Job>) = bounded(capacity);
    let (result_tx, result_rx): (Sender<WorkerResult>, Receiver<WorkerResult>) = bounded(capacity);

    let mut visited_dirs: HashSet<DirIdentity> = HashSet::new();
    if prepared.options.follow_symlinks {
        for root in &prepared.roots {
            if let Ok(meta) = fs::metadata(&root.path)
                && let Some(id) = dir_identity(&root.path, Some(&meta))
            {
                visited_dirs.insert(id);
            }
        }
    }
    let worker_context = WorkerContext {
        cancel: Arc::clone(&prepared.cancel),
        globs: Arc::clone(&globs),
        mounts: Arc::clone(&prepared.mounts),
        app_key: app_data.as_ref().map(|path| path_key(path)),
        include_hidden: prepared.options.include_hidden,
        cross_filesystems: prepared.options.cross_filesystems,
        follow_symlinks: prepared.options.follow_symlinks,
        visited_dirs: Arc::new(Mutex::new(visited_dirs)),
    };

    let mut worker_handles = Vec::with_capacity(workers);
    for index in 0..workers {
        let job_rx = job_rx.clone();
        let result_tx = result_tx.clone();
        let context = worker_context.clone();
        let handle = thread::Builder::new()
            .name(format!("dustbunny-scan-{index}"))
            .spawn(move || {
                scan_worker(job_rx, result_tx, context, list);
            })
            .map_err(crate::Error::Io)?;
        worker_handles.push(handle);
    }

    let mut pending: u64 = prepared.roots.len() as u64;
    // Every directory whose listing the scan still awaits: queued in the
    // backlog, waiting in the worker channel, or being read right now. A
    // canceled scan leaves each of them unlisted, so it cannot tell them apart
    // from an empty folder.
    let mut pending_dirs: HashSet<NodeId> =
        prepared.roots.iter().map(|root| root.node_id).collect();
    let mut backlog: VecDeque<Job> = prepared
        .roots
        .iter()
        .map(|root| {
            let root_key = path_key(&root.path);
            Job {
                node_id: root.node_id,
                path: root.path.clone(),
                device: root.device,
                may_contain_app_data: dir_may_contain_app_data(
                    &root_key,
                    worker_context.app_key.as_deref(),
                ),
                may_contain_mount: dir_may_contain_mount(&root_key, &worker_context.mounts),
            }
        })
        .collect();

    let mut canceled = false;
    let mut failed = false;
    while pending > 0 {
        accumulator.progress.dirs_pending = pending;
        if prepared.is_canceled() {
            canceled = true;
            break;
        }
        flush_jobs(&job_tx, &mut backlog)?;
        let result = match result_rx.recv_timeout(Duration::from_millis(150)) {
            Ok(result) => result,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                // A worker that died without answering leaves its directory
                // pending forever; with every worker gone no answer can arrive.
                if !prepared.is_canceled()
                    && worker_handles.iter().all(|handle| handle.is_finished())
                {
                    failed = true;
                    break;
                }
                let progress = current_progress(prepared, &accumulator);
                {
                    if let Ok(mut slot) = prepared.progress.lock() {
                        *slot = progress.clone();
                    }
                }
                on_progress(&progress);
                continue;
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                failed = pending > 0;
                break;
            }
        };
        pending = pending.saturating_sub(1);
        failed |= result.panicked;
        if prepared.is_canceled() {
            canceled = true;
            break;
        }
        pending_dirs.remove(&result.parent_id);

        accumulator.progress.excluded_entries += result.excluded_entries;
        accumulator.mount_aliases += result.mount_aliases;
        for issue in &result.issues {
            if issue.kind == IssueKind::MountSkipped {
                accumulator.progress.skipped_mounts += 1;
                accumulator.skipped_mounts.push(issue.path.clone());
            } else {
                accumulator.progress.errors += 1;
            }
            if accumulator.issues.len() < 500 {
                accumulator.add_issue(CoverageIssue {
                    path_b64: BASE64.encode(OsBytes::from_path(&issue.path).0),
                    display_path: issue.path.display().to_string(),
                    kind: issue.kind,
                    message: issue.message.clone(),
                });
            } else {
                accumulator.issue_count += 1;
            }
        }
        if result.read_error {
            let denied = result
                .issues
                .iter()
                .any(|issue| issue.is_dir_denied && issue.kind == IssueKind::PermissionDenied);
            if denied {
                accumulator.progress.dirs_denied += 1;
            } else {
                accumulator.progress.dirs_errored += 1;
            }
        } else {
            accumulator.progress.dirs_visited += 1;
        }

        let withheld =
            result.excluded_entries > 0 || result.mount_aliases > 0 || !result.issues.is_empty();
        if result.read_error || withheld || !result.entries.is_empty() {
            let mut batch: Vec<NewEntry> = Vec::with_capacity(result.entries.len());
            let mut dir_jobs: Vec<(usize, PathBuf, u64, bool, bool)> = Vec::new();
            let mut hardlink_entries: Vec<LinkedEntry> = Vec::new();
            for entry in result.entries {
                let real_allocated = entry.allocated;
                let mut allocated = real_allocated;
                let mut flags = entry.flags;
                // A followed symlink resolves to the very inode of its target,
                // so both copies share one identity just as hardlinks do.
                let may_be_linked = entry.nlink > 1 || entry.nlink == NLINK_UNKNOWN;
                let shared_identity = may_be_linked
                    || (worker_context.follow_symlinks && entry.kind == EntryKind::File);
                if entry.kind != EntryKind::Directory
                    && shared_identity
                    && let Some(identity) = entry.identity
                {
                    let seen = accumulator.linked_files.contains_key(&identity);
                    if !seen {
                        accumulator.linked_files.insert(identity, None);
                    }
                    if may_be_linked {
                        hardlink_entries.push(LinkedEntry {
                            index: batch.len(),
                            identity,
                            allocated: real_allocated,
                            linked: seen || entry.nlink > 1,
                        });
                    }
                    if seen {
                        allocated = 0;
                        if may_be_linked {
                            flags |= FLAG_HARDLINK_DUP;
                            accumulator.progress.hardlinks += 1;
                        }
                    }
                }
                if (flags & FLAG_HARDLINK_DUP == 0)
                    && let Some(shared) = entry.shared
                    && !accumulator.cow_extents_seen.insert((entry.device, shared))
                {
                    allocated = 0;
                    flags |= FLAG_COW_CLONE;
                    accumulator.progress.cow_clones += 1;
                    accumulator.progress.cow_shared_bytes = accumulator
                        .progress
                        .cow_shared_bytes
                        .saturating_add(real_allocated);
                }

                match entry.kind {
                    EntryKind::Directory => {
                        if let Some(child_path) = entry.child_path {
                            dir_jobs.push((
                                batch.len(),
                                child_path,
                                entry.child_device,
                                entry.child_may_contain_app_data,
                                entry.child_may_contain_mount,
                            ));
                        }
                    }
                    EntryKind::File => {
                        accumulator.progress.files += 1;
                        if flags & FLAG_PLACEHOLDER != 0 {
                            accumulator.progress.placeholders += 1;
                        }
                    }
                    EntryKind::Symlink => accumulator.progress.symlinks += 1,
                    EntryKind::Other => accumulator.progress.special += 1,
                }

                batch.push(NewEntry {
                    name: entry.name,
                    kind: entry.kind,
                    flags,
                    size: entry.size,
                    allocated,
                    mtime: entry.mtime,
                });
            }

            let mut tree = prepared
                .tree
                .write()
                .map_err(|_| crate::Error::internal("scan tree lock poisoned"))?;
            if result.read_error {
                tree.set_denied(result.parent_id);
            }
            if withheld {
                tree.mark_flag(result.parent_id, FLAG_EXCLUDED);
            }
            let inserted_ids = if batch.is_empty() {
                Vec::new()
            } else {
                tree.insert_entries_batch(result.parent_id, batch)
            };
            for entry in hardlink_entries {
                let Some(&new_id) = inserted_ids.get(entry.index) else {
                    continue;
                };
                if !entry.linked {
                    accumulator
                        .linked_files
                        .insert(entry.identity, Some((new_id, entry.allocated)));
                    continue;
                }
                let first = accumulator
                    .linked_files
                    .get_mut(&entry.identity)
                    .and_then(Option::take);
                tree.register_hardlink(entry.identity, new_id, entry.allocated);
                if let Some((first_id, allocated)) = first {
                    tree.register_hardlink(entry.identity, first_id, allocated);
                }
            }
            accumulator.progress.total_files = tree.total_files;
            accumulator.progress.total_dirs = tree.total_dirs;
            accumulator.progress.logical = tree.total_logical;
            accumulator.progress.allocated = tree.total_allocated;
            drop(tree);

            for (idx, child_path, child_device, may_app, may_mount) in dir_jobs {
                if let Some(&new_id) = inserted_ids.get(idx) {
                    pending += 1;
                    pending_dirs.insert(new_id);
                    backlog.push_back(Job {
                        node_id: new_id,
                        path: child_path,
                        device: child_device,
                        may_contain_app_data: may_app,
                        may_contain_mount: may_mount,
                    });
                }
            }
        }
        accumulator.progress.current_path = result.current_path;
        flush_jobs(&job_tx, &mut backlog)?;

        let now = Instant::now();
        if now.duration_since(accumulator.last_emit) >= Duration::from_millis(250) {
            let progress = current_progress(prepared, &accumulator);
            if let Ok(mut slot) = prepared.progress.lock() {
                *slot = progress.clone();
            }
            on_progress(&progress);
            accumulator.last_emit = now;
        }
    }
    accumulator.progress.dirs_pending = 0;

    drop(job_tx);
    drop(result_tx);
    drop(result_rx);
    for handle in worker_handles {
        let _ = handle.join();
    }

    if canceled || failed {
        let mut tree = prepared
            .tree
            .write()
            .map_err(|_| crate::Error::internal("scan tree lock poisoned"))?;
        for node_id in &pending_dirs {
            tree.mark_partial_up(*node_id);
        }
    }

    let status = if canceled {
        ScanStatus::Canceled
    } else if failed {
        ScanStatus::Failed
    } else {
        ScanStatus::Complete
    };
    finish_scan(prepared, accumulator, status, on_progress)
}

/// Whether a scan covers one whole drive of a kind whose file table can stand
/// in for walking it.
pub fn covers_a_file_table(prepared: &PreparedScan) -> bool {
    let [root] = prepared.roots.as_slice() else {
        return false;
    };
    cfg!(windows)
        && root.is_volume_root
        && !prepared.is_remote()
        && !prepared.options.follow_symlinks
        && containing_volume(&root.path, &prepared.volumes)
            .is_some_and(|volume| Path::new(&volume.mount) == root.path && has_file_table(volume))
}

/// Whether administrator rights open a table listing every file of a volume.
pub fn has_file_table(volume: &VolumeInfo) -> bool {
    cfg!(windows)
        && !volume.network
        && volume.file_system.eq_ignore_ascii_case("ntfs")
        && crate::dir_win::drive_letter(Path::new(&volume.mount)).is_some()
}

/// Scan a whole NTFS drive from its file table, which takes administrator
/// rights. `None` leaves the scan to the walk.
#[cfg(windows)]
fn scan_file_table(
    prepared: &PreparedScan,
    on_progress: &mut dyn FnMut(&ScanProgress),
) -> crate::Result<Option<ScanOutcome>> {
    if !covers_a_file_table(prepared) {
        return Ok(None);
    }
    let root = &prepared.roots[0];
    let mut accumulator = ScanAccumulator::new();
    let Some((records, serial)) =
        crate::dir_win::read_volume_mft(&root.path, &|| prepared.is_canceled())
    else {
        return Ok(None);
    };

    let globs = exclude_globset(
        std::slice::from_ref(&root.path),
        &prepared.options.exclude_patterns,
    )?;
    let app_key = prepared
        .options
        .exclude_app_data
        .then(|| path_key(&crate::default_data_dir()));
    let lock = || crate::Error::internal("scan tree lock poisoned");
    let mut tree = prepared.tree.read().map_err(|_| lock())?.clone();
    let stats = crate::dir_win::populate_tree_from_mft(
        &mut tree,
        (root.node_id, &root.path),
        &records,
        serial,
        prepared.options.include_hidden,
        &table_exclusions(&globs, app_key.as_deref()),
    );
    if prepared.is_canceled() {
        return Ok(None);
    }

    let progress = &mut accumulator.progress;
    progress.dirs_visited = stats.dirs + 1;
    progress.files = stats.files;
    progress.symlinks = stats.symlinks;
    progress.hardlinks = stats.hardlinks;
    progress.placeholders = stats.placeholders;
    progress.excluded_entries = stats.excluded_entries;
    progress.total_files = tree.total_files;
    progress.total_dirs = tree.total_dirs;
    progress.logical = tree.total_logical;
    progress.allocated = tree.total_allocated;
    *prepared.tree.write().map_err(|_| lock())? = tree;
    finish_scan(prepared, accumulator, ScanStatus::Complete, on_progress).map(Some)
}

/// The walk's path exclusions, in the form filling a tree from the file table
/// asks for them.
#[cfg(any(windows, test))]
fn table_exclusions<'a>(
    globs: &'a GlobSet,
    app_key: Option<&'a [u8]>,
) -> impl Fn(&Path, Option<&[u8]>) -> bool + 'a {
    move |folder, name| match name {
        None => !globs.is_empty() || dir_may_contain_app_data(&path_key(folder), app_key),
        Some(name) => path_excluded(globs, app_key, &mut Candidate::new(folder, name.to_vec())),
    }
}

/// Settle a scan's status and work out its coverage from the filled tree.
fn finish_scan(
    prepared: &PreparedScan,
    mut accumulator: ScanAccumulator,
    status: ScanStatus,
    mut on_progress: impl FnMut(&ScanProgress),
) -> crate::Result<ScanOutcome> {
    let canceled = status == ScanStatus::Canceled;
    let duration_ms = accumulator.started.elapsed().as_millis() as u64;
    accumulator.progress.status = status;
    accumulator.progress.elapsed_ms = duration_ms;
    accumulator.progress.current_path.clear();
    if let Ok(mut slot) = prepared.progress.lock() {
        *slot = accumulator.progress.clone();
    }
    let tree = prepared
        .tree
        .read()
        .map_err(|_| crate::Error::internal("scan tree lock poisoned"))?;
    let tree_allocated = tree.total_allocated;
    let tree_logical = tree.total_logical;
    let mut root_allocations: Vec<(usize, u64)> = Vec::new();
    for (index, root) in prepared.roots.iter().enumerate() {
        let allocated = tree
            .nodes
            .get(root.node_id as usize)
            .map(|node| node.allocated)
            .unwrap_or(0);
        root_allocations.push((index, allocated));
    }
    drop(tree);

    let mut volume_coverage_numerators: Vec<(String, u64)> = Vec::new();
    for (index, allocated) in root_allocations {
        if let Some(root) = prepared.roots.get(index)
            && root.is_volume_root
            && let Some(volume_id) = root.volume_id.clone()
        {
            if let Some(entry) = volume_coverage_numerators
                .iter_mut()
                .find(|(id, _)| *id == volume_id)
            {
                entry.1 = entry.1.saturating_add(allocated);
            } else {
                volume_coverage_numerators.push((volume_id, allocated));
            }
        }
    }
    let refreshed_volumes: std::collections::HashMap<Vec<u8>, VolumeInfo> = list_volumes()
        .into_iter()
        .map(|volume| (path_key(Path::new(&volume.mount)), volume))
        .collect();
    let mut scanned_sum = 0u64;
    let mut used_sum = 0u64;
    let mut counted_volume = false;
    for (volume_id, allocated) in &volume_coverage_numerators {
        if let Some(volume) = prepared
            .volumes
            .iter()
            .find(|volume| &volume.id == volume_id)
        {
            counted_volume = true;
            let volume_used = refreshed_volumes
                .get(&path_key(Path::new(&volume.mount)))
                .map(|refreshed| refreshed.used_bytes)
                .unwrap_or(volume.used_bytes);
            scanned_sum = scanned_sum.saturating_add(*allocated);
            used_sum = used_sum.saturating_add(volume_used);
        }
    }
    let volume_coverage = if counted_volume {
        volume_share(scanned_sum, used_sum)
    } else {
        None
    };
    let completeness = scope_completeness(
        accumulator.progress.dirs_visited,
        accumulator.progress.dirs_denied,
        accumulator.progress.dirs_errored,
    );
    let confidence = compute_confidence(
        completeness,
        status != ScanStatus::Complete,
        accumulator.progress.dirs_visited,
    );

    let pool_totals: HashSet<u64> = prepared.volumes.iter().map(|v| v.total_bytes).collect();
    let mut hidden_mounts: Vec<(String, String, u64)> = Vec::new();
    let mut seen_mounts = HashSet::new();
    for path in &accumulator.skipped_mounts {
        if !seen_mounts.insert(path_key(path)) {
            continue;
        }
        if let Some(usage) = mount_usage(path)
            && pool_totals.contains(&usage.total_bytes)
            && usage.used_bytes > 0
        {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            hidden_mounts.push((name, path.display().to_string(), usage.used_bytes));
        }
    }
    let space = if prepared.is_remote() {
        VolumeSpaceDetails::default()
    } else {
        probe_volume_space(&prepared.roots)
    };
    let reserve_mounts: Vec<std::path::PathBuf> = prepared
        .roots
        .iter()
        .filter(|root| root.is_volume_root)
        .map(|root| root.path.clone())
        .collect();
    let platform = PlatformSpace {
        snapshots_bytes: space.snapshots_bytes,
        purgeable_bytes: space.purgeable_bytes,
        reserve_bytes: if prepared.is_remote() {
            None
        } else {
            crate::storage_hidden::system_reserve_bytes(&reserve_mounts)
        },
    };
    let hidden = hidden_space(used_sum, tree_allocated, &hidden_mounts, &platform);

    let mut volumes = snapshot_volumes(&prepared.volumes);
    for volume in &mut volumes {
        if let Some(refreshed) = refreshed_volumes.get(&path_key(Path::new(&volume.mount))) {
            volume.total_bytes = refreshed.total_bytes;
            volume.available_bytes = refreshed.available_bytes;
            volume.used_bytes = refreshed.used_bytes;
        }
    }

    let coverage = CoverageReport {
        format: crate::SNAPSHOT_FORMAT_VERSION,
        scope: prepared.scope.clone(),
        volumes,
        counts: CoverageCounts {
            dirs_visited: accumulator.progress.dirs_visited,
            dirs_denied: accumulator.progress.dirs_denied,
            dirs_errored: accumulator.progress.dirs_errored,
            files: accumulator.progress.files,
            symlinks: accumulator.progress.symlinks,
            special: accumulator.progress.special,
            hardlinks: accumulator.progress.hardlinks,
            cow_clones: accumulator.progress.cow_clones,
            cow_shared_bytes: accumulator.progress.cow_shared_bytes,
            placeholders: accumulator.progress.placeholders,
            excluded_entries: accumulator.progress.excluded_entries,
            skipped_mounts: accumulator.progress.skipped_mounts,
            mount_aliases: accumulator.mount_aliases,
            errors: accumulator.progress.errors,
        },
        bytes: CoverageBytes {
            logical: tree_logical,
            allocated: tree_allocated,
        },
        scope_completeness: completeness,
        volume_coverage,
        volume_used_bytes: used_sum,
        hidden,
        space,
        confidence,
        issues: accumulator.issues,
        issue_count: accumulator.issue_count,
        duration_ms,
        finished_at: crate::now_rfc3339(),
        canceled,
        live: LiveCoverage::default(),
    };
    accumulator.progress.elapsed_ms = duration_ms;
    accumulator.progress.files_per_sec = if duration_ms > 0 {
        accumulator.progress.files as f64 / (duration_ms as f64 / 1000.0)
    } else {
        0.0
    };
    if let Ok(mut slot) = prepared.progress.lock() {
        *slot = accumulator.progress.clone();
    }
    on_progress(&accumulator.progress);

    Ok(ScanOutcome {
        scan_id: prepared.id.to_string(),
        status,
        progress: accumulator.progress,
        coverage,
        duration_ms,
    })
}

/// Probe every scanned volume root at once; folder scans stay untouched.
pub(crate) fn probe_volume_space(roots: &[PreparedRoot]) -> VolumeSpaceDetails {
    let mounts: Vec<String> = roots
        .iter()
        .filter(|root| root.is_volume_root)
        .map(|root| root.path.display().to_string())
        .collect();
    if mounts.is_empty() {
        return VolumeSpaceDetails::default();
    }
    let probed: Vec<VolumeSpaceDetails> = thread::scope(|scope| {
        let handles: Vec<_> = mounts
            .iter()
            .map(|mount| scope.spawn(move || crate::storage_hidden::volume_space_details(mount)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    merge_space_details(probed)
}

fn merge_space_details(details: Vec<VolumeSpaceDetails>) -> VolumeSpaceDetails {
    let mut snapshots: Vec<crate::coverage::LocalSnapshotInfo> = Vec::new();
    let mut snapshots_bytes = 0u64;
    let mut purgeable_bytes = 0u64;
    let mut has_snapshots_bytes = false;
    let mut has_purgeable_bytes = false;
    for detail in details {
        if let Some(bytes) = detail.snapshots_bytes {
            snapshots_bytes = snapshots_bytes.saturating_add(bytes);
            has_snapshots_bytes = true;
        }
        if let Some(bytes) = detail.purgeable_bytes {
            purgeable_bytes = purgeable_bytes.saturating_add(bytes);
            has_purgeable_bytes = true;
        }
        snapshots.extend(detail.snapshots);
    }
    VolumeSpaceDetails {
        purgeable_bytes: has_purgeable_bytes.then_some(purgeable_bytes),
        snapshots_bytes: has_snapshots_bytes.then_some(snapshots_bytes),
        snapshots,
    }
}

fn current_progress(prepared: &PreparedScan, accumulator: &ScanAccumulator) -> ScanProgress {
    let mut progress = accumulator.progress.clone();
    progress.elapsed_ms = accumulator.started.elapsed().as_millis() as u64;
    if progress.elapsed_ms > 0 {
        progress.files_per_sec = progress.files as f64 / (progress.elapsed_ms as f64 / 1000.0);
    }
    if let Ok(tree) = prepared.tree.read() {
        progress.total_files = tree.total_files;
        progress.total_dirs = tree.total_dirs;
        progress.logical = tree.total_logical;
        progress.allocated = tree.total_allocated;
    }
    progress
}

#[cfg(unix)]
type DirIdentity = (u64, u64);

#[cfg(not(unix))]
type DirIdentity = Vec<u8>;

fn dir_identity(path: &Path, metadata: Option<&fs::Metadata>) -> Option<DirIdentity> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Some(meta) = metadata {
            return Some((meta.dev(), meta.ino()));
        }
        let meta = fs::metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        let canonical = fs::canonicalize(path).ok()?;
        Some(path_key(&canonical))
    }
}

#[derive(Clone)]
struct WorkerContext {
    cancel: Arc<AtomicBool>,
    globs: Arc<GlobSet>,
    mounts: Arc<HashSet<Vec<u8>>>,
    app_key: Option<Vec<u8>>,
    include_hidden: bool,
    cross_filesystems: bool,
    follow_symlinks: bool,
    visited_dirs: Arc<Mutex<HashSet<DirIdentity>>>,
}

/// Hand queued directories to the workers without blocking the coordinator:
/// a full job channel is backpressure, not a reason to wait while results are
/// also waiting to be read.
fn flush_jobs(tx: &Sender<Job>, backlog: &mut VecDeque<Job>) -> Result<(), crate::Error> {
    while let Some(job) = backlog.pop_front() {
        match tx.try_send(job) {
            Ok(()) => {}
            Err(crossbeam_channel::TrySendError::Full(job)) => {
                backlog.push_front(job);
                break;
            }
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => {
                return Err(crate::Error::internal("scan workers stopped early"));
            }
        }
    }
    Ok(())
}

fn scan_worker(
    job_rx: Receiver<Job>,
    result_tx: Sender<WorkerResult>,
    context: WorkerContext,
    list: ListDir,
) {
    let mut buffer = Vec::new();
    while let Ok(job) = job_rx.recv() {
        if context.cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut listing = DirListing::default();
        // A listing that panics must still answer its job: the coordinator
        // counts results, so silence would strand the directory forever.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            list(&job, &context, &mut listing, &mut buffer);
        }))
        .is_err();
        if panicked {
            buffer.clear();
            listing.read_error = true;
            listing.issues.push(WorkerIssue {
                path: job.path.clone(),
                kind: IssueKind::IoError,
                message: Some("the scan worker failed while reading this folder".to_owned()),
                is_dir_denied: false,
            });
        }
        let current_path = job.path.display().to_string();
        if result_tx
            .send(WorkerResult {
                parent_id: job.node_id,
                entries: listing.entries,
                issues: listing.issues,
                read_error: listing.read_error,
                excluded_entries: listing.excluded_entries,
                mount_aliases: listing.mount_aliases,
                current_path,
                panicked,
            })
            .is_err()
        {
            break;
        }
    }
}

#[derive(Default)]
struct DirListing {
    entries: Vec<WorkerEntry>,
    issues: Vec<WorkerIssue>,
    read_error: bool,
    excluded_entries: u64,
    mount_aliases: u64,
}

impl DirListing {
    fn directory_failed(&mut self, path: &Path, err: &std::io::Error) {
        self.read_error = true;
        self.issues.push(WorkerIssue {
            path: path.to_path_buf(),
            kind: classify_io_error(err),
            message: Some(err.to_string()),
            is_dir_denied: err.kind() == std::io::ErrorKind::PermissionDenied,
        });
    }

    fn listing_failed(&mut self, path: &Path, err: &std::io::Error) {
        self.read_error = true;
        self.issues.push(WorkerIssue {
            path: path.to_path_buf(),
            kind: classify_io_error(err),
            message: Some(err.to_string()),
            is_dir_denied: false,
        });
    }

    fn entry_failed(&mut self, path: PathBuf, err: &std::io::Error) {
        self.issues.push(WorkerIssue {
            path,
            kind: classify_io_error(err),
            message: Some(err.to_string()),
            is_dir_denied: false,
        });
    }
}

/// One entry on its way into a listing: its path and comparison key are built
/// only when a filter or a directory needs them.
struct Candidate<'a> {
    parent: &'a Path,
    name: Vec<u8>,
    path: Option<PathBuf>,
    key: Option<Vec<u8>>,
}

impl<'a> Candidate<'a> {
    fn new(parent: &'a Path, name: Vec<u8>) -> Self {
        Self {
            parent,
            name,
            path: None,
            key: None,
        }
    }

    fn path(&mut self) -> &PathBuf {
        use os_str_bytes::OsStrBytes;
        let (parent, name) = (self.parent, &self.name);
        self.path.get_or_insert_with(|| {
            parent.join(std::ffi::OsStr::assert_from_raw_bytes(name.as_slice()))
        })
    }

    fn key(&mut self) -> &Vec<u8> {
        if self.key.is_none() {
            let key = path_key(self.path());
            self.key = Some(key);
        }
        self.key.as_ref().expect("key was just set")
    }

    fn take_path(&mut self) -> PathBuf {
        self.path();
        self.path.take().expect("path was just set")
    }
}

fn read_directory(
    job: &Job,
    context: &WorkerContext,
    listing: &mut DirListing,
    buffer: &mut Vec<u8>,
) {
    #[cfg(target_os = "macos")]
    if !job.may_contain_mount
        && !context.follow_symlinks
        && read_directory_bulk(job, context, listing, buffer)
    {
        return;
    }
    #[cfg(windows)]
    if read_directory_win_bulk(job, context, listing, buffer) {
        return;
    }
    let _ = buffer;
    read_directory_std(job, context, listing);
}

#[cfg(windows)]
fn read_directory_win_bulk(
    job: &Job,
    context: &WorkerContext,
    listing: &mut DirListing,
    buffer: &mut Vec<u8>,
) -> bool {
    let result = crate::dir_win::read_dir_win_bulk(&job.path, buffer, |name, meta| {
        if context.cancel.load(Ordering::Relaxed) {
            return false;
        }
        let mut candidate = Candidate::new(&job.path, name);
        if excluded(job, context, listing, &mut candidate) {
            return true;
        }
        admit(job, context, listing, candidate, meta);
        true
    });
    match result {
        Ok(()) => true,
        Err(err) => {
            if err.kind() == std::io::ErrorKind::PermissionDenied
                || err.kind() == std::io::ErrorKind::NotFound
            {
                listing.directory_failed(&job.path, &err);
                true
            } else {
                false
            }
        }
    }
}

/// Returns `false` when the filesystem cannot list in bulk and nothing was
/// recorded, so the caller lists the directory the portable way.
#[cfg(target_os = "macos")]
fn read_directory_bulk(
    job: &Job,
    context: &WorkerContext,
    listing: &mut DirListing,
    buffer: &mut Vec<u8>,
) -> bool {
    use crate::dir_bulk::{BulkError, BulkItem, read_dir_bulk};

    let result = read_dir_bulk(&job.path, buffer, |item| {
        if context.cancel.load(Ordering::Relaxed) {
            return false;
        }
        match item {
            BulkItem::Entry {
                name,
                meta,
                mount_point,
            } => {
                let mut candidate = Candidate::new(&job.path, name);
                if excluded(job, context, listing, &mut candidate) {
                    return true;
                }
                let meta = if mount_point {
                    match fs::symlink_metadata(candidate.path()) {
                        Ok(metadata) => EntryMeta::from_metadata(&candidate.name, &metadata),
                        Err(err) => {
                            listing.entry_failed(candidate.take_path(), &err);
                            return true;
                        }
                    }
                } else {
                    meta
                };
                admit(job, context, listing, candidate, meta);
            }
            BulkItem::Failed { name, error } => {
                let mut candidate = Candidate::new(&job.path, name);
                if !excluded(job, context, listing, &mut candidate) {
                    listing.entry_failed(candidate.take_path(), &error);
                }
            }
        }
        true
    });
    match result {
        Ok(()) => true,
        Err(BulkError::Unsupported) => false,
        Err(BulkError::Open(err)) => {
            listing.directory_failed(&job.path, &err);
            true
        }
        Err(BulkError::Read(err)) => {
            listing.listing_failed(&job.path, &err);
            true
        }
    }
}

fn read_directory_std(job: &Job, context: &WorkerContext, listing: &mut DirListing) {
    use os_str_bytes::OsStringBytes;

    // The portable pass reads the whole directory again; entries a fast pass
    // left behind would be listed twice.
    *listing = DirListing::default();
    let reader = match fs::read_dir(&job.path) {
        Ok(reader) => reader,
        Err(err) => {
            listing.directory_failed(&job.path, &err);
            return;
        }
    };
    for entry in reader {
        if context.cancel.load(Ordering::Relaxed) {
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                listing.listing_failed(&job.path, &err);
                continue;
            }
        };
        let mut candidate = Candidate::new(&job.path, entry.file_name().into_raw_vec());
        if excluded(job, context, listing, &mut candidate) {
            continue;
        }
        match entry.metadata() {
            Ok(metadata) => {
                #[cfg(windows)]
                let meta = {
                    let path = candidate.path().clone();
                    EntryMeta::from_metadata_at(&candidate.name, &path, &metadata)
                };
                #[cfg(not(windows))]
                let meta = EntryMeta::from_metadata(&candidate.name, &metadata);
                admit(job, context, listing, candidate, meta);
            }
            Err(err) => listing.entry_failed(candidate.take_path(), &err),
        }
    }
}

/// Hidden, app-data, and glob exclusions, which only need the entry's name.
fn excluded(
    job: &Job,
    context: &WorkerContext,
    listing: &mut DirListing,
    candidate: &mut Candidate<'_>,
) -> bool {
    if !context.include_hidden && candidate.name.starts_with(b".") {
        listing.excluded_entries += 1;
        return true;
    }
    let app_key = context
        .app_key
        .as_deref()
        .filter(|_| job.may_contain_app_data);
    if path_excluded(&context.globs, app_key, candidate) {
        listing.excluded_entries += 1;
        return true;
    }
    false
}

fn path_excluded(globs: &GlobSet, app_key: Option<&[u8]>, candidate: &mut Candidate<'_>) -> bool {
    app_key.is_some_and(|app| crate::paths::key_is_under(candidate.key(), app))
        || (!globs.is_empty() && globs.is_match(candidate.path()))
}

fn admit(
    job: &Job,
    context: &WorkerContext,
    listing: &mut DirListing,
    mut candidate: Candidate<'_>,
    meta: EntryMeta,
) {
    if !context.include_hidden && (meta.flags & FLAG_HIDDEN != 0) {
        listing.excluded_entries += 1;
        return;
    }
    let mut kind = meta.kind;
    let mut flags = meta.flags;
    let mut allocated = meta.allocated;
    let mut size = meta.size;
    let mut mtime = meta.mtime;
    let mut identity = meta.identity.map(|id| (id.device, id.inode));
    let mut nlink = meta.nlink;
    let mut child_path = None;
    let mut child_device = 0;
    let mut child_may_contain_app_data = false;
    let mut child_may_contain_mount = false;
    match kind {
        EntryKind::Directory => {
            let device_changed = crosses_device(job.device, meta.device);
            let is_mount = job.may_contain_mount && context.mounts.contains(candidate.key());
            if skips_mount(is_mount, device_changed, context.cross_filesystems) {
                if is_mount && !device_changed {
                    listing.mount_aliases += 1;
                } else {
                    listing.issues.push(WorkerIssue {
                        path: candidate.take_path(),
                        kind: IssueKind::MountSkipped,
                        message: Some("different filesystem, skipped by scan policy".to_owned()),
                        is_dir_denied: false,
                    });
                }
                return;
            }
            if context.follow_symlinks
                && let Some(id) = dir_identity(candidate.path(), None)
                && !context
                    .visited_dirs
                    .lock()
                    .map(|mut visited| visited.insert(id))
                    .unwrap_or(true)
            {
                return;
            }
            if job.may_contain_app_data {
                child_may_contain_app_data =
                    dir_may_contain_app_data(candidate.key(), context.app_key.as_deref());
            }
            if job.may_contain_mount {
                child_may_contain_mount = dir_may_contain_mount(candidate.key(), &context.mounts);
            }
            child_path = Some(candidate.take_path());
            child_device = meta.device;
            allocated = 0;
            size = 0;
        }
        EntryKind::Symlink => {
            flags |= FLAG_SYMLINK;
            allocated = 0;
            if context.follow_symlinks
                && let Ok(target_fs) = fs::metadata(candidate.path())
            {
                let target = EntryMeta::from_metadata(&candidate.name, &target_fs);
                match target.kind {
                    EntryKind::Directory => {
                        let target_dir_id = dir_identity(candidate.path(), Some(&target_fs));
                        let unseen = match target_dir_id {
                            Some(id) => context
                                .visited_dirs
                                .lock()
                                .map(|mut visited| visited.insert(id))
                                .unwrap_or(false),
                            None => false,
                        };
                        if unseen {
                            let device_changed = crosses_device(job.device, target.device);
                            let is_mount =
                                job.may_contain_mount && context.mounts.contains(candidate.key());
                            if !skips_mount(is_mount, device_changed, context.cross_filesystems) {
                                kind = EntryKind::Directory;
                                if job.may_contain_app_data {
                                    child_may_contain_app_data = dir_may_contain_app_data(
                                        candidate.key(),
                                        context.app_key.as_deref(),
                                    );
                                }
                                if job.may_contain_mount {
                                    child_may_contain_mount =
                                        dir_may_contain_mount(candidate.key(), &context.mounts);
                                }
                                child_path = Some(candidate.take_path());
                                child_device = target.device;
                                size = 0;
                                allocated = 0;
                                mtime = target.mtime;
                                identity = target.identity.map(|id| (id.device, id.inode));
                                nlink = target.nlink;
                            }
                        }
                    }
                    EntryKind::File => {
                        kind = EntryKind::File;
                        flags |= target.flags;
                        size = target.size;
                        allocated = if target.placeholder {
                            flags |= FLAG_PLACEHOLDER;
                            0
                        } else {
                            target.allocated
                        };
                        mtime = target.mtime;
                        identity = target.identity.map(|id| (id.device, id.inode));
                        nlink = target.nlink;
                    }
                    EntryKind::Symlink | EntryKind::Other => {}
                }
            }
        }
        EntryKind::Other => {
            flags |= FLAG_SPECIAL;
            allocated = 0;
        }
        EntryKind::File => {
            if meta.placeholder {
                flags |= FLAG_PLACEHOLDER;
                allocated = 0;
            }
        }
    }
    if flags & FLAG_ERROR != 0 {
        size = 0;
        allocated = 0;
    }
    let shared = if kind == EntryKind::File
        && meta.device != 0
        && allocated >= COW_MIN_ALLOCATED_BYTES
        && flags & FLAG_PLACEHOLDER == 0
    {
        match (meta.may_share_blocks, meta.clone_id) {
            (Some(true), Some(clone_id)) => Some(SharedBlocks::CloneId(clone_id)),
            (Some(true), None) => probe_extent(candidate.path(), size),
            (None, _) if PROBE_WITHOUT_SHARING_HINT => probe_extent(candidate.path(), size),
            _ => None,
        }
    } else {
        None
    };
    listing.entries.push(WorkerEntry {
        name: candidate.name,
        kind,
        flags,
        size,
        allocated,
        mtime,
        device: meta.device,
        identity,
        nlink,
        shared,
        child_path,
        child_device,
        child_may_contain_app_data,
        child_may_contain_mount,
    });
}

/// Whether a file the listing says nothing about may still be a reflink. Linux
/// listings never report sharing, so reflink filesystems are only found by
/// probing; on macOS only APFS shares blocks and its bulk listing reports it.
const PROBE_WITHOUT_SHARING_HINT: bool = cfg!(target_os = "linux");

fn probe_extent(path: &Path, size: u64) -> Option<SharedBlocks> {
    file_physical_extent(path, size).map(|extent| SharedBlocks::Extent {
        offset: extent.physical_offset,
        length: extent.length,
    })
}

fn classify_io_error(err: &std::io::Error) -> IssueKind {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::PermissionDenied => IssueKind::PermissionDenied,
        ErrorKind::NotFound => IssueKind::Other,
        _ => IssueKind::IoError,
    }
}

pub fn default_excludes_for_paths(roots: &[PathBuf]) -> Vec<String> {
    #[cfg_attr(target_os = "windows", allow(unused_mut))]
    let mut excludes = Vec::new();
    #[cfg(not(target_os = "windows"))]
    {
        if roots.iter().any(|root| root == Path::new("/")) {
            excludes.extend(
                [
                    "/proc/**",
                    "/sys/**",
                    "/dev/**",
                    "/run/**",
                    "/private/var/vm/**",
                ]
                .into_iter()
                .map(str::to_owned),
            );
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = roots;
    }
    excludes
}

/// The exclusions a scan of `roots` applies: the platform defaults plus the
/// user's patterns, each expanded the way the settings describe them (a bare
/// name matches that entry at any depth).
pub fn exclude_globset(roots: &[PathBuf], patterns: &[String]) -> crate::Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in default_excludes_for_paths(roots) {
        if let Ok(glob) = Glob::new(&pattern) {
            builder.add(glob);
        }
    }
    add_exclude_patterns(&mut builder, patterns)?;
    builder
        .build()
        .map_err(|err| crate::Error::InvalidPath(format!("invalid excludes: {err}")))
}

fn is_windows_drive_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

pub(crate) fn expand_exclude_pattern(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let normalized = if cfg!(windows) || is_windows_drive_path(trimmed) {
        trimmed.replace('\\', "/")
    } else {
        trimmed.to_string()
    };
    let has_sep = normalized.contains('/');
    let has_glob = normalized.contains(['*', '?', '[', '{']);
    if !has_sep {
        return vec![format!("**/{normalized}"), format!("**/{normalized}/**")];
    }
    if has_glob {
        return vec![normalized];
    }
    let clean = normalized.trim_end_matches('/');
    if clean.is_empty() {
        return vec!["/".to_string()];
    }
    if clean.starts_with('/') || is_windows_drive_path(clean) {
        vec![clean.to_string(), format!("{clean}/**")]
    } else {
        vec![format!("**/{clean}"), format!("**/{clean}/**")]
    }
}

pub(crate) fn add_exclude_patterns(
    builder: &mut GlobSetBuilder,
    patterns: &[String],
) -> crate::Result<()> {
    for raw in patterns {
        for expanded in expand_exclude_pattern(raw) {
            let glob = Glob::new(&expanded).map_err(|err| {
                crate::Error::InvalidPath(format!("invalid exclude pattern {raw:?}: {err}"))
            })?;
            builder.add(glob);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::coverage::Confidence;
    use std::io::Write;

    fn temp_root(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "dustbunny-scan-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[cfg(windows)]
    #[test]
    fn windows_bulk_listing_matches_the_portable_listing() {
        let root = temp_root("win-bulk-parity");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.txt"), b"hello").unwrap();
        fs::write(root.join("big.bin"), vec![1u8; 200_000]).unwrap();
        fs::write(root.join("\u{645}\u{644}\u{641}.txt"), b"name").unwrap();
        fs::hard_link(root.join("a.txt"), root.join("a-link.txt")).unwrap();
        for index in 0..1500 {
            fs::write(
                root.join(format!("a-long-enough-name-{index:05}.dat")),
                b"x",
            )
            .unwrap();
        }
        let context = WorkerContext {
            cancel: Arc::new(AtomicBool::new(false)),
            globs: Arc::new(GlobSetBuilder::new().build().unwrap()),
            mounts: Arc::new(HashSet::new()),
            app_key: None,
            include_hidden: true,
            cross_filesystems: false,
            follow_symlinks: false,
            visited_dirs: Arc::new(Mutex::new(HashSet::new())),
        };
        let job = Job {
            node_id: 0,
            device: 0,
            path: root.clone(),
            may_contain_app_data: false,
            may_contain_mount: false,
        };
        let entries = |listing: DirListing| {
            let mut entries: Vec<_> = listing
                .entries
                .into_iter()
                .map(|entry| {
                    (
                        entry.name,
                        entry.kind,
                        entry.flags,
                        entry.size,
                        entry.allocated,
                        entry.mtime,
                        entry.identity,
                        entry.child_path,
                    )
                })
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            entries
        };
        let mut bulk = DirListing::default();
        assert!(read_directory_win_bulk(
            &job,
            &context,
            &mut bulk,
            &mut Vec::new()
        ));
        assert!(
            bulk.entries
                .iter()
                .filter(|entry| entry.kind == EntryKind::File && entry.size > 0)
                .all(|entry| entry.nlink == crate::platform::NLINK_UNKNOWN)
        );
        let mut portable = DirListing::default();
        read_directory_std(&job, &context, &mut portable);

        assert_eq!(entries(bulk), entries(portable));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_share_reports_link_counts_instead_of_trusting_file_ids() {
        let root = temp_root("share-ids");
        fs::write(root.join("a.bin"), vec![1u8; 9000]).unwrap();
        let local = root.display().to_string();
        let share = PathBuf::from(format!(r"\\localhost\{}", local.replacen(':', "$", 1)));
        // Only an administrator account reaches the drive's own share.
        if fs::read_dir(&share).is_ok() {
            let mut links = Vec::new();
            crate::dir_win::read_dir_win_bulk(&share, &mut Vec::new(), |_, meta| {
                links.push(meta.nlink);
                true
            })
            .unwrap();
            assert_eq!(links, [1]);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_local_ntfs_drive_has_a_file_table_to_read() {
        let volume = |mount: &str, file_system: &str, network| VolumeInfo {
            id: mount.to_owned(),
            name: String::new(),
            mount: mount.to_owned(),
            file_system: file_system.to_owned(),
            total_bytes: 0,
            available_bytes: 0,
            used_bytes: 0,
            removable: false,
            network,
            read_only: false,
            kind: String::new(),
            is_home: false,
            disk_id: String::new(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        };
        assert_eq!(
            has_file_table(&volume("C:\\", "NTFS", false)),
            cfg!(windows)
        );
        assert!(!has_file_table(&volume("Z:\\", "NTFS", true)));
        assert!(!has_file_table(&volume("E:\\", "exFAT", false)));
        assert!(!has_file_table(&volume("C:\\mounted\\disk", "NTFS", false)));
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_mounted_at_a_folder_has_no_reachable_file_table() {
        let root = temp_root("mounted");
        let mut prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        prepared.roots[0].is_volume_root = true;

        assert!(!covers_a_file_table(&prepared));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_file_table_leaves_out_what_the_walk_leaves_out() {
        use crate::dir_win::{MftFileName, MftRecord, populate_tree_from_mft};
        use os_str_bytes::OsStrBytes;

        let root = temp_root("table-exclusions");
        fs::create_dir(root.join("app")).unwrap();
        fs::write(root.join("app").join("own.bin"), b"x").unwrap();
        fs::write(root.join("keep.txt"), b"x").unwrap();
        fs::write(root.join("skip.log"), b"x").unwrap();
        let globs = exclude_globset(std::slice::from_ref(&root), &["*.log".to_owned()]).unwrap();
        let app_key = path_key(&root.join("app"));
        let record = |number, parent_record, is_dir, name: &str| MftRecord {
            record_number: number,
            is_dir,
            names: vec![MftFileName {
                parent_record,
                namespace: 1,
                name: name.as_bytes().to_vec(),
            }],
            ..MftRecord::default()
        };
        let records = [
            record(30, 5, true, "app"),
            record(31, 30, false, "own.bin"),
            record(32, 5, false, "keep.txt"),
            record(33, 5, false, "skip.log"),
        ];
        let mut tree = Tree::new();
        let root_id = tree.root_id;
        let stats = populate_tree_from_mft(
            &mut tree,
            (root_id, &root),
            &records,
            1,
            true,
            &table_exclusions(&globs, Some(&app_key)),
        );
        let table: Vec<Vec<u8>> = tree
            .children(root_id)
            .iter()
            .map(|&id| tree.name_bytes(id).to_vec())
            .collect();

        let context = WorkerContext {
            cancel: Arc::new(AtomicBool::new(false)),
            globs: Arc::new(globs.clone()),
            mounts: Arc::new(HashSet::new()),
            app_key: Some(app_key.clone()),
            include_hidden: true,
            cross_filesystems: false,
            follow_symlinks: false,
            visited_dirs: Arc::new(Mutex::new(HashSet::new())),
        };
        let job = Job {
            node_id: 0,
            device: device_id(&fs::symlink_metadata(&root).unwrap()),
            path: root.clone(),
            may_contain_app_data: true,
            may_contain_mount: false,
        };
        let mut walked = DirListing::default();
        read_directory_std(&job, &context, &mut walked);
        let walk: Vec<Vec<u8>> = walked.entries.into_iter().map(|entry| entry.name).collect();

        assert_eq!(table, [std::ffi::OsStr::new("keep.txt").to_raw_bytes()]);
        assert_eq!(table, walk);
        assert_eq!(stats.excluded_entries, walked.excluded_entries);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hard_links_in_different_folders_are_billed_once_and_survive_a_removal() {
        let root = temp_root("links-across");
        for name in ["one", "two", "three"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        fs::write(root.join("one/file.bin"), vec![1u8; 200_000]).unwrap();
        fs::hard_link(root.join("one/file.bin"), root.join("two/file.bin")).unwrap();
        fs::hard_link(root.join("one/file.bin"), root.join("three/file.bin")).unwrap();
        fs::write(root.join("one/other.bin"), vec![1u8; 200_000]).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();

        let outcome = run_scan(&prepared, |_| {}).unwrap();

        assert_eq!(outcome.progress.hardlinks, 2);
        let mut tree = prepared.tree.write().unwrap();
        let billed = tree.total_allocated;
        let single = tree.nodes[tree
            .find_by_path(&prepared.roots[0].path.join("one").join("other.bin"))
            .unwrap() as usize]
            .allocated;
        assert_eq!(billed, single * 2);
        let first = ["one", "two", "three"]
            .iter()
            .filter_map(|name| {
                tree.find_by_path(&prepared.roots[0].path.join(name).join("file.bin"))
            })
            .find(|&id| tree.nodes[id as usize].flags & FLAG_HARDLINK_DUP == 0)
            .unwrap();
        tree.remove_subtree(first);
        assert_eq!(tree.total_allocated, billed);
        drop(tree);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn bulk_listing_matches_the_portable_listing() {
        use std::os::unix::fs::PermissionsExt;

        let root = temp_root("bulk-parity");
        fs::create_dir_all(root.join("sub/deeper")).unwrap();
        fs::write(root.join("a.txt"), b"hello").unwrap();
        fs::write(root.join("big.bin"), vec![1u8; 200_000]).unwrap();
        fs::write(root.join(".hidden"), b"x").unwrap();
        fs::write(root.join("skip.log"), b"skip").unwrap();
        fs::hard_link(root.join("a.txt"), root.join("a-link.txt")).unwrap();
        std::os::unix::fs::symlink("a.txt", root.join("sym")).unwrap();
        fs::create_dir(root.join("locked")).unwrap();
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();

        let mut globs = GlobSetBuilder::new();
        globs.add(Glob::new("**/*.log").unwrap());
        let listing = |include_hidden: bool, path: PathBuf, bulk: bool| {
            let context = WorkerContext {
                cancel: Arc::new(AtomicBool::new(false)),
                globs: Arc::new(globs.build().unwrap()),
                mounts: Arc::new(HashSet::new()),
                app_key: None,
                include_hidden,
                cross_filesystems: false,
                follow_symlinks: false,
                visited_dirs: Arc::new(Mutex::new(HashSet::new())),
            };
            let job = Job {
                node_id: 0,
                device: device_id(&fs::symlink_metadata(&root).unwrap()),
                path,
                may_contain_app_data: false,
                may_contain_mount: false,
            };
            let mut out = DirListing::default();
            if bulk {
                assert!(read_directory_bulk(
                    &job,
                    &context,
                    &mut out,
                    &mut Vec::new()
                ));
            } else {
                read_directory_std(&job, &context, &mut out);
            }
            let mut entries: Vec<_> = out
                .entries
                .iter()
                .map(|entry| {
                    (
                        entry.name.clone(),
                        entry.kind,
                        entry.flags,
                        entry.size,
                        entry.allocated,
                        entry.mtime,
                        entry.identity,
                        entry.nlink,
                        entry.child_path.clone(),
                        entry.child_device,
                    )
                })
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            let issues: Vec<_> = out
                .issues
                .iter()
                .map(|issue| (issue.path.clone(), issue.kind, issue.is_dir_denied))
                .collect();
            (entries, issues, out.read_error, out.excluded_entries)
        };

        for include_hidden in [true, false] {
            for dir in [root.clone(), root.join("sub"), root.join("locked")] {
                let bulk = listing(include_hidden, dir.clone(), true);
                let portable = listing(include_hidden, dir, false);
                assert_eq!(bulk, portable);
            }
        }
        let (entries, _, _, excluded) = listing(false, root.clone(), true);
        assert_eq!(excluded, 2);
        assert_eq!(entries.len(), 6);
        let (_, issues, read_error, _) = listing(true, root.join("locked"), true);
        assert!(read_error);
        assert_eq!(issues[0].1, IssueKind::PermissionDenied);
        assert!(issues[0].2);

        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scans_nested_files() {
        let root = temp_root("nested");
        let docs = root.join("docs");
        fs::create_dir_all(&docs).unwrap();
        let mut file = fs::File::create(docs.join("a.txt")).unwrap();
        file.write_all(b"hello").unwrap();
        drop(file);
        fs::write(root.join("top.bin"), vec![0u8; 2048]).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert!(outcome.progress.files >= 2);
        assert!(outcome.progress.dirs_visited >= 2);
        assert_eq!(outcome.coverage.scope_completeness, 1.0);
        assert!(outcome.progress.logical >= 2053);
        let tree = prepared.tree.read().unwrap();
        assert!(tree.ensure_consistent());
        assert!(!tree.scan_roots().is_empty());
        drop(tree);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn scans_a_wide_tree_without_stalling() {
        let root = temp_root("wide");
        for dir in 0..120 {
            let path = root.join(format!("dir-{dir:03}"));
            fs::create_dir_all(&path).unwrap();
            for file in 0..4 {
                fs::write(path.join(format!("file-{file}.txt")), b"row").unwrap();
            }
        }
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert_eq!(outcome.progress.files, 480);
        assert!(outcome.progress.dirs_visited >= 121);
        assert_eq!(outcome.progress.dirs_pending, 0);
        let tree = prepared.tree.read().unwrap();
        assert!(tree.ensure_consistent());
        drop(tree);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn reports_permission_denied() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("denied");
        let hidden = root.join("private");
        fs::create_dir_all(&hidden).unwrap();
        fs::write(hidden.join("secret.txt"), b"x").unwrap();
        let mut permissions = fs::metadata(&hidden).unwrap().permissions();
        permissions.set_mode(0o000);
        fs::set_permissions(&hidden, permissions).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert!(outcome.progress.dirs_denied >= 1);
        assert!(outcome.coverage.scope_completeness < 1.0);
        assert!(outcome.coverage.confidence != Confidence::High);
        let mut permissions = fs::metadata(&hidden).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&hidden, permissions).unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn deduplicates_nested_roots() {
        let root = temp_root("overlap");
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone(), child.clone()])).unwrap();
        assert_eq!(prepared.roots.len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn skips_mount_aliases_of_the_walked_device() {
        let root = crate::paths::strip_verbatim(&fs::canonicalize(temp_root("alias")).unwrap());
        let mirror = root.join("mirror");
        fs::create_dir_all(&mirror).unwrap();
        fs::write(mirror.join("payload.bin"), vec![0u8; 8192]).unwrap();
        fs::write(root.join("own.bin"), vec![0u8; 4096]).unwrap();
        let mut mounts = HashSet::new();
        mounts.insert(path_key(&mirror));
        let prepared =
            prepare_scan_with_mounts(ScanRequest::new(vec![root.clone()]), mounts).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.coverage.counts.mount_aliases, 1);
        assert_eq!(outcome.coverage.counts.skipped_mounts, 0);
        assert!(outcome.progress.allocated < 16 * 1024);
        assert_eq!(outcome.progress.files, 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn walk_knows_every_mount_including_hidden_system_volumes() {
        let root = temp_root("mount-set");
        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        for mount in crate::volumes::mount_points() {
            assert!(
                prepared.mounts.contains(&mount),
                "{} missing from the walk's mount set",
                String::from_utf8_lossy(&mount)
            );
        }
        #[cfg(target_os = "macos")]
        if Path::new("/System/Volumes/Data").is_dir() {
            assert!(
                prepared
                    .mounts
                    .contains(&path_key(Path::new("/System/Volumes/Data")))
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn follow_symlinks_traverses_target_and_breaks_cycles() {
        use std::os::unix::fs::symlink;
        let root = temp_root("follow-symlinks");
        let external = temp_root("follow-symlinks-target");
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("linked.bin"), vec![1u8; 4096]).unwrap();
        symlink(&external, root.join("ext-link")).unwrap();
        symlink(&root, external.join("back-to-root")).unwrap();

        let mut req = ScanRequest::new(vec![root.clone()]);
        req.options.follow_symlinks = true;
        let prepared = prepare_scan(req).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert_eq!(outcome.progress.files, 1);
        assert!(outcome.progress.logical >= 4096 && outcome.progress.logical < 8192);
        assert!(outcome.progress.allocated >= 4096);

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(external);
    }

    fn plain_context(follow_symlinks: bool) -> WorkerContext {
        WorkerContext {
            cancel: Arc::new(AtomicBool::new(false)),
            globs: Arc::new(GlobSetBuilder::new().build().unwrap()),
            mounts: Arc::new(HashSet::new()),
            app_key: None,
            include_hidden: true,
            cross_filesystems: true,
            follow_symlinks,
            visited_dirs: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    fn fake_file_entry(name: &[u8]) -> WorkerEntry {
        WorkerEntry {
            name: name.to_vec(),
            kind: EntryKind::File,
            flags: 0,
            size: 1,
            allocated: 1,
            mtime: 0,
            device: 0,
            identity: None,
            nlink: 1,
            shared: None,
            child_path: None,
            child_device: 0,
            child_may_contain_app_data: false,
            child_may_contain_mount: false,
        }
    }

    #[test]
    fn app_data_exclusion_stops_at_a_path_boundary() {
        let parent = PathBuf::from("/tmp/dustbunny-app-data");
        let app = parent.join("Library");
        let context = WorkerContext {
            app_key: Some(path_key(&app)),
            ..plain_context(false)
        };
        let job = Job {
            node_id: 0,
            path: parent.clone(),
            device: 0,
            may_contain_app_data: true,
            may_contain_mount: false,
        };
        let mut listing = DirListing::default();

        let mut inside = Candidate::new(&parent, b"Library".to_vec());
        assert!(
            excluded(&job, &context, &mut listing, &mut inside),
            "the app data folder itself is excluded"
        );
        let mut sibling = Candidate::new(&parent, b"Library Cache".to_vec());
        assert!(
            !excluded(&job, &context, &mut listing, &mut sibling),
            "a sibling whose name starts like the app data folder must be scanned"
        );
    }

    #[test]
    fn the_portable_listing_replaces_a_partial_listing() {
        let root = temp_root("partial-listing");
        fs::write(root.join("a.txt"), b"hello").unwrap();
        fs::write(root.join("b.txt"), b"world").unwrap();
        let context = plain_context(false);
        let job = Job {
            node_id: 0,
            path: root.clone(),
            device: device_id(&fs::symlink_metadata(&root).unwrap()),
            may_contain_app_data: false,
            may_contain_mount: false,
        };
        let mut listing = DirListing::default();
        listing.entries.push(fake_file_entry(b"a.txt"));
        listing.excluded_entries = 3;

        read_directory_std(&job, &context, &mut listing);

        let listed = listing
            .entries
            .iter()
            .filter(|entry| entry.name == b"a.txt")
            .count();
        assert_eq!(
            listed, 1,
            "an entry a partial listing recorded must not be listed again"
        );
        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.excluded_entries, 0);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn following_symlinks_counts_a_linked_file_once() {
        use std::os::unix::fs::symlink;
        let root = temp_root("follow-symlink-file");
        fs::write(root.join("real.bin"), vec![3u8; 4096]).unwrap();
        symlink("real.bin", root.join("link.bin")).unwrap();

        let mut req = ScanRequest::new(vec![root.clone()]);
        req.options.follow_symlinks = true;
        let prepared = prepare_scan(req).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert_eq!(outcome.progress.files, 2);
        assert!(
            outcome.progress.allocated >= 4096 && outcome.progress.allocated < 8192,
            "allocated {} should count the linked file once",
            outcome.progress.allocated
        );

        let _ = fs::remove_dir_all(root);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn apfs_clone_does_not_double_count_allocated_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let root = temp_root("apfs-cow-clone");
        let src = root.join("orig.bin");
        let clone = root.join("clone.bin");
        let payload = vec![0x5Au8; 65_536];
        fs::write(&src, &payload).unwrap();
        let src_c = std::ffi::CString::new(src.as_os_str().as_bytes()).unwrap();
        let clone_c = std::ffi::CString::new(clone.as_os_str().as_bytes()).unwrap();
        let cloned = unsafe { libc::clonefile(src_c.as_ptr(), clone_c.as_ptr(), 0) } == 0;
        if cloned {
            let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
            let outcome = run_scan(&prepared, |_| {}).unwrap();
            assert_eq!(outcome.status, ScanStatus::Complete);
            assert_eq!(outcome.progress.files, 2);
            assert_eq!(outcome.progress.cow_clones, 1);
            assert!(outcome.progress.cow_shared_bytes >= 65_536);
            assert_eq!(outcome.coverage.counts.cow_clones, 1);
            assert!(
                outcome.progress.allocated < 131_072,
                "allocated {} should count the shared APFS extent once",
                outcome.progress.allocated
            );
            assert!(outcome.progress.logical >= 131_072);
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn expand_exclude_patterns_handles_names_extensions_folders_and_globs() {
        let mut builder = GlobSetBuilder::new();
        let patterns = vec![
            "node_modules".to_string(),
            "*.log".to_string(),
            ".git/objects".to_string(),
            "/Users/me/VMs/".to_string(),
            "**/target/**".to_string(),
        ];
        add_exclude_patterns(&mut builder, &patterns).unwrap();
        let set = builder.build().unwrap();

        assert!(set.is_match("/work/app/node_modules"));
        assert!(set.is_match("/work/app/node_modules/pkg/index.js"));
        assert!(set.is_match("/work/app/debug.log"));
        assert!(!set.is_match("/work/app/debug.txt"));
        assert!(set.is_match("/work/repo/.git/objects"));
        assert!(set.is_match("/work/repo/.git/objects/ab/1234"));
        assert!(set.is_match("/Users/me/VMs"));
        assert!(set.is_match("/Users/me/VMs/ubuntu.img"));
        assert!(!set.is_match("/Users/me/VMsBackup/ubuntu.img"));
        assert!(set.is_match("/work/rust/target/debug/app"));
    }

    #[test]
    fn run_scan_excludes_bare_folder_and_extension_patterns() {
        let root = temp_root("exclude-bare-patterns");
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(root.join("node_modules/pkg/index.js"), vec![1u8; 4096]).unwrap();
        fs::write(root.join("debug.log"), vec![2u8; 2048]).unwrap();
        fs::write(root.join("keep.rs"), vec![3u8; 512]).unwrap();

        let mut req = ScanRequest::new(vec![root.clone()]);
        req.options.exclude_patterns = vec!["node_modules".to_string(), "*.log".to_string()];
        let prepared = prepare_scan(req).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        assert_eq!(outcome.status, ScanStatus::Complete);
        assert_eq!(outcome.progress.files, 1);
        assert_eq!(outcome.coverage.counts.excluded_entries, 2);

        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn folders_listed_in_part_are_never_empty_clutter() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("clutter-scan");
        fs::create_dir_all(root.join("empty")).unwrap();
        fs::create_dir_all(root.join("holds-hidden")).unwrap();
        fs::write(root.join("holds-hidden/.secret"), b"x").unwrap();
        let locked = root.join("locked");
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("photo.heic"), b"x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        let mut req = ScanRequest::new(vec![root.clone()]);
        req.options.include_hidden = false;
        let prepared = prepare_scan(req).unwrap();
        let outcome = run_scan(&prepared, |_| {}).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(outcome.progress.dirs_denied >= 1);

        let tree = prepared.tree.read().unwrap();
        let clutter = crate::duplicates::structural_clutter(&tree, outcome.status);
        let names: Vec<String> = clutter
            .empty_dirs
            .iter()
            .map(|&id| tree.name(id).to_string())
            .collect();
        assert_eq!(names, vec!["empty".to_string()]);
        drop(tree);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_canceled_scan_never_reports_unlisted_folders_as_empty() {
        let root = temp_root("cancel-clutter");
        let children = 800;
        for index in 0..children {
            let dir = root.join(format!("d{index:04}"));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("photo.heic"), b"x").unwrap();
        }
        let mut request = ScanRequest::new(vec![root.clone()]);
        request.options.workers = 1;
        let prepared = Arc::new(prepare_scan(request).unwrap());
        let scanning = Arc::clone(&prepared);
        let handle = thread::spawn(move || run_scan(&scanning, |_| {}));

        let scan_root = prepared.roots[0].node_id;
        let listed = || {
            prepared
                .tree
                .read()
                .map(|tree| tree.child_count(scan_root) == children)
                .unwrap_or(false)
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !listed() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(listed(), "the scan never listed its root");
        prepared.cancel();
        let outcome = handle.join().unwrap().unwrap();
        assert_eq!(outcome.status, ScanStatus::Canceled);

        let tree = prepared.tree.read().unwrap();
        let unlisted: Vec<NodeId> = (0..tree.nodes.len() as NodeId)
            .filter(|&id| {
                let node = &tree.nodes[id as usize];
                node.kind == EntryKind::Directory
                    && !node.dead
                    && id != tree.root_id
                    && !tree.is_root(id)
                    && tree.child_count(id) == 0
            })
            .collect();
        assert!(
            !unlisted.is_empty(),
            "canceling right after the root listing must leave folders unlisted"
        );
        assert!(
            unlisted
                .iter()
                .all(|&id| tree.nodes[id as usize].flags & crate::platform::FLAG_PARTIAL != 0),
            "a folder the canceled scan never opened must be marked partial"
        );
        let clutter = crate::duplicates::structural_clutter(&tree, ScanStatus::Canceled);
        assert!(clutter.empty_dirs.is_empty());
        drop(tree);

        let _ = fs::remove_dir_all(root);
    }

    fn listing_panicking_on_marker(
        job: &Job,
        context: &WorkerContext,
        listing: &mut DirListing,
        buffer: &mut Vec<u8>,
    ) {
        if job
            .path
            .file_name()
            .is_some_and(|name| name == "panic-here")
        {
            panic!("simulated scan worker panic");
        }
        read_directory(job, context, listing, buffer);
    }

    #[test]
    fn a_panicking_worker_finishes_the_scan_as_failed() {
        let root = temp_root("worker-panic");
        let marker = root.join("panic-here");
        fs::create_dir_all(&marker).unwrap();
        fs::write(marker.join("stuck.bin"), vec![4u8; 4096]).unwrap();
        let tail = root.join("tail");
        fs::create_dir_all(&tail).unwrap();
        fs::write(tail.join("reached.bin"), vec![2u8; 2048]).unwrap();
        fs::write(root.join("top.bin"), vec![8u8; 1024]).unwrap();

        let prepared = Arc::new(prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap());
        let scanning = Arc::clone(&prepared);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let outcome =
                run_scan_inner(&scanning, |_| {}, listing_panicking_on_marker).map(|o| o.status);
            let _ = done_tx.send(outcome);
        });

        let status = done_rx
            .recv_timeout(Duration::from_secs(15))
            .expect("the scan never finished after a worker panicked");
        assert_eq!(status.unwrap(), ScanStatus::Failed);
        worker.join().unwrap();

        let progress = prepared.progress.lock().unwrap().clone();
        assert!(
            progress.files >= 2,
            "the rest of the tree must still be scanned"
        );
        let tree = prepared.tree.read().unwrap();
        assert!(tree.ensure_consistent());
        drop(tree);

        let _ = fs::remove_dir_all(root);
    }
}
