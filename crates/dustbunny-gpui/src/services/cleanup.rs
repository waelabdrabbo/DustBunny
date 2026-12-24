use super::state::{AppState, CleanupCache, ScanView};
use super::{ApiError, ApiResult, Event, Services};
use dustbunny_core::Error;
use dustbunny_core::cleanup::{
    CleanupActivity, CleanupCategory, CleanupJournalEntry, CleanupJournalPage, CleanupPlan,
    CleanupResult, CleanupScan, CleanupSummaryRecord, CleanupThresholds, CleanupValidator,
    DeleteProgress, RemovalOutline, SafetyLevel, TrashProgress, apply_structural_clutter,
    clear_summary, delete_paths_permanently_with_progress, journal_page_from_entries,
    plan_from_selection, read_journal_entries, removal_outline,
    scan_tree_for_cleanup_with_thresholds, select_plan_nodes, summarize_entries,
    trash_paths_with_progress, write_summary,
};
use dustbunny_core::duplicates::{prune_removed_members, structural_clutter};
use dustbunny_core::export::{ExportFormat, ExportStats, export_cleanup_report};
use dustbunny_core::settings::Settings;
use dustbunny_core::tree::NodeId;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug)]
pub struct CleanupSelection {
    pub node_id: u32,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
}

#[derive(Debug)]
pub struct CleanupPreviewRequest {
    pub scan_id: String,
    pub items: Vec<CleanupSelection>,
}

#[derive(Debug)]
pub struct CleanupExecuteRequest {
    pub token: String,
    pub permanent: bool,
    pub confirmed: bool,
}

pub fn cleanup_scan(app: &Services, scan_id: String) -> ApiResult<CleanupScan> {
    let state: &AppState = app;
    let view = state.get_or_load(&scan_id)?;
    if view.is_remote() {
        return Err(ApiError {
            code: "remote_read_only".to_owned(),
            message: "cleanup is not available for remote scans".to_owned(),
        });
    }
    if view.is_read_only_volume() {
        return Err(ApiError {
            code: "read_only_volume".to_owned(),
            message: "cleanup is not available for read-only volumes".to_owned(),
        });
    }
    let revision = view.revision();
    let (allocated, files) = {
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        (tree.total_allocated, tree.total_files)
    };
    if let Ok(slot) = state.cleanup_cache.lock()
        && let Some(cached) = slot.as_ref()
        && cached.scan_id == view.id
        && cached.revision == revision
        && cached.allocated == allocated
        && cached.files == files
    {
        return Ok(cached.scan.clone());
    }
    let thresholds = CleanupThresholds::from_settings(&state.settings());
    let environment = state.cleanup_environment();
    let scan = {
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let mut scan =
            scan_tree_for_cleanup_with_thresholds(&tree, &view.id, &environment, thresholds);
        let clutter = structural_clutter(&tree, view.status());
        apply_structural_clutter(&tree, &mut scan, clutter, &environment);
        scan
    };
    let scope = view
        .meta
        .lock()
        .ok()
        .and_then(|meta| {
            meta.as_ref().map(|meta| {
                meta.roots
                    .iter()
                    .map(|root| root.display_path.clone())
                    .collect()
            })
        })
        .unwrap_or_default();
    let record = CleanupSummaryRecord::from_scan(&scan, scope);
    if let Err(err) = write_summary(&cleanup_summary_path(state), &record) {
        tracing::warn!(?err, scan_id = %scan.scan_id, "cannot write cleanup summary");
    }
    if let Ok(mut slot) = state.cleanup_cache.lock() {
        *slot = Some(Arc::new(CleanupCache {
            scan_id: view.id.clone(),
            revision,
            allocated,
            files,
            scan: scan.clone(),
        }));
    }
    Ok(scan)
}

pub fn cleanup_export(
    app: &Services,
    scan_id: String,
    dest_path: String,
    format: ExportFormat,
) -> ApiResult<ExportStats> {
    let state: &AppState = app;
    let cached = state
        .cleanup_cache
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .filter(|cache| cache.scan_id == scan_id);
    let scan = if let Some(cache) = cached {
        cache.scan.clone()
    } else {
        let view = state.get_or_load(&scan_id)?;
        let thresholds = CleanupThresholds::from_settings(&state.settings());
        let environment = state.cleanup_environment();
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        scan_tree_for_cleanup_with_thresholds(&tree, &view.id, &environment, thresholds)
    };
    let file = std::fs::File::create(&dest_path).map_err(|err| ApiError::from(Error::Io(err)))?;
    export_cleanup_report(&scan, format, file, &dest_path).map_err(ApiError::from)
}

fn journal_entries(data_root: &Path) -> Vec<CleanupJournalEntry> {
    let path = data_root.join("cleanup").join("journal.jsonl");
    match std::fs::File::open(path) {
        Ok(file) => read_journal_entries(std::io::BufReader::new(file)),
        Err(_) => Vec::new(),
    }
}

fn scoped_journal(data_root: &Path, roots: &[String]) -> Vec<CleanupJournalEntry> {
    let roots: Vec<PathBuf> = roots
        .iter()
        .map(|root| root.trim())
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .collect();
    dustbunny_core::cleanup::filter_journal_entries(journal_entries(data_root), &roots)
}

pub fn cleanup_activity(app: &Services, roots: Option<Vec<String>>) -> ApiResult<CleanupActivity> {
    let state: &AppState = app;
    let entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
    Ok(summarize_entries(&entries))
}

pub fn cleanup_receipts(
    app: &Services,
    roots: Option<Vec<String>>,
) -> ApiResult<dustbunny_core::receipts::CleanupReceipts> {
    let state: &AppState = app;
    let entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
    let mut receipts = dustbunny_core::receipts::analyze(
        &entries,
        dustbunny_core::receipts::REFILL_LIMIT,
        dustbunny_core::receipts::MIN_REFILL_BYTES,
    );
    for candidate in &mut receipts.refills {
        candidate.present_now = std::path::Path::new(&candidate.path).exists();
    }
    Ok(receipts)
}

pub fn cleanup_journal(
    app: &Services,
    offset: Option<usize>,
    limit: Option<usize>,
    roots: Option<Vec<String>>,
) -> ApiResult<CleanupJournalPage> {
    let state: &AppState = app;
    let entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
    Ok(journal_page_from_entries(
        entries,
        offset.unwrap_or(0),
        limit.unwrap_or(30),
    ))
}

pub fn cleanup_journal_export(
    app: &Services,
    dest_path: String,
    format: ExportFormat,
    roots: Option<Vec<String>>,
) -> ApiResult<ExportStats> {
    use std::io::Write;
    let state: &AppState = app;
    let mut entries = scoped_journal(&state.store.paths.root, &roots.unwrap_or_default());
    entries.reverse();
    let mut out = Vec::new();
    match format {
        ExportFormat::Json => {
            serde_json::to_writer_pretty(&mut out, &entries)
                .map_err(|err| ApiError::from(err.to_string()))?;
            let _ = writeln!(out);
        }
        ExportFormat::Csv => {
            let _ = writeln!(out, "at,mode,category,removed,failed,bytes,paths");
            for entry in &entries {
                let paths = entry
                    .items
                    .iter()
                    .map(|item| item.path.as_str())
                    .collect::<Vec<_>>()
                    .join("; ")
                    .replace('"', "\"\"");
                let category = entry.category.as_deref().unwrap_or("");
                let _ = writeln!(
                    out,
                    "\"{}\",\"{}\",\"{}\",{},{},{},\"{}\"",
                    entry.at.replace('"', "\"\""),
                    entry.mode.replace('"', "\"\""),
                    category.replace('"', "\"\""),
                    entry.removed,
                    entry.failed,
                    entry.bytes,
                    paths
                );
            }
        }
        ExportFormat::Markdown => {
            let _ = writeln!(out, "# DustBunny Cleanup History\n");
            let _ = writeln!(out, "| When | Mode | Category | Removed | Bytes |");
            let _ = writeln!(out, "| --- | --- | --- | ---: | ---: |");
            for entry in &entries {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} |",
                    entry.at,
                    entry.mode,
                    entry.category.as_deref().unwrap_or("—"),
                    entry.removed,
                    entry.bytes
                );
            }
        }
    }
    std::fs::write(&dest_path, &out).map_err(|err| ApiError::from(Error::Io(err)))?;
    Ok(ExportStats {
        rows: entries.len(),
        bytes_written: out.len() as u64,
        format,
        path: dest_path,
    })
}

pub fn cleanup_ignore_add(app: &Services, path: String) -> ApiResult<Settings> {
    let state: &AppState = app;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(ApiError {
            code: "invalid_input".to_owned(),
            message: "path cannot be empty".to_owned(),
        });
    }
    let settings = state.update_settings(|settings| {
        if !settings
            .protect_user_paths
            .iter()
            .any(|existing| existing == trimmed)
        {
            settings.protect_user_paths.push(trimmed.to_owned());
        }
    })?;
    state.invalidate_cleanup_caches();
    Ok(settings)
}

pub fn cleanup_ignore_remove(app: &Services, path: String) -> ApiResult<Settings> {
    let state: &AppState = app;
    let trimmed = path.trim();
    let settings = state.update_settings(|settings| {
        settings
            .protect_user_paths
            .retain(|existing| existing != trimmed);
    })?;
    state.invalidate_cleanup_caches();
    Ok(settings)
}

fn cleanup_summary_path(state: &AppState) -> PathBuf {
    state
        .store
        .paths
        .root
        .join("cleanup")
        .join("last-summary.json")
}

pub fn cleanup_preview(app: &Services, request: CleanupPreviewRequest) -> ApiResult<CleanupPlan> {
    let state: &AppState = app;
    cleanup_plan(state, request)
}

fn cleanup_plan(state: &AppState, request: CleanupPreviewRequest) -> ApiResult<CleanupPlan> {
    let view = state.get_or_load(&request.scan_id)?;
    if view.is_remote() {
        return Err(ApiError {
            code: "remote_read_only".to_owned(),
            message: "cleanup is not available for remote scans".to_owned(),
        });
    }
    if view.is_read_only_volume() {
        return Err(ApiError {
            code: "read_only_volume".to_owned(),
            message: "cleanup is not available for read-only volumes".to_owned(),
        });
    }
    let scope_roots = cleanup_scope_roots(&view);
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let selection = {
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        select_plan_nodes(
            &tree,
            request.items.iter().map(|item| item.node_id).collect(),
        )?
    };
    let validator = CleanupValidator::new(&scope_roots, &state.store.paths.root, &user_protected);
    let mut plan = plan_from_selection(&view.id, selection, &validator)?;
    let selection: std::collections::HashMap<u32, (CleanupCategory, SafetyLevel)> = request
        .items
        .iter()
        .map(|item| (item.node_id, (item.category, item.safety)))
        .collect();
    for item in &mut plan.items {
        if let Some((category, safety)) = selection.get(&item.node_id) {
            item.category = *category;
            item.safety = *safety;
        }
    }
    let plan = Arc::new(plan);
    if let Ok(mut slot) = state.cleanup_plans.lock() {
        slot.retain(|_, existing| existing.scan_id != plan.scan_id);
        slot.insert(plan.token.clone(), Arc::clone(&plan));
    }
    Ok((*plan).clone())
}

/// The roots a cleanup plan is validated against: the saved record when there
/// is one, otherwise the live prepared scan behind a session-only scan.
pub(super) fn cleanup_scope_roots(view: &ScanView) -> Vec<PathBuf> {
    view.meta
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .map(|meta| {
            meta.roots
                .into_iter()
                .map(|root| PathBuf::from(root.display_path))
                .collect::<Vec<_>>()
        })
        .or_else(|| {
            view.prepared
                .lock()
                .ok()
                .and_then(|slot| slot.clone())
                .map(|prepared| {
                    prepared
                        .roots
                        .iter()
                        .map(|root| root.path.clone())
                        .collect()
                })
        })
        .unwrap_or_default()
}

pub fn cleanup_execute(app: &Services, request: CleanupExecuteRequest) -> ApiResult<CleanupResult> {
    let state: &AppState = app;
    let token = request.token.clone();
    let trash_token = token.clone();
    let (result, removed) = execute_cleanup(
        state,
        request,
        |progress| {
            app.emit(Event::CleanupProgress {
                token: trash_token.clone(),
                done: progress.done as u64,
                total: progress.total as u64,
                entries: false,
            });
        },
        |progress| {
            app.emit(Event::CleanupProgress {
                token: token.clone(),
                done: progress.done,
                total: progress.total,
                entries: true,
            });
        },
    )?;
    super::index::apply_cleanup_removals(app, &removed);
    Ok(result)
}

fn restore_cleanup_plan(state: &AppState, plan: &Arc<CleanupPlan>) {
    if let Ok(mut slot) = state.cleanup_plans.lock() {
        slot.insert(plan.token.clone(), Arc::clone(plan));
    }
}

fn execute_cleanup(
    state: &AppState,
    request: CleanupExecuteRequest,
    mut on_trash_progress: impl FnMut(TrashProgress),
    mut on_delete_progress: impl FnMut(DeleteProgress),
) -> ApiResult<(CleanupResult, Vec<PathBuf>)> {
    let plan = state
        .cleanup_plans
        .lock()
        .ok()
        .and_then(|mut slot| slot.remove(&request.token))
        .ok_or_else(|| ApiError::from("cleanup plan expired; review again".to_owned()))?;
    let permanent = request.permanent;
    if permanent && !request.confirmed {
        restore_cleanup_plan(state, &plan);
        return Err(ApiError::from(
            "permanent deletion was not confirmed".to_owned(),
        ));
    }
    let view = match state.get_or_load(&plan.scan_id) {
        Ok(view) => view,
        Err(err) => {
            restore_cleanup_plan(state, &plan);
            return Err(ApiError::from(err));
        }
    };
    let scan_roots = cleanup_scope_roots(&view);
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let validator = CleanupValidator::new(&scan_roots, &state.store.paths.root, &user_protected);
    for item in &plan.items {
        let target = dustbunny_core::store::decode_path(&item.path_b64)?;
        if let Err(err) = validator.validate(&target) {
            restore_cleanup_plan(state, &plan);
            return Err(ApiError::from(err));
        }
    }
    let revision_before = view.revision();
    let result = if permanent {
        let outlines: Vec<RemovalOutline> = match view.tree.read() {
            Ok(tree) => plan
                .items
                .iter()
                .map(|item| removal_outline(&tree, item.node_id))
                .collect(),
            Err(_) => Vec::new(),
        };
        delete_paths_permanently_with_progress(&plan, &outlines, &mut on_delete_progress)
    } else {
        trash_paths_with_progress(&plan, &mut on_trash_progress)
    };
    let gone_items: Vec<(NodeId, PathBuf)> = plan
        .items
        .iter()
        .filter_map(|item| {
            let path = dustbunny_core::store::decode_path(&item.path_b64).ok()?;
            std::fs::symlink_metadata(&path)
                .is_err()
                .then_some((item.node_id, path))
        })
        .collect();
    let removed_paths: Vec<PathBuf> = gone_items.iter().map(|(_, path)| path.clone()).collect();
    let updated_live = {
        let mut tree = view
            .tree
            .write()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        let before = (tree.total_allocated, tree.total_files, tree.total_dirs);
        let gone_ids: Vec<NodeId> = gone_items.iter().map(|(id, _)| *id).collect();
        tree.remove_nodes(&gone_ids);
        let removed = (before.1.saturating_sub(tree.total_files)
            + before.2.saturating_sub(tree.total_dirs)) as u64;
        if removed > 0 || tree.total_allocated != before.0 {
            let mut live = view.live();
            live.removed = live.removed.saturating_add(removed);
            live.net_allocated = live
                .net_allocated
                .saturating_add(tree.total_allocated as i64 - before.0 as i64);
            live.updated_at = Some(dustbunny_core::now_rfc3339());
            view.set_live(live.clone());
            Some(live)
        } else {
            None
        }
    };
    if let Some(live) = updated_live {
        let saved = view.meta.lock().map(|slot| slot.is_some()).unwrap_or(true);
        if saved {
            let persist_result = if state.store.keeps_tree(&view.id) {
                let encoded = match view.tree.read() {
                    Ok(tree) => dustbunny_core::store::encode_tree(&tree),
                    Err(_) => Err(dustbunny_core::Error::internal("scan tree lock poisoned")),
                };
                encoded.and_then(|encoded| {
                    state
                        .store
                        .persist_live_state(&view.id, &live, Some(&encoded))
                })
            } else {
                state.store.persist_live_state(&view.id, &live, None)
            };
            if let Err(err) = persist_result {
                tracing::warn!(?err, scan_id = %view.id, "cannot persist cleanup result");
            }
        }
    }
    let revision = view.bump_revision();
    prune_cached_duplicates(state, &view, revision_before, revision);
    let mode = if permanent { "permanent" } else { "trash" };
    if let Err(err) = append_cleanup_journal(&state.store.paths.root, mode, &plan, &result) {
        tracing::warn!(?err, "cannot write cleanup journal");
    }
    clear_summary(&cleanup_summary_path(state));
    Ok((result, removed_paths))
}

/// Carry the scan's last duplicate search across a cleanup by dropping the
/// members it removed, so the panel does not hash every candidate again. Only
/// a search taken at `from` is carried to `to`.
fn prune_cached_duplicates(state: &AppState, view: &ScanView, from: u64, to: u64) {
    let stamped = state
        .duplicates_revisions
        .lock()
        .ok()
        .and_then(|slot| slot.get(&view.id).copied());
    if stamped != Some(from) {
        return;
    }
    let Some(cached) = state
        .duplicates_scans
        .lock()
        .ok()
        .and_then(|slot| slot.get(&view.id).cloned())
    else {
        return;
    };
    let mut result = (*cached).clone();
    {
        let Ok(tree) = view.tree.read() else {
            return;
        };
        prune_removed_members(
            &mut result,
            |id| tree.nodes.get(id as usize).is_none_or(|node| node.dead),
            state.settings().duplicate_keep_rule,
        );
    }
    if let Ok(mut slot) = state.duplicates_scans.lock() {
        slot.insert(view.id.clone(), Arc::new(result));
    }
    if let Ok(mut slot) = state.duplicates_revisions.lock() {
        slot.insert(view.id.clone(), to);
    }
}

pub(crate) fn append_pro_cleanup_journal(
    data_root: &Path,
    mode: &str,
    scan_id: &str,
    removed: usize,
    failed: usize,
    bytes: u64,
    at: &str,
) -> std::io::Result<()> {
    let entry = json!({
        "at": at,
        "scan_id": scan_id,
        "token": "",
        "items": [],
        "mode": mode,
        "removed": removed,
        "failed": failed,
        "bytes": bytes,
        "errors": [],
    });
    append_journal_line(data_root, &entry)
}

fn append_cleanup_journal(
    data_root: &Path,
    mode: &str,
    plan: &CleanupPlan,
    result: &CleanupResult,
) -> std::io::Result<()> {
    let entry = json!({
        "at": dustbunny_core::now_rfc3339(),
        "scan_id": plan.scan_id,
        "token": plan.token,
        "items": plan.items,
        "mode": mode,
        "removed": result.removed,
        "failed": result.failed,
        "bytes": result.bytes,
        "errors": result.errors,
    });
    append_journal_line(data_root, &entry)
}

/// Serialises journal appends within the process.
static CLEANUP_JOURNAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Append one journal entry as a single write. A formatted write can reach the
/// file in several pieces, which interleave with another cleanup's entry.
pub(crate) fn append_journal_line(
    data_root: &Path,
    entry: &serde_json::Value,
) -> std::io::Result<()> {
    use std::io::Write;

    let dir = data_root.join("cleanup");
    std::fs::create_dir_all(&dir)?;
    let mut line = entry.to_string();
    line.push('\n');
    let _guard = CLEANUP_JOURNAL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("journal.jsonl"))?;
    file.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::scan::{ScanRequest, prepare_scan};

    #[test]
    fn concurrent_journal_appends_write_whole_lines() {
        let data_root = std::env::temp_dir().join(format!(
            "dustbunny-journal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let workers = 8;
        let per_worker = 60;
        std::thread::scope(|scope| {
            for worker in 0..workers {
                let data_root = &data_root;
                scope.spawn(move || {
                    for line in 0..per_worker {
                        let entry = json!({
                            "at": "2026-01-01T00:00:00Z",
                            "worker": worker,
                            "line": line,
                            "mode": "cleanup",
                            "errors": [],
                        });
                        append_journal_line(data_root, &entry).unwrap();
                    }
                });
            }
        });

        let journal = std::fs::read_to_string(data_root.join("cleanup/journal.jsonl")).unwrap();
        let lines: Vec<&str> = journal.lines().collect();
        assert_eq!(lines.len(), workers * per_worker);
        for line in lines {
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap_or_else(|err| panic!("torn journal line {line:?}: {err}"));
        }
        let _ = std::fs::remove_dir_all(data_root);
    }

    #[test]
    fn cleanup_scope_falls_back_to_the_live_scan() {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-cleanup-scope-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let prepared = Arc::new(prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap());
        let expected = prepared.roots[0].path.clone();
        let view = ScanView::active(prepared);
        assert_eq!(cleanup_scope_roots(&view), vec![expected]);
        drop(view);
        let _ = std::fs::remove_dir_all(root);
    }
}
