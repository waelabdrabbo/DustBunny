//! The Dust Index: building it, searching it, and keeping it in step with the
//! disk while the app runs.

use super::live::{
    self, LiveConfig, build_excludes_for_roots, is_ignored, reconcile_dirs, target_dir_for_event,
};
use super::state::AppState;
use super::{ApiError, ApiResult, Event, Services};
use crossbeam_channel::{RecvTimeoutError, bounded};
use dustbunny_core::coverage::RootCoverage;
use dustbunny_core::index::{
    IndexMeta, IndexStore, compacted, meta_from_outcome, needs_compaction,
};
use dustbunny_core::scan::{ScanProgress, ScanRequest, ScanStatus, prepare_scan, run_scan};
use dustbunny_core::store::{SnapshotTotals, encode_tree};
use dustbunny_core::tree::{NodeId, Tree};
use dustbunny_core::{Error, now_rfc3339};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[derive(Clone, Debug)]
pub struct IndexStatus {
    pub state: String,
    pub enabled: bool,
    pub built_at: Option<String>,
    pub updated_at: Option<String>,
    pub live_state: String,
    pub roots: Vec<RootCoverage>,
    pub totals: Option<SnapshotTotals>,
    pub progress: Option<ScanProgress>,
    pub error: Option<String>,
}

impl IndexStatus {
    /// The status the saved index gives before anything has loaded its tree.
    pub(super) fn stored(data_root: &std::path::Path, enabled: bool) -> Self {
        match IndexStore::open(data_root).and_then(|index| index.meta()) {
            Ok(Some(meta)) => Self {
                state: "ready".to_owned(),
                updated_at: meta
                    .updated_at
                    .clone()
                    .or_else(|| Some(meta.built_at.clone())),
                built_at: Some(meta.built_at),
                roots: meta.roots,
                totals: Some(meta.totals),
                ..Self::empty(enabled)
            },
            _ => Self::empty(enabled),
        }
    }

    pub fn empty(enabled: bool) -> Self {
        Self {
            state: "empty".to_owned(),
            enabled,
            built_at: None,
            updated_at: None,
            live_state: "off".to_owned(),
            roots: Vec::new(),
            totals: None,
            progress: None,
            error: None,
        }
    }
}

pub struct IndexData {
    pub tree: Arc<RwLock<Tree>>,
}

fn building_status() -> IndexStatus {
    IndexStatus {
        state: "building".to_owned(),
        ..IndexStatus::empty(true)
    }
}

const AUTO_SYNC_CATCHUP_HOURS: i64 = 24;
const STARTUP_SYNC_DELAY: Duration = Duration::from_secs(5);
const EVENT_DEBOUNCE: Duration = Duration::from_millis(1_000);
const EVENT_MAX_WAIT: Duration = Duration::from_secs(3);
const PERSIST_INTERVAL: Duration = Duration::from_secs(300);
const PERSIST_QUIET: Duration = Duration::from_secs(5);
const PERSIST_MAX_INTERVAL: Duration = Duration::from_secs(600);

fn totals_from_tree(tree: &Tree) -> SnapshotTotals {
    SnapshotTotals {
        logical: tree.total_logical,
        allocated: tree.total_allocated,
        files: tree.total_files,
        dirs: tree.total_dirs,
    }
}

pub fn ensure_loaded(state: &AppState) -> Result<Arc<IndexData>, Error> {
    if let Some(data) = state.index.lock().ok().and_then(|slot| slot.clone()) {
        return Ok(data);
    }
    let _load_guard = state
        .index_load_lock
        .lock()
        .map_err(|_| Error::internal("index load lock poisoned"))?;
    if let Some(data) = state.index.lock().ok().and_then(|slot| slot.clone()) {
        return Ok(data);
    }
    let index_store = IndexStore::open(&state.store.paths.root)?;
    let _meta = index_store
        .meta()?
        .ok_or_else(|| Error::NotFound("the Dust Index has not been built".to_owned()))?;
    let tree = index_store
        .load_tree()?
        .ok_or_else(|| Error::NotFound("the Dust Index tree is missing".to_owned()))?;
    let data = Arc::new(IndexData {
        tree: Arc::new(std::sync::RwLock::new(tree)),
    });
    if let Ok(mut slot) = state.index.lock() {
        *slot = Some(Arc::clone(&data));
    }
    Ok(data)
}

/// Serializes saves of the live index: the watcher, a scheduled flush and the
/// exit flush all write the same files.
static PERSIST_LOCK: Mutex<()> = Mutex::new(());

/// Set while a background flush is waiting to run.
static FLUSH_SCHEDULED: AtomicBool = AtomicBool::new(false);

/// Write the live index to disk. The tree is serialized under its read lock,
/// dropping dead nodes when there are many, and compressed and synced after
/// the lock is released. A change made meanwhile marks the index dirty again.
fn persist_index(state: &AppState) -> Result<(), Error> {
    let _persisting = PERSIST_LOCK
        .lock()
        .map_err(|_| Error::internal("index persist lock poisoned"))?;
    let Some(data) = state.index.lock().ok().and_then(|slot| slot.clone()) else {
        state.index_dirty.store(false, Ordering::Release);
        return Ok(());
    };
    let index_store = IndexStore::open(&state.store.paths.root)?;
    let Some(mut meta) = index_store.meta()? else {
        state.index_dirty.store(false, Ordering::Release);
        return Ok(());
    };
    let encoded = {
        let tree = data
            .tree
            .read()
            .map_err(|_| Error::internal("index tree lock poisoned"))?;
        state.index_dirty.store(false, Ordering::Release);
        meta.totals = totals_from_tree(&tree);
        if needs_compaction(&tree) {
            encode_tree(&compacted(&tree))
        } else {
            encode_tree(&tree)
        }
    };
    meta.updated_at = state
        .index_status()
        .updated_at
        .or_else(|| Some(now_rfc3339()));
    let saved = encoded.and_then(|encoded| index_store.save_encoded(&meta, &encoded));
    if saved.is_err() {
        state.index_dirty.store(true, Ordering::Release);
    }
    saved
}

/// Flush the index from a background thread once changes have been quiet for
/// a moment, for a change made while no watcher runs to flush it.
fn schedule_flush(app: &Services) {
    if FLUSH_SCHEDULED.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("dustbunny-index-flush".to_owned())
        .spawn(move || {
            std::thread::sleep(PERSIST_QUIET);
            let state: &AppState = &app;
            while state.index_busy.load(Ordering::Acquire) {
                std::thread::sleep(PERSIST_QUIET);
            }
            FLUSH_SCHEDULED.store(false, Ordering::Release);
            if state.index_dirty.load(Ordering::Acquire)
                && state.index_status().state == "ready"
                && let Err(err) = persist_index(state)
            {
                tracing::debug!(?err, "cannot persist Dust Index changes");
            }
        });
    if spawned.is_err() {
        FLUSH_SCHEDULED.store(false, Ordering::Release);
    }
}

fn set_live_state(app: &Services, state: &AppState, live_state: &str) {
    let mut status = state.index_status();
    if status.live_state == live_state {
        return;
    }
    status.live_state = live_state.to_owned();
    state.set_index_status(status.clone());
    app.emit(Event::IndexStatus(Box::new(status)));
}

fn is_e2e_fixture_mode() -> bool {
    std::env::var_os("DUSTBUNNY_E2E_SOCKET").is_some()
        || std::env::var_os("DUSTBUNNY_KEEP_TREES").is_some()
}

pub fn needs_background_sync(meta: &IndexMeta, now: OffsetDateTime) -> bool {
    if meta.status != ScanStatus::Complete {
        return true;
    }
    let stamp = meta.updated_at.as_deref().unwrap_or(&meta.built_at);
    let Ok(parsed) = OffsetDateTime::parse(stamp, &Rfc3339) else {
        return true;
    };
    (now - parsed).whole_hours() >= AUTO_SYNC_CATCHUP_HOURS
}

pub fn start_on_launch(app: Services) {
    let state: &AppState = &app;
    let settings = state.settings();
    if !settings.index_auto_sync {
        set_live_state(&app, state, "off");
        return;
    }
    let Ok(index_store) = IndexStore::open(&state.store.paths.root) else {
        return;
    };
    let Ok(Some(meta)) = index_store.meta() else {
        return;
    };
    if !is_e2e_fixture_mode() && needs_background_sync(&meta, OffsetDateTime::now_utc()) {
        let app_handle = app.clone();
        let _ = std::thread::Builder::new()
            .name("dustbunny-index-auto-sync".to_owned())
            .spawn(move || {
                let deadline = Instant::now() + STARTUP_SYNC_DELAY;
                while Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(250));
                    let state: &AppState = &app_handle;
                    if !state.settings().index_auto_sync {
                        return;
                    }
                    if state.index_status().state != "ready" {
                        return;
                    }
                }
                sync_in_background(app_handle);
            });
    }
    start(app);
}

pub fn stop(state: &AppState, wait: bool) {
    if let Ok(mut slot) = state.index_live_stop.lock()
        && let Some(stop) = slot.take()
    {
        stop.store(true, Ordering::Relaxed);
    }
    let handle = state
        .index_live_thread
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if wait && let Some(handle) = handle {
        let _ = handle.join();
    }
}

pub fn shutdown(state: &AppState) {
    if let Ok(slot) = state.index_cancel.lock()
        && let Some(cancel) = slot.as_ref()
    {
        cancel.store(true, Ordering::Relaxed);
    }
    stop(state, true);
    if state.index_dirty.load(Ordering::Acquire)
        && let Err(err) = persist_index(state)
    {
        tracing::warn!(?err, "cannot flush Dust Index on exit");
    }
}

pub fn start(app: Services) {
    let state: &AppState = &app;
    stop(state, false);
    if !state.settings().index_auto_sync {
        set_live_state(&app, state, "off");
        return;
    }
    if state.index_status().state != "ready" {
        return;
    }
    let Ok(index_store) = IndexStore::open(&state.store.paths.root) else {
        return;
    };
    let Ok(Some(meta)) = index_store.meta() else {
        set_live_state(&app, state, "off");
        return;
    };
    if meta.roots.is_empty() {
        set_live_state(&app, state, "off");
        return;
    }
    let config = live::config_from_roots(&meta.roots, meta.options.clone());
    let generation = state.index_live_generation.begin();
    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.index_live_stop.lock() {
        *slot = Some(Arc::clone(&stop_flag));
    }
    let app_handle = app.clone();
    let thread_stop = Arc::clone(&stop_flag);
    let spawned = std::thread::Builder::new()
        .name("dustbunny-index-live".to_owned())
        .spawn(move || {
            if let Err(err) = run(app_handle.clone(), config, thread_stop, generation) {
                tracing::warn!(?err, "Dust Index live watcher stopped");
                let state: &AppState = &app_handle;
                if state.index_live_generation.is_current(generation)
                    && state.index_status().state == "ready"
                    && state.settings().index_auto_sync
                {
                    set_live_state(&app_handle, state, "out_of_sync");
                }
            }
        });
    match spawned {
        Ok(handle) => {
            if let Ok(mut slot) = state.index_live_thread.lock() {
                *slot = Some(handle);
            }
        }
        Err(err) => {
            tracing::warn!(?err, "cannot spawn Dust Index live watcher");
            if state.index_live_generation.is_current(generation) {
                if let Ok(mut slot) = state.index_live_stop.lock() {
                    *slot = None;
                }
                set_live_state(&app, state, "out_of_sync");
            }
        }
    }
}

fn run(
    app: Services,
    config: LiveConfig,
    stop: Arc<AtomicBool>,
    generation: u64,
) -> Result<(), Error> {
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
                    if super::live::is_ignorable_watch_error(&err) {
                        tracing::debug!(?err, "ignoring non-fatal index watch walk error");
                        return;
                    }
                    if let Ok(mut slot) = callback_error.lock() {
                        *slot = Some(err.to_string());
                    }
                }
            }
            let _ = tx.try_send(());
        })
        .map_err(|err| Error::internal(format!("cannot create index watcher: {err}")))?;

    for (root, _) in &config.roots {
        if !root.exists() {
            continue;
        }
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|err| Error::internal(format!("cannot watch {}: {err}", root.display())))?;
    }

    {
        let state: &AppState = &app;
        if state.index_live_generation.is_current(generation)
            && state.index_status().state == "ready"
        {
            set_live_state(&app, state, "watching");
        }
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
    let mut last_persist = Instant::now();

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let wait = if pending.is_empty() {
            live::IDLE_WAKE
        } else {
            EVENT_DEBOUNCE
                .saturating_sub(last_event.elapsed())
                .min(EVENT_MAX_WAIT.saturating_sub(last_process.elapsed()))
                .clamp(Duration::from_millis(10), live::IDLE_WAKE)
        };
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
                    if let Some(dir) = target_dir_for_event(path.as_path(), &roots) {
                        pending.insert(dir);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if let Some(error) = watcher_error.lock().ok().and_then(|mut slot| slot.take()) {
            tracing::warn!(%error, "Dust Index watcher reported an error");
            let state: &AppState = &app;
            if state.index_status().state == "ready" {
                set_live_state(&app, state, "out_of_sync");
            }
        }

        let due = !pending.is_empty()
            && (last_event.elapsed() >= EVENT_DEBOUNCE || last_process.elapsed() >= EVENT_MAX_WAIT);
        if due {
            let dirs: Vec<PathBuf> = pending.drain().collect();
            let state: &AppState = &app;
            if state.index_status().state != "ready" || state.index_busy.load(Ordering::Acquire) {
                last_process = Instant::now();
                continue;
            }
            let data = match ensure_loaded(state) {
                Ok(data) => data,
                Err(err) => {
                    tracing::debug!(?err, "cannot load Dust Index for live sync");
                    set_live_state(&app, state, "out_of_sync");
                    last_process = Instant::now();
                    continue;
                }
            };
            let stats = reconcile_dirs(
                &data.tree,
                dirs,
                &config,
                &excludes,
                app_data.as_deref(),
                &stop,
            )?;
            if stats.has_changes() || stats.errors {
                let totals = data.tree.read().ok().map(|tree| totals_from_tree(&tree));
                if stats.has_changes() {
                    state.index_dirty.store(true, Ordering::Release);
                }
                let mut status = state.index_status();
                if status.state == "ready" && !state.index_busy.load(Ordering::Acquire) {
                    if let Some(totals) = totals {
                        status.totals = Some(totals);
                    }
                    if stats.has_changes() {
                        status.updated_at = Some(now_rfc3339());
                    }
                    status.live_state = if stats.errors {
                        "out_of_sync".to_owned()
                    } else {
                        "watching".to_owned()
                    };
                    state.set_index_status(status.clone());
                    app.emit(Event::IndexStatus(Box::new(status)));
                }
            }
            last_process = Instant::now();
        }

        let state: &AppState = &app;
        let persist_due = state.index_dirty.load(Ordering::Acquire)
            && !state.index_busy.load(Ordering::Acquire)
            && ((last_persist.elapsed() >= PERSIST_INTERVAL
                && last_event.elapsed() >= PERSIST_QUIET)
                || last_persist.elapsed() >= PERSIST_MAX_INTERVAL);
        if persist_due {
            if let Err(err) = persist_index(state) {
                tracing::debug!(?err, "cannot persist live Dust Index changes");
            }
            last_persist = Instant::now();
        }
    }

    drop(watcher);
    let state: &AppState = &app;
    if !state.index_live_generation.is_current(generation) {
        return Ok(());
    }
    if state.index_dirty.load(Ordering::Acquire)
        && state.index_status().state == "ready"
        && !state.index_busy.load(Ordering::Acquire)
        && let Err(err) = persist_index(state)
    {
        tracing::debug!(?err, "cannot flush Dust Index changes on watcher stop");
    }
    Ok(())
}

fn sync_in_background(app: Services) {
    let state: &AppState = &app;
    if state
        .index_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let settings = state.settings();
    if !settings.index_auto_sync || state.index_status().state != "ready" {
        state.index_busy.store(false, Ordering::Release);
        return;
    }

    let roots: Vec<PathBuf> = {
        let status = state.index_status();
        let from_status: Vec<PathBuf> = status
            .roots
            .iter()
            .map(|root| PathBuf::from(&root.display_path))
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        if from_status.is_empty() {
            settings
                .index_roots
                .iter()
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        } else {
            from_status
        }
    };
    if roots.is_empty() {
        state.index_busy.store(false, Ordering::Release);
        return;
    }

    stop(state, false);
    set_live_state(&app, state, "syncing");

    let options = settings.to_index_scan_options();

    let prepared = match prepare_scan(ScanRequest { roots, options }) {
        Ok(prepared) => Arc::new(prepared),
        Err(err) => {
            tracing::warn!(?err, "cannot prepare background Dust Index sync");
            state.index_busy.store(false, Ordering::Release);
            set_live_state(&app, state, "out_of_sync");
            return;
        }
    };

    if let Ok(mut slot) = state.index_cancel.lock() {
        *slot = Some(Arc::clone(&prepared.cancel));
    }
    let cancel = Arc::clone(&prepared.cancel);
    let outcome = run_scan(&prepared, |_| {});
    if let Ok(mut slot) = state.index_cancel.lock() {
        *slot = None;
    }

    if cancel.load(Ordering::Relaxed) {
        state.index_busy.store(false, Ordering::Release);
        if state.index_status().state == "ready" && state.settings().index_auto_sync {
            start(app);
        }
        return;
    }

    match outcome {
        Ok(outcome) => {
            let tree_arc = Arc::clone(&prepared.tree);
            let save_result = (|| -> Result<IndexMeta, Error> {
                let tree = tree_arc
                    .read()
                    .map_err(|_| Error::internal("index tree lock poisoned"))?;
                let totals = totals_from_tree(&tree);
                let meta = meta_from_outcome(
                    &outcome,
                    prepared.scope.roots.clone(),
                    prepared.options.clone(),
                    totals,
                );
                let index_store = IndexStore::open(&state.store.paths.root)?;
                index_store.save(&meta, &tree)?;
                Ok(meta)
            })();
            match save_result {
                Ok(meta) => {
                    if let Ok(mut slot) = state.index.lock() {
                        *slot = Some(Arc::new(IndexData { tree: tree_arc }));
                    }
                    state.index_dirty.store(false, Ordering::Release);
                    let status = IndexStatus {
                        state: "ready".to_owned(),
                        enabled: true,
                        built_at: Some(meta.built_at),
                        updated_at: meta.updated_at,
                        live_state: if state.settings().index_auto_sync {
                            "watching".to_owned()
                        } else {
                            "off".to_owned()
                        },
                        roots: meta.roots,
                        totals: Some(meta.totals),
                        progress: None,
                        error: None,
                    };
                    state.set_index_status(status.clone());
                    state.index_busy.store(false, Ordering::Release);
                    app.emit(Event::IndexStatus(Box::new(status)));
                    if state.settings().index_auto_sync {
                        start(app);
                    }
                }
                Err(err) => {
                    tracing::warn!(?err, "cannot save background Dust Index sync");
                    state.index_busy.store(false, Ordering::Release);
                    set_live_state(&app, state, "out_of_sync");
                }
            }
        }
        Err(err) => {
            tracing::warn!(?err, "background Dust Index sync failed");
            state.index_busy.store(false, Ordering::Release);
            set_live_state(&app, state, "out_of_sync");
        }
    }
}

pub fn remove_paths_from_tree(tree: &mut Tree, paths: &[PathBuf]) -> bool {
    let ids: Vec<NodeId> = paths
        .iter()
        .filter_map(|path| tree.find_by_path(path))
        .collect();
    tree.remove_nodes(&ids) > 0
}

pub fn apply_cleanup_removals(app: &Services, removed_paths: &[PathBuf]) {
    if removed_paths.is_empty() {
        return;
    }
    let state: &AppState = app;
    let Some(data) = state.index.lock().ok().and_then(|slot| slot.clone()) else {
        return;
    };
    let updated_totals = {
        let Ok(mut tree) = data.tree.write() else {
            return;
        };
        if !remove_paths_from_tree(&mut tree, removed_paths) {
            return;
        }
        totals_from_tree(&tree)
    };
    state.index_dirty.store(true, Ordering::Release);
    let mut status = state.index_status();
    if status.state == "ready" {
        status.totals = Some(updated_totals);
        status.updated_at = Some(now_rfc3339());
        state.set_index_status(status.clone());
        app.emit(Event::IndexStatus(Box::new(status.clone())));
        if status.live_state == "off" {
            schedule_flush(app);
        }
    }
}

enum IndexBuildAdoption {
    Adopted,
    Canceled,
}

/// Persist a finished index build and make it the readable index. A build the
/// user cancelled first leaves the previous index in place, so a rebuild that
/// stopped midway never replaces what search reads.
fn adopt_index_build(
    index_store: &IndexStore,
    index: &Mutex<Option<Arc<IndexData>>>,
    tree: &Arc<RwLock<Tree>>,
    meta: &IndexMeta,
    cancel: &AtomicBool,
) -> dustbunny_core::Result<IndexBuildAdoption> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(IndexBuildAdoption::Canceled);
    }
    {
        let guard = tree
            .read()
            .map_err(|_| dustbunny_core::Error::internal("index tree lock poisoned"))?;
        index_store.save(meta, &guard)?;
    }
    if let Ok(mut slot) = index.lock() {
        *slot = Some(Arc::new(IndexData {
            tree: Arc::clone(tree),
        }));
    }
    Ok(IndexBuildAdoption::Adopted)
}

/// The status of a rebuild that stopped before it replaced anything: the
/// previous index's figures stay, and the state says why it did not change.
fn canceled_index_status(previous: &IndexStatus) -> IndexStatus {
    IndexStatus {
        state: "canceled".to_owned(),
        enabled: true,
        built_at: previous.built_at.clone(),
        updated_at: previous.updated_at.clone(),
        live_state: "off".to_owned(),
        roots: previous.roots.clone(),
        totals: previous.totals.clone(),
        progress: None,
        error: None,
    }
}

pub fn index_build(app: &Services, roots: Option<Vec<String>>) -> ApiResult<IndexStatus> {
    let state: &AppState = app;
    if state.index_status().state == "building"
        || state
            .index_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
    {
        return Err(ApiError::from("the index is already building".to_owned()));
    }
    let release_busy = |state: &AppState| {
        state.index_busy.store(false, Ordering::Release);
    };
    let _claim = match state.index_build_lock.try_lock() {
        Ok(claim) => claim,
        Err(_) => {
            release_busy(state);
            return Err(ApiError::from("the index is already building".to_owned()));
        }
    };
    let mut settings = state.settings();
    let roots: Vec<PathBuf> = roots
        .unwrap_or_else(|| settings.index_roots.clone())
        .into_iter()
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    let roots = if roots.is_empty() {
        dustbunny_core::volumes::home_dir()
            .map(|home| vec![home])
            .unwrap_or_default()
    } else {
        roots
    };
    if roots.is_empty() {
        release_busy(state);
        return Err(ApiError::from(
            "choose at least one location for the index".to_owned(),
        ));
    }
    settings.index_enabled = true;
    settings.index_roots = roots
        .iter()
        .map(|root| root.display().to_string())
        .collect();
    let options = settings.to_index_scan_options();
    let prepared = match prepare_scan(ScanRequest { roots, options }) {
        Ok(prepared) => Arc::new(prepared),
        Err(err) => {
            release_busy(state);
            return Err(ApiError::from(err));
        }
    };
    if let Err(err) = state.update_settings(|current| {
        current.index_enabled = true;
        current.index_roots = settings.index_roots.clone();
    }) {
        release_busy(state);
        return Err(ApiError::from(err));
    }
    stop(state, false);
    let previous_status = state.index_status();
    let root_coverages = prepared.scope.roots.clone();
    let initial = IndexStatus {
        state: "building".to_owned(),
        enabled: true,
        built_at: None,
        updated_at: None,
        live_state: "off".to_owned(),
        roots: root_coverages.clone(),
        totals: None,
        progress: Some(prepared.progress_snapshot()),
        error: None,
    };
    state.set_index_status(initial.clone());
    if let Ok(mut slot) = state.index_cancel.lock() {
        *slot = Some(Arc::clone(&prepared.cancel));
    }
    let store = state.store.clone();
    let app_handle = app.clone();
    let prepared_for_thread = Arc::clone(&prepared);
    let cancel = Arc::clone(&prepared.cancel);
    let progress_roots = root_coverages;
    let spawned = std::thread::Builder::new()
        .name("dustbunny-index-build".to_owned())
        .spawn(move || {
            let progress_app = app_handle.clone();
            let outcome = run_scan(&prepared_for_thread, move |progress| {
                progress_app.emit(Event::IndexStatus(Box::new(IndexStatus {
                    roots: progress_roots.clone(),
                    progress: Some(progress.clone()),
                    ..building_status()
                })));
            });
            let state: &AppState = &app_handle;
            match outcome {
                Ok(outcome) => {
                    let tree_arc = Arc::clone(&prepared_for_thread.tree);
                    let totals = match tree_arc.read() {
                        Ok(tree) => SnapshotTotals {
                            logical: tree.total_logical,
                            allocated: tree.total_allocated,
                            files: tree.total_files,
                            dirs: tree.total_dirs,
                        },
                        Err(_) => {
                            let mut status = state.index_status();
                            status.state = "error".to_owned();
                            status.error = Some("index tree lock poisoned".to_owned());
                            status.progress = None;
                            status.live_state = "off".to_owned();
                            state.set_index_status(status.clone());
                            if let Ok(mut slot) = state.index_cancel.lock() {
                                *slot = None;
                            }
                            state.index_busy.store(false, Ordering::Release);
                            app_handle.emit(Event::IndexStatus(Box::new(status)));
                            return;
                        }
                    };
                    let meta = meta_from_outcome(
                        &outcome,
                        prepared_for_thread.scope.roots.clone(),
                        prepared_for_thread.options.clone(),
                        totals.clone(),
                    );
                    let index_store = match IndexStore::open(&store.paths.root) {
                        Ok(index_store) => index_store,
                        Err(err) => {
                            let mut status = state.index_status();
                            status.state = "error".to_owned();
                            status.error = Some(err.to_string());
                            status.progress = None;
                            status.live_state = "off".to_owned();
                            state.set_index_status(status.clone());
                            if let Ok(mut slot) = state.index_cancel.lock() {
                                *slot = None;
                            }
                            state.index_busy.store(false, Ordering::Release);
                            app_handle.emit(Event::IndexStatus(Box::new(status)));
                            return;
                        }
                    };
                    let status = match adopt_index_build(
                        &index_store,
                        &state.index,
                        &tree_arc,
                        &meta,
                        &cancel,
                    ) {
                        Ok(IndexBuildAdoption::Adopted) => {
                            state.index_dirty.store(false, Ordering::Release);
                            IndexStatus {
                                state: "ready".to_owned(),
                                enabled: true,
                                built_at: Some(meta.built_at.clone()),
                                updated_at: meta.updated_at.clone(),
                                live_state: "off".to_owned(),
                                roots: meta.roots.clone(),
                                totals: Some(meta.totals.clone()),
                                progress: None,
                                error: None,
                            }
                        }
                        Ok(IndexBuildAdoption::Canceled) => canceled_index_status(&previous_status),
                        Err(err) => {
                            let mut status = state.index_status();
                            status.state = "error".to_owned();
                            status.error = Some(err.to_string());
                            status.progress = None;
                            status.live_state = "off".to_owned();
                            status
                        }
                    };
                    let auto_sync = state.settings().index_auto_sync;
                    let ready = status.state == "ready";
                    state.set_index_status(status.clone());
                    if let Ok(mut slot) = state.index_cancel.lock() {
                        *slot = None;
                    }
                    state.index_busy.store(false, Ordering::Release);
                    app_handle.emit(Event::IndexStatus(Box::new(status)));
                    if ready && auto_sync {
                        start(app_handle);
                    }
                }
                Err(err) => {
                    let mut status = state.index_status();
                    status.state = "error".to_owned();
                    status.error = Some(err.to_string());
                    status.progress = None;
                    status.live_state = "off".to_owned();
                    state.set_index_status(status.clone());
                    if let Ok(mut slot) = state.index_cancel.lock() {
                        *slot = None;
                    }
                    state.index_busy.store(false, Ordering::Release);
                    app_handle.emit(Event::IndexStatus(Box::new(status)));
                }
            }
        });
    if let Err(err) = spawned {
        let message = format!("cannot start index build: {err}");
        let mut status = state.index_status();
        status.state = "error".to_owned();
        status.error = Some(message.clone());
        status.progress = None;
        status.live_state = "off".to_owned();
        state.set_index_status(status);
        if let Ok(mut slot) = state.index_cancel.lock() {
            *slot = None;
        }
        release_busy(state);
        return Err(ApiError::from(message));
    }
    Ok(initial)
}

pub fn index_clear(app: &Services) -> ApiResult<IndexStatus> {
    let state: &AppState = app;
    if state.index_status().state == "building" || state.index_busy.load(Ordering::Acquire) {
        return Err(ApiError::from("cancel the index build first".to_owned()));
    }
    stop(state, false);
    IndexStore::open(&state.store.paths.root)?.clear()?;
    if let Ok(mut slot) = state.index.lock() {
        *slot = None;
    }
    state.index_dirty.store(false, Ordering::Release);
    let status = IndexStatus::empty(state.settings().index_enabled);
    state.set_index_status(status.clone());
    app.emit(Event::IndexStatus(Box::new(status.clone())));
    Ok(status)
}

pub fn index_search(
    app: &Services,
    query: String,
    limit: Option<usize>,
) -> ApiResult<dustbunny_core::search::SearchResponse> {
    let state: &AppState = app;
    let limit = limit.unwrap_or(100).clamp(1, 500);
    let generation = state.index_search_generation.fetch_add(1, Ordering::AcqRel) + 1;
    let data = ensure_loaded(state)?;
    let tree = data
        .tree
        .read()
        .map_err(|_| ApiError::from("index tree lock poisoned".to_owned()))?;
    dustbunny_core::search::search_tree_until(&tree, &query, limit, false, &|| {
        state.index_search_generation.load(Ordering::Acquire) != generation
    })
    .ok_or_else(super::superseded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::scan::{ScanOptions, ScanRequest, prepare_scan, run_scan};
    use std::fs;
    use time::Duration as TimeDuration;

    fn sample_meta(built_at: OffsetDateTime, updated_at: Option<OffsetDateTime>) -> IndexMeta {
        IndexMeta {
            format: dustbunny_core::index::INDEX_FORMAT_VERSION,
            built_at: built_at.format(&Rfc3339).unwrap(),
            updated_at: updated_at.map(|ts| ts.format(&Rfc3339).unwrap()),
            roots: Vec::new(),
            totals: SnapshotTotals {
                logical: 0,
                allocated: 0,
                files: 0,
                dirs: 0,
            },
            options: ScanOptions::default(),
            duration_ms: 10,
            status: ScanStatus::Complete,
            coverage_completeness: 1.0,
            issue_count: 0,
        }
    }

    #[test]
    fn background_sync_triggers_after_catchup_window_or_incomplete_scan() {
        let now = OffsetDateTime::parse("2026-11-24T12:00:00Z", &Rfc3339).unwrap();

        let fresh = sample_meta(now - TimeDuration::hours(2), None);
        assert!(!needs_background_sync(&fresh, now));

        let aged = sample_meta(now - TimeDuration::hours(25), None);
        assert!(needs_background_sync(&aged, now));

        let live_synced = sample_meta(
            now - TimeDuration::days(10),
            Some(now - TimeDuration::hours(1)),
        );
        assert!(!needs_background_sync(&live_synced, now));

        let mut incomplete = sample_meta(now - TimeDuration::minutes(5), None);
        incomplete.status = ScanStatus::Canceled;
        assert!(needs_background_sync(&incomplete, now));
    }

    #[test]
    fn cleanup_removal_drops_deleted_paths_and_keeps_tree_consistent() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-index-cleanup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(root.join("keep.txt"), b"keep").unwrap();
        fs::write(root.join("drop.txt"), b"drop").unwrap();
        fs::write(root.join("nested/gone.txt"), b"gone").unwrap();
        let root = dustbunny_core::paths::strip_verbatim(&fs::canonicalize(&root).unwrap());

        let prepared = prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap();
        run_scan(&prepared, |_| {}).unwrap();
        let mut tree = prepared.tree.write().unwrap();
        assert_eq!(tree.total_files, 3);

        let changed = remove_paths_from_tree(
            &mut tree,
            &[
                root.join("drop.txt"),
                root.join("nested"),
                root.join("missing.txt"),
            ],
        );
        assert!(changed);
        assert_eq!(tree.total_files, 1);
        assert!(tree.find_by_path(&root.join("keep.txt")).is_some());
        assert!(tree.find_by_path(&root.join("drop.txt")).is_none());
        assert!(tree.find_by_path(&root.join("nested/gone.txt")).is_none());
        assert!(tree.ensure_consistent());

        assert!(!remove_paths_from_tree(&mut tree, &[root.join("drop.txt")]));
        let _ = fs::remove_dir_all(&root);
    }
}
