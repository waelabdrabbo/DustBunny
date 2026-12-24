use super::cleanup::append_journal_line;
use super::state::AppState;
use super::{ApiError, ApiResult, Services, open};
use dustbunny_core::cleanup::CleanupResult;
use dustbunny_core::trash_ops::{self, TrashEmptyResult, TrashOverview, TrashRestoreResult};
use serde_json::json;
use std::path::Path;

pub fn trash_open() -> ApiResult<()> {
    open::open_trash().map_err(ApiError::from)
}

pub fn trash_overview() -> ApiResult<TrashOverview> {
    Ok(trash_ops::inspect_trash_overview())
}

pub fn trash_restore(
    app: &Services,
    path_b64: String,
    destination_override: Option<String>,
) -> ApiResult<TrashRestoreResult> {
    let dest = destination_override.as_deref().map(Path::new);
    let result = trash_ops::restore_trash_entry(&path_b64, dest).map_err(ApiError::from)?;
    app.invalidate_cleanup_caches();
    Ok(result)
}

pub fn trash_delete(
    app: &Services,
    paths_b64: Vec<String>,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    if !confirmed {
        return Err(ApiError {
            code: "confirmation_required".to_owned(),
            message: "deleting from the Trash requires explicit confirmation".to_owned(),
        });
    }
    let result = trash_ops::delete_trash_entries(&paths_b64);
    let state: &AppState = app;
    let entry = json!({
        "at": result.finished_at,
        "scan_id": "",
        "token": "",
        "items": [],
        "mode": "permanent",
        "removed": result.removed,
        "failed": result.failed,
        "bytes": result.bytes,
        "errors": result.errors,
    });
    if let Err(err) = append_journal_line(&state.store.paths.root, &entry) {
        tracing::warn!(?err, "cannot write trash delete journal entry");
    }
    state.invalidate_cleanup_caches();
    Ok(result)
}

pub fn trash_empty_volume(
    app: &Services,
    volume_mount: Option<String>,
    confirmed: bool,
) -> ApiResult<TrashEmptyResult> {
    if !confirmed {
        return Err(ApiError {
            code: "confirmation_required".to_owned(),
            message: "emptying Trash requires explicit confirmation".to_owned(),
        });
    }
    let result = trash_ops::empty_trash_volume(volume_mount.as_deref())?;
    let state: &AppState = app;
    if let Err(err) = append_trash_empty_journal(&state.store.paths.root, &result) {
        tracing::warn!(?err, "cannot write trash empty journal entry");
    }
    state.invalidate_cleanup_caches();
    Ok(result)
}

fn append_trash_empty_journal(data_root: &Path, result: &TrashEmptyResult) -> std::io::Result<()> {
    let entry = json!({
        "at": result.finished_at,
        "scan_id": "",
        "token": "",
        "items": [],
        "mode": "trash_empty",
        "removed": result.removed,
        "failed": 0,
        "bytes": result.bytes,
        "errors": [],
    });
    append_journal_line(data_root, &entry)
}
