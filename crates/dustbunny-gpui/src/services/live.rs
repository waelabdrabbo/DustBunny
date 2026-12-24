//! Live updates for a completed scan.
//!
//! The watcher coalesces filesystem events, re-lists only the affected
//! directories, and mutates the same tree the UI is reading. A batch emits one
//! event so the window can refresh layouts and ledgers without a rescan.

use super::state::ScanView;
use super::{Event, Services};
use crossbeam_channel::{RecvTimeoutError, bounded};
use dustbunny_core::coverage::RootCoverage;
use dustbunny_core::paths::{OsBytes, path_key};
use dustbunny_core::platform::{
    EntryKind, EntryMeta, FLAG_COW_CLONE, FLAG_EXCLUDED, FLAG_HARDLINK_DUP, FLAG_HIDDEN,
    FLAG_PLACEHOLDER, FLAG_SPECIAL, FLAG_SYMLINK, crosses_device, device_id,
};
use dustbunny_core::scan::{PreparedScan, ScanOptions, exclude_globset};
use dustbunny_core::store::{LiveStateMeta, SnapshotMeta, SnapshotStore, SnapshotTotals};
use dustbunny_core::tree::{NewEntry, NodeId, Tree};
use dustbunny_core::volumes::{mount_points, skips_mount};
use dustbunny_core::{Error, now_rfc3339};
use globset::GlobSet;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often a live batch writes the watcher's figures back to the record. The
/// measurement the scan took is never rewritten, and pausing flushes the rest.
const PERSIST_INTERVAL: Duration = Duration::from_secs(20);
const DEGRADED_POLL_INTERVAL: Duration = Duration::from_secs(15);
/// A batch runs once events have been quiet this long, or after
/// `MAX_BATCH_DELAY` under a steady stream.
const SETTLE_AFTER_EVENT: Duration = Duration::from_millis(350);
const MAX_BATCH_DELAY: Duration = Duration::from_secs(2);
/// How long an idle watcher sleeps before it looks at its stop flag again.
pub(crate) const IDLE_WAKE: Duration = Duration::from_secs(1);

/// How long the watcher loop may block before it has work to do: until the
/// pending batch is due, the next degraded poll, or the idle wake.
pub(crate) fn next_wake(
    pending: bool,
    since_event: Duration,
    since_process: Duration,
    since_degraded_poll: Option<Duration>,
) -> Duration {
    let mut wait = IDLE_WAKE;
    if pending {
        let settle = SETTLE_AFTER_EVENT.saturating_sub(since_event);
        let cap = MAX_BATCH_DELAY.saturating_sub(since_process);
        wait = wait.min(settle.min(cap));
    }
    if let Some(since) = since_degraded_poll {
        wait = wait.min(DEGRADED_POLL_INTERVAL.saturating_sub(since));
    }
    wait.max(Duration::from_millis(10))
}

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

/// Non-fatal per-path errors that `notify` reports while walking a recursive
/// watch on Linux (root-only directories, vanished entries, symlink loops).
pub(crate) fn is_ignorable_watch_error(err: &notify::Error) -> bool {
    match &err.kind {
        notify::ErrorKind::PathNotFound => true,
        notify::ErrorKind::Io(io_err) => matches!(
            io_err.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound
        ),
        notify::ErrorKind::Generic(message) => {
            !err.paths.is_empty() && message.to_ascii_lowercase().contains("loop")
        }
        _ => false,
    }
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
    /// Folders this pass inserted whole, already listed to the bottom.
    pub(crate) inserted_dirs: Vec<PathBuf>,
}

impl ChangeStats {
    pub(crate) fn has_changes(&self) -> bool {
        self.added > 0 || self.removed > 0 || self.modified > 0
    }
}

pub(crate) fn build_excludes_for_roots(patterns: &[String], roots: &[(PathBuf, u64)]) -> GlobSet {
    let root_paths: Vec<PathBuf> = roots.iter().map(|(path, _)| path.clone()).collect();
    exclude_globset(&root_paths, patterns).unwrap_or_else(|err| {
        tracing::warn!(?err, "live updates ignore the scan's exclusions");
        GlobSet::empty()
    })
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
    let changes = dirs.into_iter().map(|dir| (dir, None)).collect();
    reconcile_changes(tree, changes, config, excludes, app_data, stop)
}

/// Events named at most this many entries of one folder for it to be
/// reconciled entry by entry instead of listed again.
pub(crate) const TARGETED_NAME_LIMIT: usize = 64;
/// A folder must hold at least this many children before naming its changed
/// entries is cheaper than listing it.
const TARGETED_MIN_CHILDREN: usize = 256;

/// The folders a batch touched, each with the entry names its events named,
/// or `None` when it has to be listed again in full.
pub(crate) type PendingChanges = HashMap<PathBuf, Option<HashSet<Vec<u8>>>>;

/// Record that `path` changed, against the folder that holds it.
pub(crate) fn note_change(pending: &mut PendingChanges, path: &Path, roots: &[(PathBuf, u64)]) {
    let Some(dir) = target_dir_for_event(path, roots) else {
        return;
    };
    let name = (dir.as_path() != path)
        .then(|| path.file_name())
        .flatten()
        .map(|name| OsBytes::from_os(name).0);
    let slot = pending.entry(dir).or_insert_with(|| Some(HashSet::new()));
    match (slot.as_mut(), name) {
        (Some(names), Some(name)) if names.len() < TARGETED_NAME_LIMIT => {
            names.insert(name);
        }
        (Some(_), _) => *slot = None,
        (None, _) => {}
    }
}

pub(crate) fn reconcile_changes(
    tree: &std::sync::RwLock<Tree>,
    changes: Vec<(PathBuf, Option<HashSet<Vec<u8>>>)>,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    stop: &AtomicBool,
) -> Result<ChangeStats, Error> {
    let mut stats = ChangeStats::default();
    let mut changes = changes;
    changes.sort_by(|left, right| left.0.cmp(&right.0));
    changes.dedup_by(|later, earlier| later.0 == earlier.0);
    for (dir, names) in changes {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if stats
            .inserted_dirs
            .iter()
            .any(|inserted| dir.starts_with(inserted))
        {
            continue;
        }
        // Snapshot existing directory child names under a brief read lock,
        // drop the lock, and walk any new subtrees with no lock held.
        let known = tree.read().ok().and_then(|tree| {
            let names = existing_dir_names(&tree, &dir)?;
            let children = tree.find_by_path(&dir).map(|id| tree.child_count(id))?;
            Some((names, children))
        });
        let Some((existing_dirs, children)) = known else {
            continue;
        };
        let targeted = names.filter(|_| children >= TARGETED_MIN_CHILDREN);
        let (listing, missing) = match &targeted {
            Some(names) => {
                let (listing, missing) =
                    list_names(&dir, names, config, excludes, app_data, &config.roots);
                (Ok(listing), Some(missing))
            }
            None => (
                list_dir(&dir, config, excludes, app_data, &config.roots),
                None,
            ),
        };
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
        let result = tree.write().map(|mut tree| match missing {
            Some(missing) => refresh_names(
                &mut tree,
                &dir,
                listing,
                missing,
                prepared,
                config,
                excludes,
                app_data,
                &config.roots,
            ),
            None => refresh_dir(
                &mut tree,
                &dir,
                listing,
                prepared,
                config,
                excludes,
                app_data,
                &config.roots,
            ),
        });
        match result {
            Ok(Ok(change)) => {
                stats.added += change.added;
                stats.removed += change.removed;
                stats.modified += change.modified;
                stats.errors |= change.errors;
                stats.inserted_dirs.extend(change.inserted_dirs);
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
    app: Services,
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
    let (generation, stop) = claim_watch(&view);
    let live = view.live();
    app.emit(Event::ScanLive {
        scan_id: view.id.clone(),
        live,
        revision: view.revision(),
        totals: None,
        error: None,
    });

    let error_view = Arc::clone(&view);
    let spawned = std::thread::Builder::new()
        .name(format!("dustbunny-live-{}", view.id))
        .spawn(move || {
            if let Err(err) = run(
                app.clone(),
                Arc::clone(&view),
                store,
                config,
                stop,
                generation,
            ) {
                tracing::warn!(?err, scan_id = %view.id, "live watcher stopped");
                if !view.live_generation.is_current(generation) {
                    return;
                }
                let mut live = view.live();
                live.state = "out_of_sync".to_owned();
                view.set_live(live.clone());
                app.emit(Event::ScanLive {
                    scan_id: view.id.clone(),
                    live,
                    revision: view.revision(),
                    totals: None,
                    error: Some(err.to_string()),
                });
            }
        });
    if let Err(err) = spawned {
        if error_view.live_generation.is_current(generation) {
            if let Ok(mut slot) = error_view.live_stop.lock() {
                *slot = None;
            }
            let mut live = error_view.live();
            live.state = "out_of_sync".to_owned();
            error_view.set_live(live);
        }
        return Err(Error::internal(format!("cannot start live watcher: {err}")));
    }
    Ok(())
}

/// Take over a view's live state for a new watcher, replacing any that runs.
/// The returned generation names the new watcher; the stop flag ends it.
fn claim_watch(view: &ScanView) -> (u64, Arc<AtomicBool>) {
    view.stop_live();
    let generation = view.live_generation.begin();
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = view.live_stop.lock() {
        *slot = Some(Arc::clone(&stop));
    }
    let mut live = view.live();
    live.enabled = true;
    live.state = "watching".to_owned();
    view.set_live(live);
    (generation, stop)
}

pub fn start_loaded(app: Services, view: Arc<ScanView>, store: SnapshotStore) -> Result<(), Error> {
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
    app: Services,
    view: Arc<ScanView>,
    store: SnapshotStore,
    config: LiveConfig,
    stop: Arc<AtomicBool>,
    generation: u64,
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
                    if is_ignorable_watch_error(&err) {
                        tracing::debug!(?err, "ignoring non-fatal watch walk error");
                        return;
                    }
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
        app.emit(Event::ScanLive {
            scan_id: view.id.clone(),
            live,
            revision: view.revision(),
            totals: None,
            error: None,
        });
    }

    let excludes = build_excludes_for_roots(&config.options.exclude_patterns, &config.roots);
    let app_data = if config.options.exclude_app_data {
        Some(dustbunny_core::default_data_dir())
    } else {
        None
    };
    let roots = config.roots.clone();

    let mut pending: PendingChanges = HashMap::new();
    let mut last_event = Instant::now();
    let mut last_process = Instant::now();
    let mut last_persist = Instant::now() - Duration::from_secs(30);
    let mut last_degraded_poll = Instant::now();

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let wait = next_wake(
            !pending.is_empty(),
            last_event.elapsed(),
            last_process.elapsed(),
            degraded_polling.then(|| last_degraded_poll.elapsed()),
        );
        match rx.recv_timeout(wait) {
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
                    note_change(&mut pending, &path, &roots);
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
                app.emit(Event::ScanLive {
                    scan_id: view.id.clone(),
                    live,
                    revision: view.revision(),
                    totals: None,
                    error: None,
                });
            } else {
                let mut live = view.live();
                live.state = "out_of_sync".to_owned();
                view.set_live(live.clone());
                app.emit(Event::ScanLive {
                    scan_id: view.id.clone(),
                    live,
                    revision: view.revision(),
                    totals: None,
                    error: Some(error),
                });
            }
        }
        if degraded_polling && last_degraded_poll.elapsed() >= DEGRADED_POLL_INTERVAL {
            for (root, _) in &roots {
                pending.insert(root.clone(), None);
            }
            last_degraded_poll = Instant::now();
            last_event = Instant::now() - Duration::from_secs(1);
        }

        let due = !pending.is_empty()
            && (last_event.elapsed() >= SETTLE_AFTER_EVENT
                || last_process.elapsed() >= MAX_BATCH_DELAY);
        if due {
            let changes: Vec<_> = pending.drain().collect();
            let before_alloc = view
                .tree
                .read()
                .map(|tree| tree.total_allocated)
                .unwrap_or(0);
            let stats = reconcile_changes(
                &view.tree,
                changes,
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
                if stats.has_changes() {
                    view.bump_revision();
                }
                app.emit(Event::ScanLive {
                    scan_id: view.id.clone(),
                    live: live.clone(),
                    revision: view.revision(),
                    totals: Some(totals),
                    error: None,
                });
                if last_persist.elapsed() >= PERSIST_INTERVAL {
                    persist_live(&store, &view, &live);
                    last_persist = Instant::now();
                }
            }
            last_process = Instant::now();
        }
    }
    drop(watcher);
    settle_run(&view, &store, generation);
    Ok(())
}

/// End a watcher run: mark the view paused and write what it saw to its
/// record. A watcher that another one has replaced leaves both to its
/// successor.
fn settle_run(view: &ScanView, store: &SnapshotStore, generation: u64) {
    if !view.live_generation.is_current(generation) {
        return;
    }
    let mut live = view.live();
    if live.state == "watching" || live.state == "out_of_sync" || live.state == "degraded" {
        live.state = "paused".to_owned();
        view.set_live(live.clone());
    }
    persist_live(store, view, &live);
}

/// Write what the watcher has seen back to the record. A record without a tree
/// needs no tree lock; one that keeps a tree holds the lock only to serialize
/// it, never across the compression and sync.
fn persist_live(store: &SnapshotStore, view: &ScanView, live: &LiveStateMeta) {
    let encoded = if store.keeps_tree(&view.id) {
        let Ok(tree) = view.tree.read() else {
            return;
        };
        match dustbunny_core::store::encode_tree(&tree) {
            Ok(encoded) => Some(encoded),
            Err(err) => {
                tracing::debug!(?err, "cannot encode live scan tree");
                return;
            }
        }
    } else {
        None
    };
    if let Err(err) = store.persist_live_state(&view.id, live, encoded.as_ref()) {
        tracing::debug!(?err, "cannot persist live scan state");
    }
}

pub(crate) fn is_under_roots(path: &Path, roots: &[(PathBuf, u64)]) -> bool {
    let key = path_key(path);
    roots
        .iter()
        .any(|(root, _)| dustbunny_core::paths::key_is_under(&key, &path_key(root)))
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
        if dustbunny_core::paths::key_is_under(&key, &app_key) {
            return true;
        }
    }
    false
}

/// One entry read from a directory, before it is reconciled with the tree.
struct ListedEntry {
    name: Vec<u8>,
    path: PathBuf,
    meta: EntryMeta,
    kind: EntryKind,
}

/// The current listing of one directory. Collected without the tree lock held.
struct DirListing {
    entries: Vec<ListedEntry>,
    errors: bool,
    /// Some entry was left out (hidden, excluded, a mount, or unreadable).
    withheld: bool,
}

fn list_dir(
    dir: &Path,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
) -> std::io::Result<DirListing> {
    let root_device = root_device_for(dir, roots);
    let mut listing = DirListing {
        entries: Vec::new(),
        errors: false,
        withheld: false,
    };
    let mut admit = |name: Vec<u8>, meta: std::io::Result<EntryMeta>| {
        let path = dir.join(OsBytes(name.clone()).into_os_string());
        let meta = match meta {
            Ok(meta) => meta,
            Err(_) => {
                listing.errors = true;
                listing.withheld = true;
                return;
            }
        };
        if withholds(
            &path,
            &name,
            &meta,
            meta.kind,
            root_device,
            config,
            excludes,
            app_data,
            roots,
        ) {
            listing.withheld = true;
            return;
        }
        listing.entries.push(ListedEntry {
            name,
            path,
            kind: meta.kind,
            meta,
        });
    };
    #[cfg(target_os = "macos")]
    {
        use dustbunny_core::dir_bulk::{BulkError, BulkItem, read_dir_bulk};
        let mut buffer = Vec::new();
        let bulk = read_dir_bulk(dir, &mut buffer, |item| {
            match item {
                BulkItem::Entry {
                    name,
                    meta,
                    mount_point,
                } => {
                    let meta = if mount_point {
                        lstat_meta(&name, &dir.join(OsBytes(name.clone()).into_os_string()))
                    } else {
                        Ok(meta)
                    };
                    admit(name, meta);
                }
                BulkItem::Failed { name, error } => admit(name, Err(error)),
            }
            true
        });
        match bulk {
            Ok(()) => {}
            Err(BulkError::Open(error)) => return Err(error),
            Err(BulkError::Read(_)) => {
                listing.errors = true;
                listing.withheld = true;
            }
            Err(BulkError::Unsupported) => list_portable(dir, &mut admit)?,
        }
    }
    #[cfg(not(target_os = "macos"))]
    list_portable(dir, &mut admit)?;
    Ok(listing)
}

/// List `dir` with `readdir` and one `lstat` per entry.
fn list_portable(
    dir: &Path,
    admit: &mut impl FnMut(Vec<u8>, std::io::Result<EntryMeta>),
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        match entry {
            Ok(entry) => {
                let name = OsBytes::from_os(&entry.file_name()).0;
                let meta = entry
                    .metadata()
                    .map(|metadata| EntryMeta::from_metadata_at(&name, &entry.path(), &metadata));
                admit(name, meta);
            }
            Err(error) => admit(Vec::new(), Err(error)),
        }
    }
    Ok(())
}

fn lstat_meta(name: &[u8], path: &Path) -> std::io::Result<EntryMeta> {
    std::fs::symlink_metadata(path)
        .map(|metadata| EntryMeta::from_metadata_at(name, path, &metadata))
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
    withheld: bool,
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
            &entry.meta,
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
    meta: &EntryMeta,
    kind: EntryKind,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
    listing: &mut PreparedListing,
) -> PreparedEntry {
    let (entry, identity, real_allocated) = entry_from_meta(name, meta, kind);
    let mut prepared = PreparedEntry {
        entry,
        identity,
        real_allocated,
        denied: false,
        withheld: false,
        children: Vec::new(),
    };
    if kind != EntryKind::Directory {
        return prepared;
    }
    let children = match list_dir(path, config, excludes, app_data, roots) {
        Ok(children) => children,
        Err(_) => {
            prepared.denied = true;
            return prepared;
        }
    };
    listing.errors |= children.errors;
    prepared.withheld = children.withheld;
    for child in children.entries {
        let child_entry = prepare_entry(
            &child.path,
            &child.name,
            &child.meta,
            child.kind,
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

/// Whether a new subtree's walk leaves this entry out of the tree, as the scan
/// would have.
#[allow(clippy::too_many_arguments)]
fn withholds(
    path: &Path,
    name: &[u8],
    meta: &EntryMeta,
    kind: EntryKind,
    root_device: u64,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
) -> bool {
    if is_ignored(path, roots, excludes, app_data) {
        return true;
    }
    if !config.options.include_hidden && (meta.flags & FLAG_HIDDEN != 0 || name.starts_with(b".")) {
        return true;
    }
    kind == EntryKind::Directory
        && skips_mount(
            config.mounts.contains(&path_key(path)),
            crosses_device(root_device, meta.device),
            config.options.cross_filesystems,
        )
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
    if prepared.withheld {
        tree.mark_flag(node_id, FLAG_EXCLUDED);
    }
    for child in prepared.children {
        insert_prepared(tree, node_id, child, stats);
    }
}

fn entry_from_meta(
    name: &[u8],
    meta: &EntryMeta,
    kind: EntryKind,
) -> (NewEntry, Option<(u64, u64)>, u64) {
    let mut flags = meta.flags;
    let mut allocated = meta.allocated;
    let mut identity = None;
    match kind {
        EntryKind::Directory => allocated = 0,
        EntryKind::Symlink => {
            flags |= FLAG_SYMLINK;
            allocated = 0;
        }
        EntryKind::Other => {
            flags |= FLAG_SPECIAL;
            allocated = 0;
        }
        EntryKind::File => {
            if meta.placeholder {
                flags |= FLAG_PLACEHOLDER;
                allocated = 0;
            } else if meta.nlink > 1
                && let Some(id) = meta.identity
            {
                identity = Some((id.device, id.inode));
            }
        }
    }
    (
        NewEntry {
            name: name.to_vec(),
            kind,
            flags,
            size: if kind == EntryKind::Directory {
                0
            } else {
                meta.size
            },
            allocated,
            mtime: meta.mtime,
        },
        identity,
        allocated,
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
        let existing_id = existing.remove(entry.name.as_slice());
        apply_entry(
            tree,
            dir_id,
            entry,
            existing_id,
            &mut prepared,
            config,
            excludes,
            app_data,
            roots,
            &mut stats,
        )?;
    }

    // Whatever the listing no longer names is gone from the directory.
    let vanished: Vec<NodeId> = existing.into_values().collect();
    for &id in &vanished {
        stats.removed += removed_entries(&tree.nodes[id as usize]);
    }
    tree.remove_children(dir_id, &vanished);
    if listing.withheld {
        tree.mark_flag(dir_id, FLAG_EXCLUDED);
    }
    Ok(stats)
}

/// Read only the named entries of `dir`: those still there, filtered the way
/// a listing is, and the names that are gone.
fn list_names(
    dir: &Path,
    names: &HashSet<Vec<u8>>,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
) -> (DirListing, Vec<Vec<u8>>) {
    let root_device = root_device_for(dir, roots);
    let mut listing = DirListing {
        entries: Vec::new(),
        errors: false,
        withheld: false,
    };
    let mut missing = Vec::new();
    for name in names {
        let path = dir.join(OsBytes(name.clone()).into_os_string());
        let meta = match lstat_meta(name, &path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                missing.push(name.clone());
                continue;
            }
            Err(_) => {
                listing.errors = true;
                listing.withheld = true;
                continue;
            }
        };
        if withholds(
            &path,
            name,
            &meta,
            meta.kind,
            root_device,
            config,
            excludes,
            app_data,
            roots,
        ) {
            listing.withheld = true;
            continue;
        }
        listing.entries.push(ListedEntry {
            name: name.clone(),
            path,
            kind: meta.kind,
            meta,
        });
    }
    (listing, missing)
}

/// Reconcile the named entries of one directory under the write lock, leaving
/// its other children as they are.
#[allow(clippy::too_many_arguments)]
fn refresh_names(
    tree: &mut Tree,
    dir: &Path,
    listing: std::io::Result<DirListing>,
    missing: Vec<Vec<u8>>,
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
    let listing = listing.map_err(|err| Error::Io(err).with_path(dir))?;
    let mut stats = ChangeStats {
        errors: listing.errors || prepared.errors,
        ..ChangeStats::default()
    };
    let child_named = |tree: &Tree, path: &Path| {
        tree.find_by_path(path).filter(|&id| {
            let node = &tree.nodes[id as usize];
            !node.dead && node.parent == dir_id
        })
    };
    for entry in listing.entries {
        let existing_id = child_named(tree, &entry.path);
        apply_entry(
            tree,
            dir_id,
            entry,
            existing_id,
            &mut prepared,
            config,
            excludes,
            app_data,
            roots,
            &mut stats,
        )?;
    }
    let vanished: Vec<NodeId> = missing
        .into_iter()
        .filter_map(|name| child_named(tree, &dir.join(OsBytes(name).into_os_string())))
        .collect();
    for &id in &vanished {
        stats.removed += removed_entries(&tree.nodes[id as usize]);
    }
    tree.remove_children(dir_id, &vanished);
    if listing.withheld {
        tree.mark_flag(dir_id, FLAG_EXCLUDED);
    }
    Ok(stats)
}

/// Bring one listed entry into the tree beside what the tree held under its
/// name: update a file in place, insert what is new, replace a kind change.
#[allow(clippy::too_many_arguments)]
fn apply_entry(
    tree: &mut Tree,
    dir_id: NodeId,
    entry: ListedEntry,
    existing_id: Option<NodeId>,
    prepared: &mut PreparedListing,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
    stats: &mut ChangeStats,
) -> Result<(), Error> {
    if entry.kind == EntryKind::Directory
        && existing_id.is_none_or(|id| tree.kind(id) != EntryKind::Directory)
    {
        stats.inserted_dirs.push(entry.path.clone());
    }
    if let Some(existing_id) = existing_id {
        let existing_node = tree.nodes[existing_id as usize].clone();
        if existing_node.kind == entry.kind {
            if entry.kind != EntryKind::Directory {
                update_existing(tree, existing_id, &existing_node, &entry, stats);
            }
            return Ok(());
        }
        tree.remove_subtree(existing_id);
        stats.removed += removed_entries(&existing_node);
    }
    match prepared.entries.remove(&entry.name) {
        Some(subtree) => insert_prepared(tree, dir_id, subtree, stats),
        None => add_entry(
            tree,
            dir_id,
            &entry.path,
            &entry.name,
            &entry.meta,
            entry.kind,
            config,
            excludes,
            app_data,
            roots,
            stats,
            true,
        )?,
    }
    Ok(())
}

/// Refresh a file or other non-directory entry the tree already holds.
fn update_existing(
    tree: &mut Tree,
    existing_id: NodeId,
    existing_node: &dustbunny_core::tree::Node,
    entry: &ListedEntry,
    stats: &mut ChangeStats,
) {
    let sized = &entry.meta;
    let mtime = sized.mtime;
    let placeholder = entry.kind == EntryKind::File && sized.placeholder;
    let hardlink_dup = entry.kind == EntryKind::File
        && !placeholder
        && sized.nlink > 1
        && (existing_node.flags & FLAG_HARDLINK_DUP != 0
            || sized.identity.is_some_and(|id| {
                tree.has_other_counted_hardlink((id.device, id.inode), existing_id)
            }));
    // A clone the scan counted once elsewhere keeps contributing nothing until
    // it is written to, when it stops sharing its blocks.
    let clone = entry.kind == EntryKind::File
        && existing_node.flags & FLAG_COW_CLONE != 0
        && existing_node.size == sized.size
        && existing_node.mtime == mtime;
    let allocated = if entry.kind != EntryKind::File || placeholder || hardlink_dup || clone {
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
    let was_clone = existing_node.flags & FLAG_COW_CLONE != 0;
    if existing_node.size != sized.size
        || existing_node.allocated != allocated
        || existing_node.mtime != mtime
        || was_placeholder != placeholder
        || was_hardlink_dup != hardlink_dup
        || was_clone != clone
    {
        tree.set_flag(existing_id, FLAG_PLACEHOLDER, placeholder);
        tree.set_flag(existing_id, FLAG_HARDLINK_DUP, hardlink_dup);
        tree.set_flag(existing_id, FLAG_COW_CLONE, clone);
        tree.update_file_metadata(existing_id, sized.size, allocated, mtime);
        stats.modified += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn add_entry(
    tree: &mut Tree,
    parent: NodeId,
    path: &Path,
    name: &[u8],
    meta: &EntryMeta,
    kind: EntryKind,
    config: &LiveConfig,
    excludes: &GlobSet,
    app_data: Option<&Path>,
    roots: &[(PathBuf, u64)],
    stats: &mut ChangeStats,
    recurse: bool,
) -> Result<(), Error> {
    let (mut new_entry, identity, real_allocated) = entry_from_meta(name, meta, kind);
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
        let Ok(children) = list_dir(path, config, excludes, app_data, roots) else {
            tree.set_denied(node_id);
            return Ok(());
        };
        stats.errors |= children.errors;
        if children.withheld {
            tree.mark_flag(node_id, FLAG_EXCLUDED);
        }
        for child in children.entries {
            add_entry(
                tree,
                node_id,
                &child.path,
                &child.name,
                &child.meta,
                child.kind,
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
            let root = dustbunny_core::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());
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
    fn a_path_beside_a_root_is_not_under_it() {
        let roots = vec![(PathBuf::from("/tmp/dustbunny-scan"), 0u64)];
        assert!(is_under_roots(
            Path::new("/tmp/dustbunny-scan/file.txt"),
            &roots
        ));
        assert!(is_under_roots(Path::new("/tmp/dustbunny-scan"), &roots));
        assert!(
            !is_under_roots(Path::new("/tmp/dustbunny-scan-backup/file.txt"), &roots),
            "a sibling whose name starts like the root is outside the scan"
        );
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

    #[test]
    fn hardlinks_stay_deduplicated_across_live_reconciliation() {
        for link_name in ["a-link.bin", "z-link.bin"] {
            hardlink_reconciliation_counts_once(link_name);
        }
    }

    fn hardlink_reconciliation_counts_once(link_name: &str) {
        let fixture = Fixture::new("hardlinks");
        let original = fixture.root.join("orig.bin");
        let link = fixture.root.join(link_name);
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
    fn reconciles_only_the_named_entries_of_a_large_folder() {
        let fixture = Fixture::new("targeted");
        let bulk = fixture.root.join("bulk");
        fs::create_dir(&bulk).unwrap();
        for index in 0..300 {
            fs::write(bulk.join(format!("file-{index}.txt")), b"row").unwrap();
        }
        fixture.refresh();

        fs::write(bulk.join("file-1.txt"), b"a much longer row").unwrap();
        fs::remove_file(bulk.join("file-2.txt")).unwrap();
        fs::write(bulk.join("fresh.txt"), b"new").unwrap();
        fs::remove_file(bulk.join("file-3.txt")).unwrap();

        let mut pending = PendingChanges::new();
        for name in ["file-1.txt", "file-2.txt", "fresh.txt"] {
            note_change(&mut pending, &bulk.join(name), &fixture.roots);
        }
        let stats = reconcile_changes(
            &fixture.tree,
            pending.into_iter().collect(),
            &fixture.config,
            &fixture.excludes,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((stats.added, stats.removed, stats.modified), (1, 1, 1));
        let tree = fixture.tree.read().unwrap();
        let bulk_id = tree.find_by_path(&bulk).unwrap();
        assert_eq!(
            tree.children(bulk_id).len(),
            300,
            "file-3.txt was not named, so it stays until its own event"
        );
        assert!(tree.find_by_path(&bulk.join("fresh.txt")).is_some());
        assert!(tree.find_by_path(&bulk.join("file-2.txt")).is_none());
        assert!(tree.ensure_consistent());
    }

    #[test]
    fn too_many_names_fall_back_to_a_full_listing() {
        let roots = vec![(PathBuf::from("/data"), 0)];
        let mut pending = PendingChanges::new();
        for index in 0..=TARGETED_NAME_LIMIT {
            note_change(
                &mut pending,
                Path::new(&format!("/data/dir/file-{index}")),
                &roots,
            );
        }
        assert_eq!(pending.get(Path::new("/data/dir")), Some(&None));
    }

    #[test]
    fn bare_exclude_names_match_at_any_depth() {
        let mut fixture = Fixture::new("excludes");
        fixture.excludes = build_excludes_for_roots(&["node_modules".to_owned()], &fixture.roots);
        fs::create_dir_all(fixture.root.join("app/node_modules/pkg")).unwrap();
        fs::write(fixture.root.join("app/node_modules/pkg/index.js"), b"x").unwrap();
        fs::write(fixture.root.join("app/main.js"), b"x").unwrap();

        let stats = fixture.refresh();
        assert_eq!(stats.added, 2, "app/ and app/main.js");
        let tree = fixture.tree.read().unwrap();
        assert!(
            tree.find_by_path(&fixture.root.join("app/node_modules"))
                .is_none()
        );
        let app = tree.find_by_path(&fixture.root.join("app")).unwrap();
        assert!(tree.nodes[app as usize].flags & FLAG_EXCLUDED != 0);
    }

    #[test]
    fn next_wake_waits_for_the_batch_or_the_idle_tick() {
        let idle = next_wake(false, Duration::ZERO, Duration::ZERO, None);
        assert_eq!(idle, IDLE_WAKE);
        let settling = next_wake(true, Duration::from_millis(100), Duration::ZERO, None);
        assert_eq!(settling, Duration::from_millis(250));
        let overdue = next_wake(true, Duration::ZERO, Duration::from_secs(5), None);
        assert_eq!(overdue, Duration::from_millis(10));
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

    struct LiveFixture {
        root: PathBuf,
        data: PathBuf,
        store: SnapshotStore,
        view: Arc<ScanView>,
    }

    impl LiveFixture {
        fn new(name: &str) -> Self {
            let stamp = format!(
                "{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let root = std::env::temp_dir().join(format!("dustbunny-live-{stamp}"));
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("a.txt"), b"hello").unwrap();
            let prepared = Arc::new(prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap());
            let outcome = run_scan(&prepared, |_| {}).unwrap();
            let data = std::env::temp_dir().join(format!("dustbunny-live-data-{stamp}"));
            let store = SnapshotStore::open(Some(data.clone())).unwrap();
            store
                .save_record(&prepared, &outcome, &now_rfc3339())
                .unwrap();
            let view = Arc::new(ScanView::active(Arc::clone(&prepared)));
            Self {
                root,
                data,
                store,
                view,
            }
        }

        fn record_live_state(&self) -> String {
            self.store.load_meta(&self.view.id).unwrap().live.state
        }
    }

    impl Drop for LiveFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
            let _ = fs::remove_dir_all(&self.data);
        }
    }

    #[test]
    fn a_superseded_watcher_leaves_the_live_state_to_its_successor() {
        let fixture = LiveFixture::new("superseded");
        let (first, first_stop) = claim_watch(&fixture.view);
        let recorded = fixture.record_live_state();
        let (second, second_stop) = claim_watch(&fixture.view);
        assert!(
            first_stop.load(Ordering::Relaxed),
            "a new watcher stopped the one it replaces"
        );
        assert!(!second_stop.load(Ordering::Relaxed));
        assert_eq!(fixture.view.live().state, "watching");

        settle_run(&fixture.view, &fixture.store, first);
        assert_eq!(
            fixture.view.live().state,
            "watching",
            "a replaced watcher paused the view its successor is watching"
        );
        assert_eq!(fixture.record_live_state(), recorded);

        settle_run(&fixture.view, &fixture.store, second);
        assert_eq!(fixture.view.live().state, "paused");
        assert_eq!(fixture.record_live_state(), "paused");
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

    #[test]
    fn ignores_non_fatal_per_path_watch_errors() {
        assert!(is_ignorable_watch_error(&notify::Error::io(
            std::io::Error::from(std::io::ErrorKind::PermissionDenied)
        )));
        assert!(is_ignorable_watch_error(&notify::Error::io(
            std::io::Error::from(std::io::ErrorKind::NotFound)
        )));
        assert!(is_ignorable_watch_error(&notify::Error::path_not_found()));
        assert!(is_ignorable_watch_error(
            &notify::Error::generic("symbolic link loop").add_path(PathBuf::from("/etc/loop"))
        ));
        assert!(!is_ignorable_watch_error(&notify::Error::new(
            notify::ErrorKind::MaxFilesWatch
        )));
        assert!(!is_ignorable_watch_error(&notify::Error::generic(
            "watcher backend failed"
        )));
    }
}
