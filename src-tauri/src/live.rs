//! Live updates for a completed scan.
//!
//! The watcher coalesces filesystem events, re-lists only the affected
//! directories, and mutates the same tree the UI is reading. A batch emits one
//! event so the frontend can refresh layouts and ledgers without a rescan.

use crate::state::ScanView;
use crossbeam_channel::{RecvTimeoutError, bounded};
use dustbunny_core::coverage::RootCoverage;
use dustbunny_core::paths::{OsBytes, path_key};
use dustbunny_core::platform::{
    EntryKind, FLAG_HARDLINK_DUP, FLAG_PLACEHOLDER, FLAG_SPECIAL, FLAG_SYMLINK, crosses_filesystem,
    device_id, entry_kind_from_metadata, hidden_flag, is_cloud_placeholder, sized_meta,
};
use dustbunny_core::scan::{PreparedScan, ScanOptions, default_excludes_for_paths};
use dustbunny_core::store::{LiveStateMeta, SnapshotMeta, SnapshotStore, SnapshotTotals};
use dustbunny_core::tree::{NewEntry, NodeId, Tree};
use dustbunny_core::volumes::{mount_points, skips_mount};
use dustbunny_core::{Error, now_rfc3339};
use globset::{Glob, GlobSet, GlobSetBuilder};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// How often a live batch writes the watcher's figures back to the record. The
/// measurement the scan took is never rewritten, and pausing flushes the rest.
const PERSIST_INTERVAL: Duration = Duration::from_secs(20);
const DEGRADED_POLL_INTERVAL: Duration = Duration::from_secs(15);

pub(crate) const WATCH_LIMIT_HINT: &str = "Filesystem watch limit reached (fs.inotify.max_user_watches). Falling back to periodic top-level updates.";

pub(crate) fn is_watch_limit_error(err: &notify::Error) -> bool {
    if matches!(err.kind, notify::ErrorKind::MaxFilesWatch) {
        return true;
    }
    if let notify::ErrorKind::Io(io_err) = &err.kind
        && io_err.raw_os_error() == Some(28)
    {
        return true;
    }
    is_watch_limit_message(&err.to_string())
}

pub(crate) fn is_watch_limit_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("maxfileswatch")
        || lower.contains("max_user_watches")
        || lower.contains("inotify")
        || lower.contains("no space left on device")
        || lower.contains("too many open files")
}

#[derive(Clone)]
pub struct LiveConfig {
    pub roots: Vec<(PathBuf, u64)>,
    pub options: ScanOptions,
    pub mounts: Arc<HashSet<Vec<u8>>>,
}

pub fn config_from_prepared(prepared: &PreparedScan) -> LiveConfig {
    LiveConfig {
        roots: prepared
            .roots
            .iter()
            .map(|root| (root.path.clone(), root.device))
            .collect(),
        options: prepared.options.clone(),
        mounts: Arc::clone(&prepared.mounts),
    }
}

pub(crate) fn config_from_roots(roots: &[RootCoverage], options: ScanOptions) -> LiveConfig {
    let mut resolved = Vec::new();
    for root in roots {
        let path = PathBuf::from(&root.display_path);
        let device = std::fs::symlink_metadata(&path)
            .map(|metadata| device_id(&metadata))
            .unwrap_or(0);
        resolved.push((path, device));
    }
    LiveConfig {
        roots: resolved,
        options,
        mounts: Arc::new(mount_points()),
    }
}

fn config_from_meta(meta: &SnapshotMeta) -> LiveConfig {
    config_from_roots(&meta.roots, meta.options.clone())
}

#[derive(Default, Clone, Debug)]
pub(crate) struct ChangeStats {
    pub(crate) added: u64,
    pub(crate) removed: u64,
    pub(crate) modified: u64,
    pub(crate) errors: bool,
}

impl ChangeStats {
    pub(crate) fn has_changes(&self) -> bool {
        self.added > 0 || self.removed > 0 || self.modified > 0
    }
}

pub(crate) fn build_excludes_for_roots(patterns: &[String], roots: &[(PathBuf, u64)]) -> GlobSet {
    let mut glob_builder = GlobSetBuilder::new();
    let root_paths: Vec<PathBuf> = roots.iter().map(|(path, _)| path.clone()).collect();
    for pattern in default_excludes_for_paths(&root_paths) {
        if let Ok(glob) = Glob::new(&pattern) {
            glob_builder.add(glob);
        }
    }
    for pattern in patterns {
        if let Ok(glob) = Glob::new(pattern) {
            glob_builder.add(glob);
        }
    }
    glob_builder.build().unwrap_or_else(|_| GlobSet::empty())
}

pub(crate) fn target_dir_for_event(path: &Path, roots: &[(PathBuf, u64)]) -> Option<PathBuf> {
    if let Some(parent) = path.parent()
        && is_under_roots(parent, roots)
    {
        return Some(parent.to_path_buf());
    }
    if is_under_roots(path, roots) && path.is_dir() {
        return Some(path.to_path_buf());
    }
    None
}

pub(crate) fn reconcile_dirs(
    tree: &std::sync::RwLock<Tree>,
    dirs: Vec<PathBuf>,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    stop: &AtomicBool,
) -> Result<ChangeStats, Error> {
    let mut stats = ChangeStats::default();
    for dir in collapse_dirs(dirs) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // Snapshot existing directory child names under a brief read lock,
        // drop the lock, and walk any new subtrees with no lock held.
        let existing_dirs = tree
            .read()
            .ok()
            .and_then(|tree| existing_dir_names(&tree, &dir));
        let Some(existing_dirs) = existing_dirs else {
            continue;
        };
        let listing = list_dir(&dir, config, excludes, app_data, &config.roots);
        let prepared = match &listing {
            Ok(listing) => prepare_listing_unlocked(
                &existing_dirs,
                listing,
                config,
                excludes,
                app_data,
                &config.roots,
            ),
            Err(_) => PreparedListing::default(),
        };
        let result = tree.write().map(|mut tree| {
            refresh_dir(
                &mut tree,
                &dir,
                listing,
                prepared,
                config,
                excludes,
                app_data,
                &config.roots,
            )
        });
        match result {
            Ok(Ok(change)) => {
                stats.added += change.added;
                stats.removed += change.removed;
                stats.modified += change.modified;
                stats.errors |= change.errors;
            }
            Ok(Err(err)) => {
                stats.errors = true;
                tracing::debug!(?err, dir = %dir.display(), "live refresh failed");
            }
            Err(_) => return Err(Error::internal("tree lock poisoned")),
        }
    }
    Ok(stats)
}

/// Start (or replace) live monitoring for a scan view.
pub fn start(
    app: AppHandle,
    view: Arc<ScanView>,
    store: SnapshotStore,
    config: LiveConfig,
) -> Result<(), Error> {
    if !config.options.live_updates {
        let mut live = view.live();
        live.enabled = false;
        live.state = "off".to_owned();
        view.set_live(live);
        return Ok(());
    }
    view.stop_live();
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = view.live_stop.lock() {
        *slot = Some(Arc::clone(&stop));
    }
    let mut live = view.live();
    live.enabled = true;
    live.state = "watching".to_owned();
    view.set_live(live.clone());
    let _ = app.emit(
        "scan-live-changed",
        json!({
            "scan_id": view.id,
            "live": live,
            "revision": view.revision(),
        }),
    );

    let error_view = Arc::clone(&view);
    let spawned = std::thread::Builder::new()
        .name(format!("dustbunny-live-{}", view.id))
        .spawn(move || {
            if let Err(err) = run(app.clone(), Arc::clone(&view), store, config, stop) {
                tracing::warn!(?err, scan_id = %view.id, "live watcher stopped");
                let mut live = view.live();
                live.state = "out_of_sync".to_owned();
                view.set_live(live.clone());
                let _ = app.emit(
                    "scan-live-changed",
                    json!({
                        "scan_id": view.id,
                        "live": live,
                        "error": err.to_string(),
                        "revision": view.revision(),
                    }),
                );
            }
        });
    if let Err(err) = spawned {
        if let Ok(mut slot) = error_view.live_stop.lock() {
            *slot = None;
        }
        let mut live = error_view.live();
        live.state = "out_of_sync".to_owned();
        error_view.set_live(live);
        return Err(Error::internal(format!("cannot start live watcher: {err}")));
    }
    Ok(())
}

pub fn start_loaded(
    app: AppHandle,
    view: Arc<ScanView>,
    store: SnapshotStore,
) -> Result<(), Error> {
    let meta = view
        .meta
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .or_else(|| store.load_meta(&view.id).ok())
        .ok_or_else(|| Error::NotFound(format!("scan snapshot {}", view.id)))?;
    if !meta.live.enabled {
        let mut live = view.live();
        live.enabled = false;
        live.state = "off".to_owned();
        view.set_live(live);
        return Ok(());
    }
    start(app, view, store, config_from_meta(&meta))
}

fn run(
    app: AppHandle,
    view: Arc<ScanView>,
    store: SnapshotStore,
    config: LiveConfig,
    stop: Arc<AtomicBool>,
) -> Result<(), Error> {
    // The callback only records paths and rings a one-slot bell, so a burst of
    // events cannot queue unbounded notifications behind a busy batch.
    let events: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
    let watcher_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let (tx, rx) = bounded(1);
    let callback_events = Arc::clone(&events);
    let callback_error = Arc::clone(&watcher_error);
    let mut watcher: RecommendedWatcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            match event {
                Ok(event) => {
                    if let Ok(mut paths) = callback_events.lock() {
                        paths.extend(event.paths);
                    }
                }
                Err(err) => {
                    if let Ok(mut slot) = callback_error.lock() {
                        *slot = Some(err.to_string());
                    }
                }
            }
            let _ = tx.try_send(());
        })
        .map_err(|err| Error::internal(format!("cannot create filesystem watcher: {err}")))?;
    let mut degraded_polling = false;
    for (root, _) in &config.roots {
        if let Err(err) = watcher.watch(root, RecursiveMode::Recursive) {
            if is_watch_limit_error(&err) {
                tracing::warn!(
                    ?err,
                    root = %root.display(),
                    "watch limit reached; degrading to non-recursive watch and periodic polling"
                );
                let _ = watcher.watch(root, RecursiveMode::NonRecursive);
                degraded_polling = true;
            } else {
                return Err(Error::internal(format!(
                    "cannot watch {}: {err}",
                    root.display()
                )));
            }
        }
    }
    if degraded_polling {
        let mut live = view.live();
        live.enabled = true;
        live.state = "degraded".to_owned();
        view.set_live(live.clone());
        let _ = app.emit(
            "scan-live-changed",
            json!({
                "scan_id": view.id,
                "live": live,
                "warning": WATCH_LIMIT_HINT,
                "degraded": true,
                "revision": view.revision(),
            }),
        );
    }

    let excludes = build_excludes_for_roots(&config.options.exclude_patterns, &config.roots);
    let app_data = if config.options.exclude_app_data {
        Some(dustbunny_core::default_data_dir())
    } else {
        None
    };
    let roots = config.roots.clone();

    let mut pending: HashSet<PathBuf> = HashSet::new();
    let mut last_event = Instant::now();
    let mut last_process = Instant::now();
    let mut last_persist = Instant::now() - Duration::from_secs(30);
    let mut last_degraded_poll = Instant::now();

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(()) => {
                let paths: Vec<PathBuf> = events
                    .lock()
                    .map(|mut paths| paths.drain().collect())
                    .unwrap_or_default();
                if !paths.is_empty() {
                    last_event = Instant::now();
                }
                for path in paths {
                    if is_ignored(path.as_path(), &roots, &excludes, app_data.as_deref()) {
                        continue;
                    }
                    if let Some(dir) = target_dir_for_event(path.as_path(), &roots) {
                        pending.insert(dir);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if let Some(error) = watcher_error.lock().ok().and_then(|mut slot| slot.take()) {
            if is_watch_limit_message(&error) {
                degraded_polling = true;
                let mut live = view.live();
                live.state = "degraded".to_owned();
                view.set_live(live.clone());
                let _ = app.emit(
                    "scan-live-changed",
                    json!({
                        "scan_id": view.id,
                        "live": live,
                        "warning": WATCH_LIMIT_HINT,
                        "degraded": true,
                        "revision": view.revision(),
                    }),
                );
            } else {
                let mut live = view.live();
                live.state = "out_of_sync".to_owned();
                view.set_live(live.clone());
                let _ = app.emit(
                    "scan-live-changed",
                    json!({
                        "scan_id": view.id,
                        "live": live,
                        "error": error,
                        "revision": view.revision(),
                    }),
                );
            }
        }
        if degraded_polling && last_degraded_poll.elapsed() >= DEGRADED_POLL_INTERVAL {
            for (root, _) in &roots {
                pending.insert(root.clone());
            }
            last_degraded_poll = Instant::now();
            last_event = Instant::now() - Duration::from_secs(1);
        }

        let due = !pending.is_empty()
            && (last_event.elapsed() >= Duration::from_millis(350)
                || last_process.elapsed() >= Duration::from_secs(2));
        if due {
            let dirs: Vec<PathBuf> = pending.drain().collect();
            let before_alloc = view
                .tree
                .read()
                .map(|tree| tree.total_allocated)
                .unwrap_or(0);
            let stats = reconcile_dirs(
                &view.tree,
                dirs,
                &config,
                &excludes,
                app_data.as_deref(),
                &stop,
            )?;
            let (after_alloc, totals) = view
                .tree
                .read()
                .map(|tree| {
                    (
                        tree.total_allocated,
                        SnapshotTotals {
                            logical: tree.total_logical,
                            allocated: tree.total_allocated,
                            files: tree.total_files,
                            dirs: tree.total_dirs,
                        },
                    )
                })
                .unwrap_or((
                    before_alloc,
                    SnapshotTotals {
                        logical: 0,
                        allocated: 0,
                        files: 0,
                        dirs: 0,
                    },
                ));
            if stats.has_changes() || stats.errors {
                let mut live = view.live();
                live.enabled = true;
                live.state = if stats.errors {
                    "out_of_sync".to_owned()
                } else if degraded_polling {
                    "degraded".to_owned()
                } else {
                    "watching".to_owned()
                };
                live.added += stats.added;
                live.removed += stats.removed;
                live.modified += stats.modified;
                live.net_allocated = live
                    .net_allocated
                    .saturating_add(after_alloc as i64 - before_alloc as i64);
                live.updated_at = Some(now_rfc3339());
                view.set_live(live.clone());
                view.bump_revision();
                let _ = app.emit(
                    "scan-live-changed",
                    json!({
                        "scan_id": view.id,
                        "live": live,
                        "totals": totals,
                        "revision": view.revision(),
                        "changes": {
                            "added": stats.added,
                            "removed": stats.removed,
                            "modified": stats.modified,
                        },
                    }),
                );
                if last_persist.elapsed() >= PERSIST_INTERVAL {
                    persist_live(&store, &view, &live);
                    last_persist = Instant::now();
                }
            }
            last_process = Instant::now();
        }
    }
    drop(watcher);
    let mut live = view.live();
    if live.state == "watching" || live.state == "out_of_sync" || live.state == "degraded" {
        live.state = "paused".to_owned();
        view.set_live(live.clone());
    }
    persist_live(&store, &view, &live);
    Ok(())
}

/// Write what the watcher has seen back to the record. A record without a tree
/// needs no tree lock, so the periodic write never parks a reader behind it.
fn persist_live(store: &SnapshotStore, view: &ScanView, live: &LiveStateMeta) {
    let tree = if store.keeps_tree(&view.id) {
        let Ok(tree) = view.tree.read() else {
            return;
        };
        Some(tree)
    } else {
        None
    };
    if let Err(err) = store.persist_live_state(&view.id, live, tree.as_deref()) {
        tracing::debug!(?err, "cannot persist live scan state");
    }
}

pub(crate) fn is_under_roots(path: &Path, roots: &[(PathBuf, u64)]) -> bool {
    let key = path_key(path);
    roots.iter().any(|(root, _)| {
        let root_key = path_key(root);
        key == root_key || key.starts_with(&root_key)
    })
}

pub(crate) fn is_ignored(
    path: &Path,
    roots: &[(PathBuf, u64)],
    excludes: &GlobSet,
    app_data: Option<&Path>,
) -> bool {
    if !is_under_roots(path, roots) {
        return true;
    }
    if excludes.is_match(path) {
        return true;
    }
    if let Some(app_data) = app_data {
        let app_key = path_key(app_data);
        let key = path_key(path);
        if key == app_key || key.starts_with(&app_key) {
            return true;
        }
    }
    false
}

fn collapse_dirs(mut dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    dirs.sort();
    dirs.dedup();
    dirs
}

/// One entry read from a directory, before it is reconciled with the tree.
struct ListedEntry {
    name: Vec<u8>,
    path: PathBuf,
    metadata: std::fs::Metadata,
    kind: EntryKind,
}

/// The current listing of one directory. Collected without the tree lock held.
struct DirListing {
    entries: Vec<ListedEntry>,
    errors: bool,
}

fn list_dir(
    dir: &Path,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
) -> std::io::Result<DirListing> {
    let root_device = root_device_for(dir, roots);
    let reader = std::fs::read_dir(dir)?;
    let mut entries = Vec::new();
    let mut errors = false;
    for entry in reader {
        let Ok(entry) = entry else {
            errors = true;
            continue;
        };
        let path = entry.path();
        if is_ignored(&path, roots, excludes, app_data) {
            continue;
        }
        let name = entry.file_name();
        let name_bytes = OsBytes::from_os(&name).0;
        if !config.options.include_hidden
            && let Some(first) = name_bytes.first()
            && *first == b'.'
        {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(_) => {
                errors = true;
                continue;
            }
        };
        if !config.options.include_hidden && hidden_flag(&name_bytes, &metadata) != 0 {
            continue;
        }
        let kind = entry_kind_from_metadata(&metadata);
        if kind == EntryKind::Directory
            && skips_mount(
                config.mounts.contains(&path_key(&path)),
                crosses_filesystem(root_device, &metadata),
                config.options.cross_filesystems,
            )
        {
            continue;
        }
        entries.push(ListedEntry {
            name: name_bytes,
            path,
            metadata,
            kind,
        });
    }
    Ok(DirListing { entries, errors })
}

fn root_device_for(dir: &Path, roots: &[(PathBuf, u64)]) -> u64 {
    roots
        .iter()
        .filter(|(root, _)| dir.starts_with(root))
        .max_by_key(|(root, _)| root.as_os_str().len())
        .map(|(_, device)| *device)
        .unwrap_or(0)
}

fn removed_entries(node: &dustbunny_core::tree::Node) -> u64 {
    if node.kind == EntryKind::Directory {
        node.dir_count.saturating_sub(1) as u64 + node.file_count as u64
    } else {
        node.file_count as u64
    }
}

/// Reconcile one directory's listing with the tree under the write lock. The
/// children are indexed by name once, so the work is linear in the directory
/// size instead of the product of its children and its listing.
/// One entry and its subtree, read without the tree lock held so a large drop
/// cannot park every reader behind the walk.
struct PreparedEntry {
    entry: NewEntry,
    identity: Option<(u64, u64)>,
    real_allocated: u64,
    denied: bool,
    children: Vec<PreparedEntry>,
}

#[derive(Default)]
struct PreparedListing {
    entries: HashMap<Vec<u8>, PreparedEntry>,
    errors: bool,
}

fn existing_dir_names(tree: &Tree, dir: &Path) -> Option<HashSet<Vec<u8>>> {
    let dir_id = tree.find_by_path(dir)?;
    if !tree.is_dir(dir_id) {
        return None;
    }
    let names = tree
        .children(dir_id)
        .iter()
        .copied()
        .filter(|&id| !tree.nodes[id as usize].dead && tree.kind(id) == EntryKind::Directory)
        .map(|id| tree.name_bytes(id).to_vec())
        .collect();
    Some(names)
}

/// Read every entry in `listing` that is not already a known directory, and its
/// subtree, without holding any tree lock.
fn prepare_listing_unlocked(
    existing_dirs: &HashSet<Vec<u8>>,
    listing: &DirListing,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
) -> PreparedListing {
    let mut prepared = PreparedListing::default();
    for entry in &listing.entries {
        if entry.kind != EntryKind::Directory {
            continue;
        }
        if existing_dirs.contains(&entry.name) {
            continue;
        }
        let subtree = prepare_entry(
            &entry.path,
            &entry.name,
            &entry.metadata,
            entry.kind,
            config,
            excludes,
            app_data,
            roots,
            &mut prepared,
        );
        prepared.entries.insert(entry.name.clone(), subtree);
    }
    prepared
}

#[allow(clippy::too_many_arguments)]
fn prepare_entry(
    path: &Path,
    name: &[u8],
    metadata: &std::fs::Metadata,
    kind: EntryKind,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
    listing: &mut PreparedListing,
) -> PreparedEntry {
    let (entry, identity, real_allocated) = entry_from_metadata(name, path, metadata, kind);
    let mut prepared = PreparedEntry {
        entry,
        identity,
        real_allocated,
        denied: false,
        children: Vec::new(),
    };
    if kind != EntryKind::Directory {
        return prepared;
    }
    let root_device = root_device_for(path, roots);
    let reader = match std::fs::read_dir(path) {
        Ok(reader) => reader,
        Err(_) => {
            prepared.denied = true;
            return prepared;
        }
    };
    for child in reader.flatten() {
        let child_path = child.path();
        if is_ignored(&child_path, roots, excludes, app_data) {
            continue;
        }
        let child_name = OsBytes::from_os(&child.file_name()).0;
        if !config.options.include_hidden && child_name.starts_with(b".") {
            continue;
        }
        let Ok(child_meta) = child.metadata() else {
            listing.errors = true;
            continue;
        };
        if !config.options.include_hidden && hidden_flag(&child_name, &child_meta) != 0 {
            continue;
        }
        let child_kind = entry_kind_from_metadata(&child_meta);
        if child_kind == EntryKind::Directory
            && skips_mount(
                config.mounts.contains(&path_key(&child_path)),
                crosses_filesystem(root_device, &child_meta),
                config.options.cross_filesystems,
            )
        {
            continue;
        }
        let child_entry = prepare_entry(
            &child_path,
            &child_name,
            &child_meta,
            child_kind,
            config,
            excludes,
            app_data,
            roots,
            listing,
        );
        prepared.children.push(child_entry);
    }
    prepared
}

/// Insert a subtree read earlier. No filesystem call happens under the lock.
fn insert_prepared(
    tree: &mut Tree,
    parent: NodeId,
    mut prepared: PreparedEntry,
    stats: &mut ChangeStats,
) {
    if let Some(identity) = prepared.identity
        && tree.has_live_hardlink(identity)
    {
        prepared.entry.allocated = 0;
        prepared.entry.flags |= FLAG_HARDLINK_DUP;
    }
    let Some(node_id) = tree.insert_entry(parent, prepared.entry) else {
        return;
    };
    if let Some(identity) = prepared.identity {
        tree.register_hardlink(identity, node_id, prepared.real_allocated);
    }
    stats.added += 1;
    if prepared.denied {
        tree.set_denied(node_id);
    }
    for child in prepared.children {
        insert_prepared(tree, node_id, child, stats);
    }
}

fn entry_from_metadata(
    name: &[u8],
    path: &Path,
    metadata: &std::fs::Metadata,
    kind: EntryKind,
) -> (NewEntry, Option<(u64, u64)>, u64) {
    let mut flags = hidden_flag(name, metadata);
    let sized = sized_meta(metadata, path);
    let mut size = sized.size;
    let mut allocated = sized.allocated;
    let mut identity = None;
    match kind {
        EntryKind::Directory => {
            size = 0;
            allocated = 0;
        }
        EntryKind::Symlink => {
            flags |= FLAG_SYMLINK;
            allocated = 0;
        }
        EntryKind::Other => {
            flags |= FLAG_SPECIAL;
            allocated = 0;
        }
        EntryKind::File => {
            if is_cloud_placeholder(metadata) {
                flags |= FLAG_PLACEHOLDER;
                allocated = 0;
            } else if sized.nlink > 1
                && let Some(id) = sized.identity
            {
                identity = Some((id.device, id.inode));
            }
        }
    }
    let real_allocated = allocated;
    (
        NewEntry {
            name: name.to_vec(),
            kind,
            flags,
            size,
            allocated,
            mtime: mtime_seconds(metadata),
        },
        identity,
        real_allocated,
    )
}

#[allow(clippy::too_many_arguments)]
fn refresh_dir(
    tree: &mut Tree,
    dir: &Path,
    listing: std::io::Result<DirListing>,
    mut prepared: PreparedListing,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
) -> Result<ChangeStats, Error> {
    let Some(dir_id) = tree.find_by_path(dir) else {
        return Ok(ChangeStats::default());
    };
    if !tree.is_dir(dir_id) {
        return Ok(ChangeStats::default());
    }
    let listing = match listing {
        Ok(listing) => listing,
        Err(err) => {
            tree.set_denied(dir_id);
            return Err(Error::Io(err).with_path(dir));
        }
    };
    let mut stats = ChangeStats {
        errors: listing.errors || prepared.errors,
        ..ChangeStats::default()
    };
    let mut existing: HashMap<Vec<u8>, NodeId> = tree
        .children(dir_id)
        .iter()
        .copied()
        .filter(|id| !tree.nodes[*id as usize].dead)
        .map(|id| (tree.name_bytes(id).to_vec(), id))
        .collect();

    for entry in listing.entries {
        if let Some(existing_id) = existing.remove(entry.name.as_slice()) {
            let existing_node = tree.nodes[existing_id as usize].clone();
            if existing_node.kind == entry.kind {
                if entry.kind != EntryKind::Directory {
                    let sized = sized_meta(&entry.metadata, &entry.path);
                    let mtime = mtime_seconds(&entry.metadata);
                    let placeholder =
                        entry.kind == EntryKind::File && is_cloud_placeholder(&entry.metadata);
                    let hardlink_dup = entry.kind == EntryKind::File
                        && !placeholder
                        && sized.nlink > 1
                        && (existing_node.flags & FLAG_HARDLINK_DUP != 0);
                    let allocated = if entry.kind != EntryKind::File || placeholder || hardlink_dup
                    {
                        0
                    } else {
                        sized.allocated
                    };
                    if entry.kind == EntryKind::File
                        && !placeholder
                        && sized.nlink > 1
                        && let Some(id) = sized.identity
                    {
                        let identity = (id.device, id.inode);
                        tree.register_hardlink(identity, existing_id, sized.allocated);
                        if !hardlink_dup {
                            tree.update_hardlink_allocated(identity, sized.allocated);
                        }
                    }
                    let was_placeholder = existing_node.flags & FLAG_PLACEHOLDER != 0;
                    let was_hardlink_dup = existing_node.flags & FLAG_HARDLINK_DUP != 0;
                    if existing_node.size != sized.size
                        || existing_node.allocated != allocated
                        || existing_node.mtime != mtime
                        || was_placeholder != placeholder
                        || was_hardlink_dup != hardlink_dup
                    {
                        tree.set_flag(existing_id, FLAG_PLACEHOLDER, placeholder);
                        tree.set_flag(existing_id, FLAG_HARDLINK_DUP, hardlink_dup);
                        tree.update_file_metadata(existing_id, sized.size, allocated, mtime);
                        stats.modified += 1;
                    }
                }
                continue;
            }
            tree.remove_subtree(existing_id);
            stats.removed += removed_entries(&existing_node);
        }
        match prepared.entries.remove(&entry.name) {
            Some(subtree) => insert_prepared(tree, dir_id, subtree, &mut stats),
            None => add_entry(
                tree,
                dir_id,
                &entry.path,
                &entry.name,
                &entry.metadata,
                entry.kind,
                config,
                excludes,
                app_data,
                roots,
                &mut stats,
                true,
            )?,
        }
    }

    // Whatever the listing no longer names is gone from the directory.
    for (_, id) in existing {
        let node = tree.nodes[id as usize].clone();
        if node.dead {
            continue;
        }
        stats.removed += removed_entries(&node);
        tree.remove_subtree(id);
    }
    Ok(stats)
}

#[allow(clippy::too_many_arguments)]
fn add_entry(
    tree: &mut Tree,
    parent: NodeId,
    path: &Path,
    name: &[u8],
    metadata: &std::fs::Metadata,
    kind: EntryKind,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
    stats: &mut ChangeStats,
    recurse: bool,
) -> Result<(), Error> {
    let (mut new_entry, identity, real_allocated) = entry_from_metadata(name, path, metadata, kind);
    if let Some(identity) = identity
        && tree.has_live_hardlink(identity)
    {
        new_entry.allocated = 0;
        new_entry.flags |= FLAG_HARDLINK_DUP;
    }
    let Some(node_id) = tree.insert_entry(parent, new_entry) else {
        return Ok(());
    };
    if let Some(identity) = identity {
        tree.register_hardlink(identity, node_id, real_allocated);
    }
    stats.added += 1;
    if kind == EntryKind::Directory && recurse {
        let root_device = root_device_for(path, roots);
        let reader = match std::fs::read_dir(path) {
            Ok(reader) => reader,
            Err(_) => {
                tree.set_denied(node_id);
                return Ok(());
            }
        };
        for entry in reader.flatten() {
            let child_path = entry.path();
            if is_ignored(&child_path, roots, excludes, app_data) {
                continue;
            }
            let child_name = OsBytes::from_os(&entry.file_name()).0;
            if !config.options.include_hidden && child_name.starts_with(b".") {
                continue;
            }
            let Ok(child_meta) = entry.metadata() else {
                stats.errors = true;
                continue;
            };
            if !config.options.include_hidden && hidden_flag(&child_name, &child_meta) != 0 {
                continue;
            }
            let child_kind = entry_kind_from_metadata(&child_meta);
            if child_kind == EntryKind::Directory
                && skips_mount(
                    config.mounts.contains(&path_key(&child_path)),
                    crosses_filesystem(root_device, &child_meta),
                    config.options.cross_filesystems,
                )
            {
                continue;
            }
            add_entry(
                tree,
                node_id,
                &child_path,
                &child_name,
                &child_meta,
                child_kind,
                config,
                excludes,
                app_data,
                roots,
                stats,
                true,
            )?;
        }
    }
    Ok(())
}

fn mtime_seconds(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::scan::{ScanRequest, prepare_scan, run_scan};
    use std::fs;

    struct Fixture {
        root: PathBuf,
        config: LiveConfig,
        excludes: GlobSet,
        roots: Vec<(PathBuf, u64)>,
        tree: Arc<std::sync::RwLock<Tree>>,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "dustbunny-live-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            for file in ["keep.txt", "gone.txt", "change.txt"] {
                fs::write(root.join(file), b"hello").unwrap();
            }
            fs::write(root.join("swap"), b"before").unwrap();
            // Scan roots are canonicalized, and on macOS /var is a symlink.
            let root = fs::canonicalize(&root).unwrap();
            let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
            run_scan(&prepared, |_| {}).unwrap();
            let roots = vec![(root.clone(), 0)];
            Self {
                config: LiveConfig {
                    roots: roots.clone(),
                    options: ScanOptions::default(),
                    mounts: Arc::clone(&prepared.mounts),
                },
                excludes: GlobSet::empty(),
                roots,
                tree: Arc::clone(&prepared.tree),
                root,
            }
        }

        fn refresh(&self) -> ChangeStats {
            self.refresh_path(&self.root)
        }

        fn refresh_path(&self, dir: &Path) -> ChangeStats {
            let existing_dirs = {
                let tree = self.tree.read().unwrap();
                existing_dir_names(&tree, dir)
            };
            let listing = list_dir(dir, &self.config, &self.excludes, None, &self.roots);
            let prepared = match (&listing, existing_dirs) {
                (Ok(listing), Some(existing)) => prepare_listing_unlocked(
                    &existing,
                    listing,
                    &self.config,
                    &self.excludes,
                    None,
                    &self.roots,
                ),
                _ => PreparedListing::default(),
            };
            let mut tree = self.tree.write().unwrap();
            refresh_dir(
                &mut tree,
                dir,
                listing,
                prepared,
                &self.config,
                &self.excludes,
                None,
                &self.roots,
            )
            .unwrap()
        }

        fn names(&self) -> Vec<String> {
            let tree = self.tree.read().unwrap();
            let root = tree.scan_roots()[0];
            let mut names: Vec<String> = tree
                .children(root)
                .iter()
                .map(|id| tree.name(*id))
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn reconciles_an_unchanged_directory_without_touching_the_tree() {
        let fixture = Fixture::new("unchanged");
        let before = fixture.tree.read().unwrap().total_allocated;
        let stats = fixture.refresh();
        assert_eq!(stats.added, 0);
        assert_eq!(stats.removed, 0);
        assert_eq!(stats.modified, 0);
        assert!(!stats.errors);
        let tree = fixture.tree.read().unwrap();
        assert_eq!(tree.total_allocated, before);
        assert!(tree.ensure_consistent());
    }

    #[test]
    fn ignores_content_reached_through_a_mount_alias() {
        let mut fixture = Fixture::new("alias");
        let mirror = fixture.root.join("mirror");
        fs::create_dir(&mirror).unwrap();
        let mut mounts = HashSet::new();
        mounts.insert(path_key(&mirror));
        fixture.config.mounts = Arc::new(mounts);
        fs::write(mirror.join("payload.txt"), b"counted once elsewhere").unwrap();

        let stats = fixture.refresh();
        assert_eq!(stats.added, 0);
        assert!(!fixture.names().contains(&"mirror".to_owned()));
        assert!(fixture.tree.read().unwrap().ensure_consistent());
    }

    #[test]
    fn applies_additions_removals_metadata_changes_and_kind_changes() {
        let fixture = Fixture::new("changes");
        fs::remove_file(fixture.root.join("gone.txt")).unwrap();
        fs::write(fixture.root.join("new.txt"), b"new file").unwrap();
        fs::write(fixture.root.join("change.txt"), b"a longer body").unwrap();
        fs::remove_file(fixture.root.join("swap")).unwrap();
        fs::create_dir(fixture.root.join("swap")).unwrap();
        fs::write(fixture.root.join("swap/child.txt"), b"nested").unwrap();

        let stats = fixture.refresh();
        assert!(!stats.errors);
        assert_eq!(stats.removed, 2, "gone.txt and the old swap file");
        assert_eq!(stats.added, 3, "new.txt, swap/, swap/child.txt");
        assert_eq!(stats.modified, 1, "change.txt grew");

        assert_eq!(
            fixture.names(),
            ["change.txt", "keep.txt", "new.txt", "swap"]
        );
        let tree = fixture.tree.read().unwrap();
        assert!(tree.find_by_path(&fixture.root.join("gone.txt")).is_none());
        assert!(tree.find_by_path(&fixture.root.join("new.txt")).is_some());
        let swap = tree.find_by_path(&fixture.root.join("swap")).unwrap();
        assert!(tree.is_dir(swap));
        assert!(
            tree.find_by_path(&fixture.root.join("swap/child.txt"))
                .is_some()
        );
        assert!(tree.ensure_consistent());

        // A second pass over the same listing is a no-op.
        drop(tree);
        let stats = fixture.refresh();
        assert_eq!((stats.added, stats.removed, stats.modified), (0, 0, 0));
    }

    #[test]
    fn keeps_a_large_directory_in_step() {
        let fixture = Fixture::new("large");
        let bulk = fixture.root.join("bulk");
        fs::create_dir(&bulk).unwrap();
        for index in 0..2000 {
            fs::write(bulk.join(format!("file-{index}.txt")), b"row").unwrap();
        }
        fixture.refresh();
        {
            let tree = fixture.tree.read().unwrap();
            let bulk_id = tree.find_by_path(&bulk).unwrap();
            assert_eq!(tree.children(bulk_id).len(), 2000);
            assert!(tree.ensure_consistent());
        }

        for index in (0..2000).step_by(2) {
            fs::remove_file(bulk.join(format!("file-{index}.txt"))).unwrap();
        }
        let stats = fixture.refresh_path(&bulk);
        assert_eq!(stats.removed, 1000);
        assert_eq!(stats.added, 0);
        let tree = fixture.tree.read().unwrap();
        let bulk_id = tree.find_by_path(&bulk).unwrap();
        assert_eq!(tree.children(bulk_id).len(), 1000);
        assert!(tree.ensure_consistent());
    }

    #[cfg(unix)]
    #[test]
    fn hardlinks_stay_deduplicated_across_live_reconciliation() {
        let fixture = Fixture::new("hardlinks");
        let original = fixture.root.join("orig.bin");
        let link = fixture.root.join("link.bin");
        fs::write(&original, vec![9u8; 64 * 1024]).unwrap();
        fixture.refresh();
        let after_orig = fixture.tree.read().unwrap().total_allocated;

        fs::hard_link(&original, &link).unwrap();
        fixture.refresh();
        let after_link = fixture.tree.read().unwrap().total_allocated;
        assert_eq!(
            after_link, after_orig,
            "adding a hardlink must not double-count allocated bytes"
        );

        fs::remove_file(&original).unwrap();
        fixture.refresh();
        let after_remove = fixture.tree.read().unwrap().total_allocated;
        assert_eq!(
            after_remove, after_orig,
            "removing the primary hardlink must promote the surviving sibling"
        );
        assert!(fixture.tree.read().unwrap().ensure_consistent());
    }

    #[test]
    fn marks_a_directory_it_cannot_list_as_denied() {
        let fixture = Fixture::new("denied");
        let mut tree = fixture.tree.write().unwrap();
        let root = tree.scan_roots()[0];
        let err = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "nope");
        let result = refresh_dir(
            &mut tree,
            &fixture.root,
            Err(err),
            PreparedListing::default(),
            &fixture.config,
            &fixture.excludes,
            None,
            &fixture.roots,
        );
        assert!(result.is_err());
        assert!(tree.nodes[root as usize].flags & dustbunny_core::platform::FLAG_DENIED != 0);
    }

    #[test]
    fn detects_linux_inotify_watch_limit_errors() {
        assert!(is_watch_limit_error(&notify::Error::new(
            notify::ErrorKind::MaxFilesWatch
        )));
        assert!(is_watch_limit_error(&notify::Error::io(
            std::io::Error::from_raw_os_error(28)
        )));
        assert!(is_watch_limit_message(
            "inotify watch limit reached (fs.inotify.max_user_watches)"
        ));
        assert!(is_watch_limit_message("No space left on device"));
        assert!(!is_watch_limit_message("permission denied"));
    }
}
