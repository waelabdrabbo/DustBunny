use super::scan::summary_from_view;
use super::state::AppState;
use super::{ApiError, ApiResult, Services};
use dustbunny_core::Error;
use dustbunny_core::export::{ExportFormat, ExportStats, export_comparison};
use dustbunny_core::scan::ScanStatus;
use dustbunny_core::store::SnapshotMeta;
use std::sync::atomic::Ordering;

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub meta: SnapshotMeta,
    /// True while this run is still loaded in memory, so the app can open it
    /// instead of scanning again.
    pub available: bool,
}

#[derive(Clone, Debug)]
pub struct HistoryComparisonResponse {
    pub comparison: dustbunny_core::diff::HistoryComparison,
    pub base_available: bool,
    pub target_available: bool,
}

fn compute_history_comparison(
    state: &AppState,
    base_id: &str,
    target_id: &str,
) -> ApiResult<HistoryComparisonResponse> {
    let base_view = state.get_loaded(base_id);
    let target_view = state.get_loaded(target_id);
    let base_rev = base_view
        .as_ref()
        .map_or(0, |view| view.revision.load(Ordering::Relaxed));
    let target_rev = target_view
        .as_ref()
        .map_or(0, |view| view.revision.load(Ordering::Relaxed));
    let base_available = base_view.is_some() || state.store.keeps_tree(base_id);
    let target_available = target_view.is_some() || state.store.keeps_tree(target_id);
    let cache_key = (
        base_id.to_owned(),
        base_rev,
        target_id.to_owned(),
        target_rev,
    );
    if let Ok(cache) = state.comparison_cache.lock()
        && let Some(cached) = cache.get(&cache_key)
    {
        return Ok(HistoryComparisonResponse {
            comparison: cached.clone(),
            base_available,
            target_available,
        });
    }

    let base = state.store.load_meta(base_id)?;
    let target = state.store.load_meta(target_id)?;
    let base_disk = if base_view.is_none() && state.store.keeps_tree(base_id) {
        state.store.load(base_id).ok().map(|snap| snap.tree)
    } else {
        None
    };
    let target_disk = if target_view.is_none() && state.store.keeps_tree(target_id) {
        state.store.load(target_id).ok().map(|snap| snap.tree)
    } else {
        None
    };

    let comparison = match (&base_view, &base_disk, &target_view, &target_disk) {
        (Some(bv), _, Some(tv), _) => match (bv.tree.read(), tv.tree.read()) {
            (Ok(bt), Ok(tt)) => {
                dustbunny_core::diff::compare_history_with_trees(&base, &bt, &target, &tt)
            }
            _ => dustbunny_core::diff::compare_history(&base, &target),
        },
        (Some(bv), _, None, Some(tt)) => match bv.tree.read() {
            Ok(bt) => dustbunny_core::diff::compare_history_with_trees(&base, &bt, &target, tt),
            _ => dustbunny_core::diff::compare_history(&base, &target),
        },
        (None, Some(bt), Some(tv), _) => match tv.tree.read() {
            Ok(tt) => dustbunny_core::diff::compare_history_with_trees(&base, bt, &target, &tt),
            _ => dustbunny_core::diff::compare_history(&base, &target),
        },
        (None, Some(bt), None, Some(tt)) => {
            dustbunny_core::diff::compare_history_with_trees(&base, bt, &target, tt)
        }
        _ => dustbunny_core::diff::compare_history(&base, &target),
    };

    if let Ok(mut cache) = state.comparison_cache.lock() {
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(cache_key, comparison.clone());
    }

    Ok(HistoryComparisonResponse {
        comparison,
        base_available: base_view.is_some() || base_disk.is_some(),
        target_available: target_view.is_some() || target_disk.is_some(),
    })
}

pub fn history_compare(
    app: &Services,
    base_id: String,
    target_id: String,
) -> ApiResult<HistoryComparisonResponse> {
    let state: &AppState = app;
    compute_history_comparison(state, &base_id, &target_id)
}

pub fn comparison_export(
    app: &Services,
    base_id: String,
    target_id: String,
    dest_path: String,
    format: ExportFormat,
) -> ApiResult<ExportStats> {
    let state: &AppState = app;
    let response = compute_history_comparison(state, &base_id, &target_id)?;
    let file = std::fs::File::create(&dest_path).map_err(|err| ApiError::from(Error::Io(err)))?;
    export_comparison(&response.comparison, format, file, &dest_path).map_err(ApiError::from)
}

pub fn history_list(app: &Services) -> ApiResult<Vec<HistoryEntry>> {
    let state: &AppState = app;
    let loaded = state.loaded_live_states();
    let mut mount_cache = std::collections::HashMap::new();
    Ok(state
        .store
        .list()?
        .into_iter()
        .map(|mut meta| {
            dustbunny_core::volumes::stamp_read_only_mounts_cached(
                &mut meta.roots,
                &mut mount_cache,
            );
            dustbunny_core::volumes::stamp_read_only_mounts_cached(
                &mut meta.scope.roots,
                &mut mount_cache,
            );
            let live = loaded.get(&meta.id);
            if let Some(live) = live {
                meta.live = live.clone();
            }
            HistoryEntry {
                available: live.is_some() || state.store.keeps_tree(&meta.id),
                meta,
            }
        })
        .collect())
}

pub fn growth_report(
    app: &Services,
    window_days: Option<u32>,
) -> ApiResult<dustbunny_core::growth::GrowthReport> {
    let store = app.store.clone();
    let window_days = window_days.unwrap_or(7).clamp(1, 365);
    let metas = store.list()?;
    Ok(dustbunny_core::growth::report(&metas, window_days, 5))
}

pub fn history_delete(app: &Services, scan_id: String) -> ApiResult<()> {
    let state: &AppState = app;
    if let Some(view) = state.get_loaded(&scan_id)
        && view.status() == ScanStatus::Scanning
    {
        return Err(ApiError::from(
            "cannot delete a scan while it is running".to_owned(),
        ));
    }
    state.store.delete(&scan_id)?;
    state.remove(&scan_id);
    Ok(())
}

pub fn history_delete_location(app: &Services, roots: Vec<String>) -> ApiResult<usize> {
    let state: &AppState = app;
    let key = dustbunny_core::store::location_key(roots.iter().map(String::as_str))
        .ok_or_else(|| ApiError::from("a location needs at least one path".to_owned()))?;
    let scanning = state
        .scans
        .lock()
        .map(|scans| {
            scans.values().any(|view| {
                view.status() == ScanStatus::Scanning
                    && dustbunny_core::store::location_key(
                        summary_from_view(view, false)
                            .roots
                            .iter()
                            .map(|root| root.display_path.as_str()),
                    )
                    .as_deref()
                        == Some(key.as_str())
            })
        })
        .unwrap_or(false);
    if scanning {
        return Err(ApiError::from(
            "cannot delete a location while it is being scanned".to_owned(),
        ));
    }
    let ids: Vec<String> = state
        .store
        .list()?
        .into_iter()
        .filter(|meta| meta.location_key().as_deref() == Some(key.as_str()))
        .map(|meta| meta.id)
        .collect();
    for id in &ids {
        state.store.delete(id)?;
        state.remove(id);
    }
    Ok(ids.len())
}

pub fn history_clear(app: &Services) -> ApiResult<usize> {
    let state: &AppState = app;
    let metas = state.store.list()?;
    for meta in &metas {
        if let Some(view) = state.get_loaded(&meta.id)
            && view.status() == ScanStatus::Scanning
        {
            return Err(ApiError::from(
                "cannot clear history while a scan is running".to_owned(),
            ));
        }
    }
    let mut removed = 0;
    for meta in metas {
        state.store.delete(&meta.id)?;
        state.remove(&meta.id);
        removed += 1;
    }
    Ok(removed)
}

pub fn history_pin(app: &Services, scan_id: String, pinned: bool) -> ApiResult<SnapshotMeta> {
    let state: &AppState = app;
    let meta = state.store.set_pinned(&scan_id, pinned)?;
    if let Some(view) = state.get_loaded(&scan_id) {
        view.set_meta(meta.clone());
    }
    Ok(meta)
}
