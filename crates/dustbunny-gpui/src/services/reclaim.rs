use super::cleanup::{append_pro_cleanup_journal, cleanup_scope_roots};
use super::state::{AppState, ScanView};
use super::{ApiError, ApiResult, Event, Services};
use dustbunny_core::tree::NodeId;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type ResolvedReclaimNodes = (Vec<(NodeId, PathBuf)>, Vec<PathBuf>);

fn resolve_reclaim_nodes(
    view: &Arc<ScanView>,
    node_ids: &[NodeId],
) -> ApiResult<ResolvedReclaimNodes> {
    if view.is_remote() {
        return Err(ApiError {
            code: "remote_read_only".to_owned(),
            message: "Remote scans are read-only.".to_owned(),
        });
    }
    let scan_roots = cleanup_scope_roots(view);
    let tree = view
        .tree
        .read()
        .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
    let mut resolved = Vec::with_capacity(node_ids.len());
    for &id in node_ids {
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        resolved.push((id, tree.path(id)));
    }
    Ok((resolved, scan_roots))
}

fn reconcile_reclaim_removed(
    app: &Services,
    state: &AppState,
    view: &Arc<ScanView>,
    nodes: &[(NodeId, PathBuf)],
) {
    let gone: Vec<NodeId> = nodes
        .iter()
        .filter(|(_, path)| std::fs::symlink_metadata(path).is_err())
        .map(|(id, _)| *id)
        .collect();
    if gone.is_empty() {
        return;
    }
    if let Ok(mut tree) = view.tree.write() {
        let before = (tree.total_allocated, tree.total_files, tree.total_dirs);
        tree.remove_nodes(&gone);
        let removed = (before.1.saturating_sub(tree.total_files)
            + before.2.saturating_sub(tree.total_dirs)) as u64;
        if removed > 0 || tree.total_allocated != before.0 {
            let mut live = view.live();
            live.removed = live.removed.saturating_add(removed);
            live.net_allocated = live
                .net_allocated
                .saturating_add(tree.total_allocated as i64 - before.0 as i64);
            live.updated_at = Some(dustbunny_core::now_rfc3339());
            view.set_live(live);
        }
    }
    view.bump_revision();
    state.invalidate_cleanup_caches();
    app.emit(Event::ScanUpdated {
        scan_id: view.id.clone(),
    });
}

pub fn reclaim_offload(
    app: &Services,
    scan_id: String,
    node_ids: Vec<NodeId>,
    dest_dir: String,
    trash_originals: bool,
) -> ApiResult<dustbunny_core::reclaim::ReclaimResult> {
    let op_id = uuid::Uuid::now_v7().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state: &AppState = app;
        if let Ok(mut map) = state.reclaim_cancels.lock() {
            map.insert(op_id.clone(), Arc::clone(&cancel));
        }
    }
    let cleanup_op = op_id.clone();
    let app_for_cleanup = app.clone();
    let res = {
        let state: &AppState = app;
        let view = state.get_or_load(&scan_id)?;
        let (nodes, scan_roots) = resolve_reclaim_nodes(&view, &node_ids)?;
        let sources: Vec<PathBuf> = nodes.iter().map(|(_, p)| p.clone()).collect();
        let data_dir = state.store.paths.root.clone();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .iter()
            .map(PathBuf::from)
            .collect();
        let progress_app = app.clone();
        let result = dustbunny_core::reclaim::offload_paths(
            &op_id,
            &sources,
            Path::new(&dest_dir),
            &scan_roots,
            &data_dir,
            &user_protected,
            trash_originals,
            &cancel,
            move |progress| {
                progress_app.emit(Event::ReclaimProgress(progress));
            },
        )?;
        if result.trashed_originals {
            reconcile_reclaim_removed(app, state, &view, &nodes);
            let _ = append_pro_cleanup_journal(
                &data_dir,
                "offload",
                "reclaim_offload",
                nodes.len(),
                0,
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
        }
        Ok(result)
    };
    if let Ok(mut map) = app_for_cleanup.reclaim_cancels.lock() {
        map.remove(&cleanup_op);
    }
    res
}

pub fn reclaim_archive(
    app: &Services,
    scan_id: String,
    node_ids: Vec<NodeId>,
    dest_path: String,
    format: dustbunny_core::reclaim::ArchiveFormat,
    trash_originals: bool,
) -> ApiResult<dustbunny_core::reclaim::ReclaimResult> {
    let op_id = uuid::Uuid::now_v7().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state: &AppState = app;
        if let Ok(mut map) = state.reclaim_cancels.lock() {
            map.insert(op_id.clone(), Arc::clone(&cancel));
        }
    }
    let cleanup_op = op_id.clone();
    let app_for_cleanup = app.clone();
    let res = {
        let state: &AppState = app;
        let view = state.get_or_load(&scan_id)?;
        let (nodes, scan_roots) = resolve_reclaim_nodes(&view, &node_ids)?;
        let sources: Vec<PathBuf> = nodes.iter().map(|(_, p)| p.clone()).collect();
        let data_dir = state.store.paths.root.clone();
        let user_protected: Vec<PathBuf> = state
            .settings()
            .protect_user_paths
            .iter()
            .map(PathBuf::from)
            .collect();
        let progress_app = app.clone();
        let result = dustbunny_core::reclaim::archive_paths(
            &op_id,
            &sources,
            Path::new(&dest_path),
            format,
            &scan_roots,
            &data_dir,
            &user_protected,
            trash_originals,
            &cancel,
            move |progress| {
                progress_app.emit(Event::ReclaimProgress(progress));
            },
        )?;
        if result.trashed_originals {
            reconcile_reclaim_removed(app, state, &view, &nodes);
            let _ = append_pro_cleanup_journal(
                &data_dir,
                "archive",
                "reclaim_archive",
                nodes.len(),
                0,
                result.bytes_reclaimed,
                &dustbunny_core::now_rfc3339(),
            );
        }
        Ok(result)
    };
    if let Ok(mut map) = app_for_cleanup.reclaim_cancels.lock() {
        map.remove(&cleanup_op);
    }
    res
}

pub fn reclaim_evict_cloud(
    app: &Services,
    scan_id: String,
    node_ids: Vec<NodeId>,
) -> ApiResult<dustbunny_core::reclaim::ReclaimResult> {
    let op_id = uuid::Uuid::now_v7().to_string();
    let state: &AppState = app;
    let view = state.get_or_load(&scan_id)?;
    let (nodes, scan_roots) = resolve_reclaim_nodes(&view, &node_ids)?;
    let paths: Vec<PathBuf> = nodes.iter().map(|(_, p)| p.clone()).collect();
    let data_dir = state.store.paths.root.clone();
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .iter()
        .map(PathBuf::from)
        .collect();
    let result = dustbunny_core::reclaim::evict_cloud_paths(
        &op_id,
        &paths,
        &scan_roots,
        &data_dir,
        &user_protected,
    )?;
    if result.bytes_reclaimed > 0 {
        view.bump_revision();
        state.invalidate_cleanup_caches();
        app.emit(Event::ScanUpdated {
            scan_id: view.id.clone(),
        });
        let _ = append_pro_cleanup_journal(
            &data_dir,
            "evict",
            "cloud_local_copies",
            nodes.len().saturating_sub(result.warnings.len()),
            result.warnings.len(),
            result.bytes_reclaimed,
            &dustbunny_core::now_rfc3339(),
        );
    }
    Ok(result)
}

pub fn reclaim_cancel(state: &AppState, op_id: String) -> ApiResult<bool> {
    if let Ok(map) = state.reclaim_cancels.lock()
        && let Some(flag) = map.get(&op_id)
    {
        flag.store(true, Ordering::Relaxed);
        return Ok(true);
    }
    Ok(false)
}
