//! Live updates for a completed scan.
//!
//! The watcher coalesces filesystem events, re-lists only the affected
//! directories, and mutates the same tree the UI is reading. A batch emits one
//! event so the frontend can refresh layouts and ledgers without a rescan.

use crate::state::ScanView;
use crossbeam_channel::{RecvTimeoutError, unbounded};
use dustbunny_core::paths::{OsBytes, path_key};
use dustbunny_core::platform::{
    EntryKind, FLAG_PLACEHOLDER, FLAG_SPECIAL, FLAG_SYMLINK, crosses_filesystem, device_id,
    entry_kind, hidden_flag, is_cloud_placeholder, sized_meta,
};
use dustbunny_core::scan::{PreparedScan, ScanOptions};
use dustbunny_core::store::{SnapshotMeta, SnapshotStore, SnapshotTotals};
use dustbunny_core::tree::{NewEntry, NodeId, Tree};
use dustbunny_core::{Error, now_rfc3339};
use globset::{Glob, GlobSet, GlobSetBuilder};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Clone)]
pub struct LiveConfig {
    pub roots: Vec<(PathBuf, u64)>,
    pub options: ScanOptions,
}

pub fn config_from_prepared(prepared: &PreparedScan) -> LiveConfig {
    LiveConfig {
        roots: prepared
            .roots
            .iter()
            .map(|root| (root.path.clone(), root.device))
            .collect(),
        options: prepared.options.clone(),
    }
}

fn config_from_meta(meta: &SnapshotMeta) -> LiveConfig {
    let mut roots = Vec::new();
    for root in &meta.roots {
        let path = PathBuf::from(&root.display_path);
        let device = std::fs::symlink_metadata(&path)
            .map(|metadata| device_id(&metadata))
            .unwrap_or(0);
        roots.push((path, device));
    }
    LiveConfig {
        roots,
        options: meta.options.clone(),
    }
}

#[derive(Default, Clone)]
struct ChangeStats {
    added: u64,
    removed: u64,
    modified: u64,
    errors: bool,
}

impl ChangeStats {
    fn has_changes(&self) -> bool {
        self.added > 0 || self.removed > 0 || self.modified > 0
    }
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

    std::thread::Builder::new()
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
        })
        .map_err(|err| Error::internal(format!("cannot start live watcher: {err}")))?;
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
    let (tx, rx) = unbounded();
    let mut watcher: RecommendedWatcher = notify::recommended_watcher(move |event| {
        let _ = tx.send(event);
    })
    .map_err(|err| Error::internal(format!("cannot create filesystem watcher: {err}")))?;
    for (root, _) in &config.roots {
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|err| Error::internal(format!("cannot watch {}: {err}", root.display())))?;
    }

    let mut glob_builder = GlobSetBuilder::new();
    for pattern in &config.options.exclude_patterns {
        if let Ok(glob) = Glob::new(pattern) {
            glob_builder.add(glob);
        }
    }
    let excludes = glob_builder.build().unwrap_or_else(|_| GlobSet::empty());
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

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Ok(event)) => {
                last_event = Instant::now();
                for path in event.paths {
                    if is_ignored(path.as_path(), &roots, &excludes, app_data.as_deref()) {
                        continue;
                    }
                    let is_dir = path.is_dir();
                    let parent: Option<PathBuf> = match path.parent() {
                        Some(parent) => Some(parent.to_path_buf()),
                        None if is_dir => Some(path.clone()),
                        None => None,
                    };
                    if let Some(parent) = parent
                        && is_under_roots(&parent, &roots)
                    {
                        pending.insert(parent);
                    }
                }
            }
            Ok(Err(err)) => {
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
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        let due = !pending.is_empty()
            && (last_event.elapsed() >= Duration::from_millis(350)
                || last_process.elapsed() >= Duration::from_secs(2));
        if due {
            let dirs: Vec<PathBuf> = pending.drain().collect();
            let mut stats = ChangeStats::default();
            let before_alloc = view
                .tree
                .read()
                .map(|tree| tree.total_allocated)
                .unwrap_or(0);
            for dir in collapse_dirs(dirs) {
                let result = view.tree.write().map(|mut tree| {
                    refresh_dir(
                        &mut tree,
                        &dir,
                        &config,
                        &excludes,
                        app_data.as_deref(),
                        &roots,
                    )
                });
                match result {
                    Ok(Ok(change)) => {
                        stats.added += change.added;
                        stats.removed += change.removed;
                        stats.modified += change.modified;
                    }
                    Ok(Err(err)) => {
                        stats.errors = true;
                        tracing::debug!(?err, dir = %dir.display(), "live refresh failed");
                    }
                    Err(_) => return Err(Error::internal("scan tree lock poisoned")),
                }
            }
            let after_alloc = view
                .tree
                .read()
                .map(|tree| tree.total_allocated)
                .unwrap_or(before_alloc);
            let totals = view
                .tree
                .read()
                .map(|tree| SnapshotTotals {
                    logical: tree.total_logical,
                    allocated: tree.total_allocated,
                    files: tree.total_files,
                    dirs: tree.total_dirs,
                })
                .unwrap_or(SnapshotTotals {
                    logical: 0,
                    allocated: 0,
                    files: 0,
                    dirs: 0,
                });
            if stats.has_changes() || stats.errors {
                let mut live = view.live();
                live.enabled = true;
                live.state = if stats.errors {
                    "out_of_sync".to_owned()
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
                if last_persist.elapsed() >= Duration::from_secs(3) {
                    if let Ok(tree) = view.tree.read()
                        && let Err(err) = store.persist_live(&view.id, &tree, totals, &live)
                    {
                        tracing::debug!(?err, "cannot persist live scan tree");
                    }
                    last_persist = Instant::now();
                }
            }
            last_process = Instant::now();
        }
    }
    drop(watcher);
    let mut live = view.live();
    if live.state == "watching" || live.state == "out_of_sync" {
        live.state = "paused".to_owned();
        view.set_live(live);
    }
    Ok(())
}

fn is_under_roots(path: &Path, roots: &[(PathBuf, u64)]) -> bool {
    let key = path_key(path);
    roots.iter().any(|(root, _)| {
        let root_key = path_key(root);
        key == root_key || key.starts_with(&root_key)
    })
}

fn is_ignored(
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

fn refresh_dir(
    tree: &mut Tree,
    dir: &Path,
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
    let mut stats = ChangeStats::default();
    let root_device = roots
        .iter()
        .filter(|(root, _)| dir.starts_with(root))
        .max_by_key(|(root, _)| root.as_os_str().len())
        .map(|(_, device)| *device)
        .unwrap_or(0);
    let reader = match std::fs::read_dir(dir) {
        Ok(reader) => reader,
        Err(err) => {
            tree.set_denied(dir_id);
            return Err(Error::Io(err).with_path(dir));
        }
    };
    let mut current: Vec<(Vec<u8>, PathBuf, std::fs::Metadata, EntryKind)> = Vec::new();
    for entry in reader {
        let Ok(entry) = entry else {
            stats.errors = true;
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
                stats.errors = true;
                continue;
            }
        };
        let kind = entry_kind(metadata.file_type());
        if kind == EntryKind::Directory
            && !config.options.cross_filesystems
            && crosses_filesystem(root_device, &metadata)
        {
            continue;
        }
        current.push((name_bytes, path, metadata, kind));
    }

    let existing: Vec<NodeId> = tree
        .children(dir_id)
        .iter()
        .copied()
        .filter(|id| !tree.nodes[*id as usize].dead)
        .collect();
    for child in existing {
        let name = OsBytes::from(tree.name_bytes(child).to_vec()).0;
        if !current
            .iter()
            .any(|(current_name, _, _, _)| current_name == &name)
        {
            let node = tree.nodes[child as usize].clone();
            stats.removed += if node.kind == EntryKind::Directory {
                node.dir_count.saturating_sub(1) as u64 + node.file_count as u64
            } else {
                node.file_count as u64
            };
            tree.remove_subtree(child);
        }
    }

    for (name, path, metadata, kind) in current {
        let existing_id = tree.find_child(dir_id, &name);
        if let Some(existing_id) = existing_id {
            let existing_node = tree.nodes[existing_id as usize].clone();
            if existing_node.kind != kind {
                tree.remove_subtree(existing_id);
                stats.removed += existing_node.file_count as u64;
            } else if kind != EntryKind::Directory {
                let sized = sized_meta(&metadata, &path);
                let mtime = mtime_seconds(&metadata);
                if existing_node.size != sized.size
                    || existing_node.allocated != sized.allocated
                    || existing_node.mtime != mtime
                {
                    tree.update_file_metadata(existing_id, sized.size, sized.allocated, mtime);
                    stats.modified += 1;
                }
                continue;
            } else {
                continue;
            }
        }
        add_entry(
            tree, dir_id, &path, &name, &metadata, kind, config, excludes, app_data, roots,
            &mut stats, true,
        )?;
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
    let mut flags = hidden_flag(&String::from_utf8_lossy(name), metadata);
    let sized = sized_meta(metadata, path);
    let mut size = sized.size;
    let mut allocated = sized.allocated;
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
            }
        }
    }
    let Some(node_id) = tree.insert_entry(
        parent,
        NewEntry {
            name: name.to_vec(),
            kind,
            flags,
            size,
            allocated,
            mtime: mtime_seconds(metadata),
        },
    ) else {
        return Ok(());
    };
    stats.added += 1;
    if kind == EntryKind::Directory && recurse {
        let root_device = roots
            .iter()
            .filter(|(root, _)| path.starts_with(root))
            .max_by_key(|(root, _)| root.as_os_str().len())
            .map(|(_, device)| *device)
            .unwrap_or(0);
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
            let child_kind = entry_kind(child_meta.file_type());
            if child_kind == EntryKind::Directory
                && !config.options.cross_filesystems
                && crosses_filesystem(root_device, &child_meta)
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
