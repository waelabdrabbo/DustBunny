use super::cleanup::{append_pro_cleanup_journal, cleanup_scope_roots};
use super::state::{AppState, ScanView};
use super::{ApiError, ApiResult, Event, Services};
use dustbunny_core::Error;
use dustbunny_core::cleanup::DuplicateOptions;
use dustbunny_core::cleanup_env::path_is_under;
use dustbunny_core::duplicates::{
    DeduplicateMode, DuplicateCandidates, DuplicateKeepRule, DuplicatePhase, DuplicateProgress,
    DuplicateScanResult, SimilarMediaOptions, ZeroLossDeduplicateResult, apply_keep_rule,
    collect_candidates_for_env, deduplicate_group_zero_loss, is_similar_extension,
    scan_groups_with_options, thumbnail_data_url,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_THUMBNAIL_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// A duplicate search caches its groups only when it ran to completion and no
/// newer search for the scan started while it ran.
fn keeps_duplicates_result(cancelled: bool, current: bool) -> bool {
    !cancelled && current
}

/// Recompute the exact duplicate groups for a scan and, when asked, cluster its
/// near-duplicate images. Candidates are collected under the scan-tree lock;
/// content is read after it is released.
pub fn duplicates_scan(
    app: &Services,
    scan_id: String,
    include_similar: bool,
    keep_rule: DuplicateKeepRule,
    prefer_folder: Option<String>,
    similar_options: Option<SimilarMediaOptions>,
) -> ApiResult<DuplicateScanResult> {
    let state: &AppState = app;
    let view = state.get_or_load(&scan_id)?;
    if view.is_remote() {
        return Err(ApiError {
            code: "remote_read_only".to_owned(),
            message: "duplicates are not available for remote scans".to_owned(),
        });
    }
    if view.is_read_only_volume() {
        return Err(ApiError {
            code: "read_only_volume".to_owned(),
            message: "duplicates are not available for read-only volumes".to_owned(),
        });
    }
    let revision = view.revision();
    let run = state.begin_duplicates_run(&view.id);
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.duplicates_cancels.lock() {
        slot.insert(view.id.clone(), Arc::clone(&cancel));
    }
    let options = DuplicateOptions::default();
    let candidates: DuplicateCandidates = {
        let environment = state.cleanup_environment();
        let tree = view
            .tree
            .read()
            .map_err(|_| ApiError::from("scan tree lock poisoned".to_owned()))?;
        collect_candidates_for_env(&tree, &options, &environment)
    };
    let effective_similar =
        similar_options.unwrap_or_else(|| state.settings().similar_media_options);
    let prefer_prefix = prefer_folder.as_deref().map(Path::new);
    let last_emit = Mutex::new(None::<(Instant, DuplicatePhase)>);
    let emit_progress = |progress: DuplicateProgress| {
        let Ok(mut last) = last_emit.lock() else {
            return;
        };
        let finished = progress.total > 0 && progress.done >= progress.total;
        let due = match *last {
            Some((at, phase)) => {
                phase != progress.phase || finished || at.elapsed() >= Duration::from_millis(100)
            }
            None => true,
        };
        if due {
            *last = Some((Instant::now(), progress.phase));
            app.emit(Event::DuplicatesProgress {
                scan_id: view.id.clone(),
                progress,
            });
        }
    };
    let result = scan_groups_with_options(
        &view.id,
        candidates,
        &options,
        include_similar,
        effective_similar,
        keep_rule,
        prefer_prefix,
        &cancel,
        &emit_progress,
    );
    if keeps_duplicates_result(
        cancel.load(Ordering::Relaxed),
        state.duplicates_run_is_current(&view.id, run),
    ) {
        if let Ok(mut slot) = state.duplicates_scans.lock() {
            slot.insert(view.id.clone(), Arc::new(result.clone()));
        }
        if let Ok(mut slot) = state.duplicates_revisions.lock() {
            slot.insert(view.id.clone(), revision);
        }
    }
    if let Ok(mut slot) = state.duplicates_cancels.lock()
        && slot
            .get(&view.id)
            .is_some_and(|entry| Arc::ptr_eq(entry, &cancel))
    {
        slot.remove(&view.id);
    }
    Ok(result)
}

/// The last duplicate search for a scan, while the scan has not changed since.
pub fn duplicates_cached(
    app: &Services,
    scan_id: String,
) -> ApiResult<Option<DuplicateScanResult>> {
    let state: &AppState = app;
    let view = state.get_or_load(&scan_id)?;
    let revision = view.revision();
    let current = state
        .duplicates_revisions
        .lock()
        .ok()
        .and_then(|slot| slot.get(&view.id).copied());
    if current != Some(revision) {
        return Ok(None);
    }
    Ok(state
        .duplicates_scans
        .lock()
        .ok()
        .and_then(|slot| slot.get(&view.id).map(|result| (**result).clone())))
}

pub fn duplicates_deduplicate_zero_loss(
    app: &Services,
    scan_id: String,
    kept_path_b64: String,
    target_path_b64s: Vec<String>,
    mode: DeduplicateMode,
) -> ApiResult<ZeroLossDeduplicateResult> {
    let state: &AppState = app;
    let view = state.get_or_load(&scan_id)?;
    if view.is_remote() || view.is_read_only_volume() {
        return Err(ApiError {
            code: "read_only".to_owned(),
            message: "zero-loss deduplication requires a writable local scan".to_owned(),
        });
    }
    let scope_roots = cleanup_scope_roots(&view);
    let kept_path = dustbunny_core::store::decode_path(&kept_path_b64).map_err(ApiError::from)?;
    if !scope_roots
        .iter()
        .any(|root| path_is_under(&kept_path, root))
    {
        return Err(ApiError::from(Error::safety(format!(
            "{} is outside the active scan",
            kept_path.display()
        ))));
    }
    let mut targets = Vec::with_capacity(target_path_b64s.len());
    for encoded in &target_path_b64s {
        targets.push(dustbunny_core::store::decode_path(encoded).map_err(ApiError::from)?);
    }
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let result = deduplicate_group_zero_loss(
        &kept_path,
        &targets,
        mode,
        &scope_roots,
        &state.store.paths.root,
        &user_protected,
    )
    .map_err(ApiError::from)?;
    if result.replaced > 0 {
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            "zero_loss_dedup",
            &scan_id,
            result.replaced,
            result.failed,
            result.bytes_reclaimed,
            &result.finished_at,
        );
        state.invalidate_duplicates(&scan_id);
        state.invalidate_cleanup_caches();
    }
    Ok(result)
}

/// Re-elect the kept copy of every cached group. No file is read or hashed, so
/// the answer is immediate.
pub fn duplicates_apply_rule(
    app: &Services,
    scan_id: String,
    keep_rule: DuplicateKeepRule,
    prefer_folder: Option<String>,
) -> ApiResult<DuplicateScanResult> {
    let state: &AppState = app;
    let cached = state
        .duplicates_scans
        .lock()
        .ok()
        .and_then(|slot| slot.get(&scan_id).cloned())
        .ok_or_else(|| ApiError::from(Error::NotFound(format!("duplicates scan for {scan_id}"))))?;
    let stored_revision = state
        .duplicates_revisions
        .lock()
        .ok()
        .and_then(|slot| slot.get(&scan_id).copied());
    if let (Some(view), Some(stored_revision)) = (state.get_loaded(&scan_id), stored_revision)
        && view.revision() != stored_revision
    {
        state.invalidate_duplicates(&scan_id);
        return Err(ApiError::from(Error::NotFound(format!(
            "duplicates scan for {scan_id} is stale"
        ))));
    }
    let run = state.duplicates_run(&scan_id);
    let mut result = (*cached).clone();
    let prefer_prefix = prefer_folder.as_deref().map(Path::new);
    apply_keep_rule(&mut result.groups, keep_rule, prefer_prefix);
    result.reclaimed_bytes = result
        .groups
        .iter()
        .map(|group| group.reclaimable_bytes)
        .sum();
    if run.is_some_and(|run| state.duplicates_run_is_current(&scan_id, run))
        && let Ok(mut slot) = state.duplicates_scans.lock()
    {
        slot.insert(scan_id, Arc::new(result.clone()));
    }
    Ok(result)
}

pub fn duplicates_cancel(app: &Services, scan_id: String) -> ApiResult<()> {
    let state: &AppState = app;
    if let Ok(slot) = state.duplicates_cancels.lock()
        && let Some(cancel) = slot.get(&scan_id)
    {
        cancel.store(true, Ordering::Relaxed);
    }
    state.invalidate_duplicates(&scan_id);
    Ok(())
}

/// A downscaled PNG preview for a duplicate group row. The path must sit inside
/// a loaded scan scope, so a crafted request cannot read arbitrary files.
pub fn media_thumbnail(app: &Services, path_b64: String, max_px: u32) -> ApiResult<String> {
    let state: &AppState = app;
    let max_px = max_px.clamp(16, 1024);
    let cache_key = format!("{path_b64}:{max_px}");
    if let Ok(mut cache) = state.duplicates_thumbnails.lock()
        && let Some(data) = cache.get(&cache_key)
    {
        return Ok(data);
    }
    let path = dustbunny_core::store::decode_path(&path_b64).map_err(ApiError::from)?;
    if !path_in_active_scan(state, &path) {
        return Err(ApiError::from(Error::safety(format!(
            "{} is outside the active scan",
            path.display()
        ))));
    }
    let metadata = std::fs::metadata(&path).map_err(|err| ApiError::from(Error::Io(err)))?;
    if !metadata.is_file() || !is_thumbnail_extension(&path) {
        return Err(ApiError::from(Error::UnsupportedFormat(format!(
            "not a previewable image: {}",
            path.display()
        ))));
    }
    if metadata.len() > MAX_THUMBNAIL_FILE_BYTES {
        return Err(ApiError::from(Error::UnsupportedFormat(format!(
            "image is too large for a preview: {}",
            path.display()
        ))));
    }
    let data = thumbnail_data_url(&path, max_px).map_err(ApiError::from)?;
    if let Ok(mut cache) = state.duplicates_thumbnails.lock() {
        cache.insert(cache_key, data.clone());
    }
    Ok(data)
}

fn path_in_active_scan(state: &AppState, path: &Path) -> bool {
    let Ok(scans) = state.scans.lock() else {
        return false;
    };
    let views: Vec<Arc<ScanView>> = scans.values().cloned().collect();
    drop(scans);
    views.iter().any(|view| {
        cleanup_scope_roots(view)
            .iter()
            .any(|root| path_is_under(path, root))
    })
}

fn is_thumbnail_extension(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    is_similar_extension(name.as_bytes())
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_or_superseded_duplicate_search_stays_out_of_the_cache() {
        assert!(keeps_duplicates_result(false, true));
        assert!(!keeps_duplicates_result(true, true));
        assert!(!keeps_duplicates_result(false, false));
        assert!(!keeps_duplicates_result(true, false));
    }
}
