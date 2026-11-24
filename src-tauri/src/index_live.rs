//! Live filesystem watching and automatic background catch-up sync for the Dust Index.

use crate::live::{
    self, LiveConfig, build_excludes, is_ignored, reconcile_dirs, target_dir_for_event,
};
use crate::state::{AppState, IndexData, IndexStatus};
use crossbeam_channel::{RecvTimeoutError, bounded};
use dustbunny_core::index::{IndexMeta, IndexStore, meta_from_outcome};
use dustbunny_core::scan::{ScanRequest, ScanStatus, prepare_scan, run_scan};
use dustbunny_core::store::SnapshotTotals;
use dustbunny_core::tree::Tree;
use dustbunny_core::{Error, now_rfc3339};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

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

fn persist_index(state: &AppState) -> Result<(), Error> {
    let Some(data) = state.index.lock().ok().and_then(|slot| slot.clone()) else {
        state.index_dirty.store(false, Ordering::Release);
        return Ok(());
    };
    let index_store = IndexStore::open(&state.store.paths.root)?;
    let Some(mut meta) = index_store.meta()? else {
        state.index_dirty.store(false, Ordering::Release);
        return Ok(());
    };
    let tree = data
        .tree
        .read()
        .map_err(|_| Error::internal("index tree lock poisoned"))?;
    meta.totals = totals_from_tree(&tree);
    meta.updated_at = state
        .index_status()
        .updated_at
        .or_else(|| Some(now_rfc3339()));
    index_store.save(&meta, &tree)?;
    state.index_dirty.store(false, Ordering::Release);
    Ok(())
}

fn set_live_state(app: &AppHandle, state: &AppState, live_state: &str) {
    let mut status = state.index_status();
    if status.live_state == live_state {
        return;
    }
    status.live_state = live_state.to_owned();
    state.set_index_status(status.clone());
    let _ = app.emit("index-status", status);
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

pub fn start_on_launch(app: AppHandle) {
    let state = app.state::<AppState>();
    let settings = state.settings();
    if !settings.index_auto_sync {
        set_live_state(&app, &state, "off");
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
                    let state = app_handle.state::<AppState>();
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

pub fn start(app: AppHandle) {
    let state = app.state::<AppState>();
    stop(&state, false);
    if !state.settings().index_auto_sync {
        set_live_state(&app, &state, "off");
        return;
    }
    if state.index_status().state != "ready" {
        return;
    }
    let Ok(index_store) = IndexStore::open(&state.store.paths.root) else {
        return;
    };
    let Ok(Some(meta)) = index_store.meta() else {
        set_live_state(&app, &state, "off");
        return;
    };
    if meta.roots.is_empty() {
        set_live_state(&app, &state, "off");
        return;
    }
    let config = live::config_from_roots(&meta.roots, meta.options.clone());
    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.index_live_stop.lock() {
        *slot = Some(Arc::clone(&stop_flag));
    }
    let app_handle = app.clone();
    let thread_stop = Arc::clone(&stop_flag);
    let spawned = std::thread::Builder::new()
        .name("dustbunny-index-live".to_owned())
        .spawn(move || {
            if let Err(err) = run(app_handle.clone(), config, thread_stop) {
                tracing::warn!(?err, "Dust Index live watcher stopped");
                let state = app_handle.state::<AppState>();
                if state.index_status().state == "ready" && state.settings().index_auto_sync {
                    set_live_state(&app_handle, &state, "out_of_sync");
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
            if let Ok(mut slot) = state.index_live_stop.lock() {
                *slot = None;
            }
            set_live_state(&app, &state, "out_of_sync");
        }
    }
}

fn run(app: AppHandle, config: LiveConfig, stop: Arc<AtomicBool>) -> Result<(), Error> {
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
        let state = app.state::<AppState>();
        if state.index_status().state == "ready" {
            set_live_state(&app, &state, "watching");
        }
    }

    let excludes = build_excludes(&config.options.exclude_patterns);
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
        match rx.recv_timeout(Duration::from_millis(250)) {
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
            let state = app.state::<AppState>();
            if state.index_status().state == "ready" {
                set_live_state(&app, &state, "out_of_sync");
            }
        }

        let due = !pending.is_empty()
            && (last_event.elapsed() >= EVENT_DEBOUNCE || last_process.elapsed() >= EVENT_MAX_WAIT);
        if due {
            let dirs: Vec<PathBuf> = pending.drain().collect();
            let state = app.state::<AppState>();
            if state.index_status().state != "ready" || state.index_busy.load(Ordering::Acquire) {
                last_process = Instant::now();
                continue;
            }
            let data = match ensure_loaded(&state) {
                Ok(data) => data,
                Err(err) => {
                    tracing::debug!(?err, "cannot load Dust Index for live sync");
                    set_live_state(&app, &state, "out_of_sync");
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
                    let _ = app.emit("index-status", status);
                }
            }
            last_process = Instant::now();
        }

        let state = app.state::<AppState>();
        let persist_due = state.index_dirty.load(Ordering::Acquire)
            && !state.index_busy.load(Ordering::Acquire)
            && ((last_persist.elapsed() >= PERSIST_INTERVAL
                && last_event.elapsed() >= PERSIST_QUIET)
                || last_persist.elapsed() >= PERSIST_MAX_INTERVAL);
        if persist_due {
            if let Err(err) = persist_index(&state) {
                tracing::debug!(?err, "cannot persist live Dust Index changes");
            }
            last_persist = Instant::now();
        }
    }

    drop(watcher);
    let state = app.state::<AppState>();
    if state.index_dirty.load(Ordering::Acquire)
        && state.index_status().state == "ready"
        && !state.index_busy.load(Ordering::Acquire)
        && let Err(err) = persist_index(&state)
    {
        tracing::debug!(?err, "cannot flush Dust Index changes on watcher stop");
    }
    Ok(())
}

fn sync_in_background(app: AppHandle) {
    let state = app.state::<AppState>();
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

    stop(&state, false);
    set_live_state(&app, &state, "syncing");

    let mut options = settings.to_scan_options();
    options.live_updates = false;
    options.exclude_app_data = true;

    let prepared = match prepare_scan(ScanRequest { roots, options }) {
        Ok(prepared) => Arc::new(prepared),
        Err(err) => {
            tracing::warn!(?err, "cannot prepare background Dust Index sync");
            state.index_busy.store(false, Ordering::Release);
            set_live_state(&app, &state, "out_of_sync");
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
                    let _ = app.emit("index-status", status);
                    if state.settings().index_auto_sync {
                        start(app);
                    }
                }
                Err(err) => {
                    tracing::warn!(?err, "cannot save background Dust Index sync");
                    state.index_busy.store(false, Ordering::Release);
                    set_live_state(&app, &state, "out_of_sync");
                }
            }
        }
        Err(err) => {
            tracing::warn!(?err, "background Dust Index sync failed");
            state.index_busy.store(false, Ordering::Release);
            set_live_state(&app, &state, "out_of_sync");
        }
    }
}

pub fn remove_paths_from_tree(tree: &mut Tree, paths: &[PathBuf]) -> bool {
    let mut removed_any = false;
    for path in paths {
        let Some(node_id) = tree.find_by_path(path) else {
            continue;
        };
        if tree
            .nodes
            .get(node_id as usize)
            .is_some_and(|node| !node.dead)
        {
            tree.remove_subtree(node_id);
            removed_any = true;
        }
    }
    removed_any
}

pub fn apply_cleanup_removals(app: &AppHandle, removed_paths: &[PathBuf]) {
    if removed_paths.is_empty() {
        return;
    }
    let state = app.state::<AppState>();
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
        let _ = app.emit("index-status", status.clone());
        if status.live_state == "off"
            && !state.index_busy.load(Ordering::Acquire)
            && let Err(err) = persist_index(&state)
        {
            tracing::debug!(?err, "cannot persist Dust Index after cleanup");
        }
    }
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
        let root = fs::canonicalize(&root).unwrap();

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
