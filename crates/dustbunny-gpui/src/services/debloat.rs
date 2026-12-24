//! The System Optimization page. Plans are single-use and expire; only one apply or restore may run at a time.

use super::{ApiError, ApiResult, Event, Services};
use dustbunny_core::debloat::{
    self, ChangeRequest, DebloatOverview, DebloatPlan, DebloatStore, HistoryRecord, ProbeSnapshot,
    ProgressUpdate, catalog_for,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLAN_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_PLANS: usize = 4;
const HISTORY_LIMIT: usize = 40;

struct StoredPlan {
    plan: DebloatPlan,
    created: Instant,
}

struct StoredStartupPlan {
    plan: dustbunny_core::startup::StartupPlan,
    created: Instant,
}

#[derive(Default)]
pub struct DebloatState {
    plans: Mutex<HashMap<String, StoredPlan>>,
    startup_plans: Mutex<HashMap<String, StoredStartupPlan>>,
    running: Arc<AtomicBool>,
    snapshot: Arc<Mutex<Option<ProbeSnapshot>>>,
}

struct RunningGuard(Arc<AtomicBool>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn begin_run(state: &DebloatState) -> ApiResult<RunningGuard> {
    if state
        .running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(ApiError {
            code: "busy".to_owned(),
            message: "Another debloat change is already running. Wait for it to finish.".to_owned(),
        });
    }
    Ok(RunningGuard(Arc::clone(&state.running)))
}

fn data_root(app: &Services) -> PathBuf {
    app.store.paths.root.clone()
}

fn store_for(app: &Services) -> ApiResult<DebloatStore> {
    DebloatStore::open(&data_root(app)).map_err(ApiError::from)
}

fn unsupported_overview() -> DebloatOverview {
    debloat::unsupported_overview()
}

#[derive(Debug)]
pub struct PlanRequest {
    pub selection: Vec<ChangeRequest>,
}

#[derive(Debug)]
pub struct ApplyRequest {
    pub token: String,
    pub consent: bool,
    pub dry_run: bool,
    pub create_restore_point: bool,
}

#[derive(Debug)]
pub struct RestoreRequest {
    pub history_id: String,
    pub tweak_ids: Vec<String>,
    pub consent: bool,
    pub dry_run: bool,
}

#[derive(Debug)]
pub struct RestoreAllRequest {
    pub consent: bool,
    pub dry_run: bool,
}

/// `refresh` names the tweaks a change just touched: only those are read
/// again and merged into the last full read. Without it, or before any full
/// read, the whole system is read.
pub fn debloat_overview(
    app: &Services,
    refresh: Option<Vec<String>>,
) -> ApiResult<DebloatOverview> {
    let root = data_root(app);
    let snapshot = Arc::clone(&app.debloat.snapshot);
    let Some(executor) = debloat::current_executor(&root) else {
        return Ok(unsupported_overview());
    };
    let mut cached = snapshot.lock().unwrap_or_else(|poison| poison.into_inner());
    let read = match (cached.take(), refresh) {
        (Some(mut previous), Some(ids)) => {
            previous.refresh(executor.as_ref(), &ids)?;
            previous
        }
        _ => ProbeSnapshot::read(executor.as_ref())?,
    };
    let store = DebloatStore::open(&root)?;
    let baseline = store.load_baseline()?;
    let desired = store.load_desired()?;
    let history = store.read_history(HISTORY_LIMIT)?;
    let overview =
        debloat::overview_with_desired(&read.catalog, &read.probe, &baseline, &desired, history);
    *cached = Some(read);
    Ok(overview)
}

pub fn debloat_plan(app: &Services, request: PlanRequest) -> ApiResult<DebloatPlan> {
    let root = data_root(app);
    let selection = request.selection;
    let Some(executor) = debloat::current_executor(&root) else {
        return Err(ApiError {
            code: "unsupported".to_owned(),
            message: debloat::unsupported_overview()
                .os
                .note
                .unwrap_or_else(|| "This system is not supported.".to_owned()),
        });
    };
    if selection.is_empty() {
        return Err(ApiError {
            code: "empty_selection".to_owned(),
            message: "Choose at least one change to review.".to_owned(),
        });
    }
    let mut catalog = catalog_for(executor.platform());
    debloat::validate(&catalog)?;
    catalog.retain_requested(&selection);
    let probe = executor.probe(&mut catalog)?;
    let store = DebloatStore::open(&root)?;
    let baseline = store.load_baseline()?;
    let token = uuid::Uuid::now_v7().to_string();
    let plan = debloat::build_plan(&catalog, &probe, &baseline, &selection, &token)?;

    let token = plan.token.clone();
    if let Ok(mut plans) = app.debloat.plans.lock() {
        plans.retain(|_, stored| stored.created.elapsed() < PLAN_TTL);
        if plans.len() >= MAX_PLANS
            && let Some(oldest) = plans
                .iter()
                .min_by_key(|(_, stored)| stored.created)
                .map(|(token, _)| token.clone())
        {
            plans.remove(&oldest);
        }
        plans.insert(
            token.clone(),
            StoredPlan {
                plan: DebloatPlan {
                    selection,
                    ..plan.clone()
                },
                created: Instant::now(),
            },
        );
    }
    Ok(plan)
}

pub fn debloat_apply(app: &Services, request: ApplyRequest) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&app.debloat)?;
    let stored = take_plan(&app.debloat, &request.token, request.dry_run)?;
    let selection = stored.plan.selection.clone();
    if selection.is_empty() {
        restore_plan(&app.debloat, &request.token, stored, request.dry_run);
        return Err(ApiError {
            code: "empty_selection".to_owned(),
            message: "There are no executable changes in that review.".to_owned(),
        });
    }
    if !request.dry_run && stored.plan.requires_consent && !request.consent {
        restore_plan(&app.debloat, &request.token, stored, request.dry_run);
        return Err(ApiError {
            code: "safety".to_owned(),
            message: "This selection includes a high-risk change. Review it and confirm explicitly before applying."
                .to_owned(),
        });
    }
    let root = data_root(app);
    let progress_app = app.clone();
    let run_id = uuid::Uuid::now_v7().to_string();
    let probe_run = run_id.clone();
    let apply = || {
        let Some(executor) = debloat::current_executor(&root) else {
            return Err(ApiError {
                code: "unsupported".to_owned(),
                message: "This system is not supported.".to_owned(),
            });
        };
        let store = DebloatStore::open(&root)?;
        let mut restore_point_warning: Option<String> = None;
        if !request.dry_run && request.create_restore_point {
            match executor.create_restore_point("DustBunny Debloat") {
                Ok(_) => {}
                Err(err) => {
                    restore_point_warning =
                        Some(format!("Could not create a System Restore point: {err}"));
                }
            }
        }
        let mut emit = |update: ProgressUpdate| {
            progress_app.emit(Event::DebloatProgress(update));
        };
        let mut result = debloat::apply_selection(
            executor.as_ref(),
            &store,
            &selection,
            request.consent,
            request.dry_run,
            &probe_run,
            &mut emit,
        )?;
        if let Some(warning) = restore_point_warning {
            result.record.warnings.push(warning);
        }
        Ok(result.record)
    };
    let result = apply();
    match result {
        Ok(record) => Ok(record),
        Err(err) => {
            restore_plan(&app.debloat, &request.token, stored, request.dry_run);
            Err(err)
        }
    }
}

fn take_plan(state: &DebloatState, token: &str, dry_run: bool) -> ApiResult<StoredPlan> {
    let stored = {
        let mut plans = state
            .plans
            .lock()
            .map_err(|_| ApiError::from("debloat plan lock poisoned".to_owned()))?;
        if dry_run {
            plans.get(token).map(|stored| StoredPlan {
                plan: stored.plan.clone(),
                created: stored.created,
            })
        } else {
            plans.remove(token)
        }
    }
    .ok_or_else(|| ApiError {
        code: "plan_expired".to_owned(),
        message: "That review expired. Review the changes again before applying.".to_owned(),
    })?;
    if stored.created.elapsed() > PLAN_TTL {
        return Err(ApiError {
            code: "plan_expired".to_owned(),
            message: "That review expired. Review the changes again before applying.".to_owned(),
        });
    }
    Ok(stored)
}

fn restore_plan(state: &DebloatState, token: &str, stored: StoredPlan, dry_run: bool) {
    if dry_run || stored.created.elapsed() >= PLAN_TTL {
        return;
    }
    if let Ok(mut plans) = state.plans.lock() {
        plans.entry(token.to_owned()).or_insert(stored);
    }
}

pub fn debloat_history(app: &Services) -> ApiResult<Vec<HistoryRecord>> {
    let store = store_for(app)?;
    Ok(store.read_history(HISTORY_LIMIT)?)
}

pub fn debloat_restore(app: &Services, request: RestoreRequest) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&app.debloat)?;
    let root = data_root(app);
    let progress_app = app.clone();
    let run_id = uuid::Uuid::now_v7().to_string();
    let probe_run = run_id.clone();
    let Some(executor) = debloat::current_executor(&root) else {
        return Err(ApiError {
            code: "unsupported".to_owned(),
            message: "This system is not supported.".to_owned(),
        });
    };
    let store = DebloatStore::open(&root)?;
    let mut emit = |update: ProgressUpdate| {
        progress_app.emit(Event::DebloatProgress(update));
    };
    let result = debloat::restore_from_history(
        executor.as_ref(),
        &store,
        &request.history_id,
        &request.tweak_ids,
        request.consent,
        request.dry_run,
        &probe_run,
        &mut emit,
    )?;
    Ok(result.record)
}

pub fn debloat_restore_all(app: &Services, request: RestoreAllRequest) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&app.debloat)?;
    let root = data_root(app);
    let progress_app = app.clone();
    let run_id = uuid::Uuid::now_v7().to_string();
    let probe_run = run_id.clone();
    let Some(executor) = debloat::current_executor(&root) else {
        return Err(ApiError {
            code: "unsupported".to_owned(),
            message: "This system is not supported.".to_owned(),
        });
    };
    let store = DebloatStore::open(&root)?;
    let mut emit = |update: ProgressUpdate| {
        progress_app.emit(Event::DebloatProgress(update));
    };
    let result = debloat::restore_all(
        executor.as_ref(),
        &store,
        request.consent,
        request.dry_run,
        &probe_run,
        &mut emit,
    )?;
    Ok(result.record)
}

pub fn debloat_relaunch_shell() -> ApiResult<bool> {
    #[cfg(target_os = "macos")]
    {
        let _ = dustbunny_core::process::command("/usr/bin/killall")
            .args(["Finder", "Dock"])
            .status();
        Ok(true)
    }
    #[cfg(windows)]
    {
        let _ = dustbunny_core::process::command("taskkill")
            .args(["/F", "/IM", "explorer.exe"])
            .status();
        let _ = dustbunny_core::process::command("cmd")
            .args(["/C", "start", "", "explorer.exe"])
            .spawn();
        Ok(true)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Ok(false)
    }
}

pub fn debloat_export_profile(
    app: &Services,
    dest_path: String,
    selection: Vec<ChangeRequest>,
) -> ApiResult<usize> {
    let root = data_root(app);
    let Some(executor) = debloat::current_executor(&root) else {
        return Err(ApiError {
            code: "unsupported".to_owned(),
            message: "This system is not supported.".to_owned(),
        });
    };
    let profile = debloat::DebloatProfile {
        version: debloat::DEBLOAT_PROFILE_VERSION,
        platform: executor.platform(),
        exported_at: dustbunny_core::now_rfc3339(),
        selection,
    };
    let encoded =
        serde_json::to_vec_pretty(&profile).map_err(|err| ApiError::from(err.to_string()))?;
    std::fs::write(&dest_path, encoded)
        .map_err(|err| ApiError::from(dustbunny_core::Error::Io(err)))?;
    Ok(profile.selection.len())
}

pub fn debloat_import_profile(app: &Services, contents: String) -> ApiResult<Vec<ChangeRequest>> {
    let root = data_root(app);
    let Some(executor) = debloat::current_executor(&root) else {
        return Err(ApiError {
            code: "unsupported".to_owned(),
            message: "This system is not supported.".to_owned(),
        });
    };
    let profile: debloat::DebloatProfile = serde_json::from_str(&contents)
        .map_err(|err| ApiError::from(format!("invalid debloat profile: {err}")))?;
    if profile.platform != executor.platform() {
        return Err(ApiError::from(format!(
            "profile targets {:?}, but this host is {:?}",
            profile.platform,
            executor.platform()
        )));
    }
    Ok(profile.selection)
}

pub fn startup_list() -> ApiResult<Vec<dustbunny_core::startup::StartupItem>> {
    Ok(dustbunny_core::startup::discover_startup_items())
}

pub fn startup_plan(
    app: &Services,
    changes: Vec<dustbunny_core::startup::StartupChangeRequest>,
) -> ApiResult<dustbunny_core::startup::StartupPlan> {
    if changes.is_empty() {
        return Err(ApiError {
            code: "empty_selection".to_owned(),
            message: "Choose at least one startup item to change.".to_owned(),
        });
    }
    let discovered = dustbunny_core::startup::discover_startup_items();
    let token = uuid::Uuid::now_v7().to_string();
    let plan = dustbunny_core::startup::build_startup_plan(&discovered, &changes, token)?;

    if let Ok(mut plans) = app.debloat.startup_plans.lock() {
        plans.retain(|_, stored| stored.created.elapsed() < PLAN_TTL);
        if plans.len() >= MAX_PLANS
            && let Some(oldest) = plans
                .iter()
                .min_by_key(|(_, stored)| stored.created)
                .map(|(token, _)| token.clone())
        {
            plans.remove(&oldest);
        }
        plans.insert(
            plan.token.clone(),
            StoredStartupPlan {
                plan: plan.clone(),
                created: Instant::now(),
            },
        );
    }
    Ok(plan)
}

pub fn startup_apply(app: &Services, plan_token: String) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&app.debloat)?;
    let stored = {
        let mut plans = app
            .debloat
            .startup_plans
            .lock()
            .map_err(|_| ApiError::from("startup plan store poisoned".to_owned()))?;
        let Some(entry) = plans.remove(&plan_token) else {
            return Err(ApiError {
                code: "expired".to_owned(),
                message: "This startup plan has expired. Review your selection again.".to_owned(),
            });
        };
        if entry.created.elapsed() >= PLAN_TTL {
            return Err(ApiError {
                code: "expired".to_owned(),
                message: "This startup plan has expired. Review your selection again.".to_owned(),
            });
        }
        entry.plan
    };

    let root = data_root(app);
    let discovered = dustbunny_core::startup::discover_startup_items();
    let record = dustbunny_core::startup::apply_startup_plan(&discovered, &stored)?;
    if let Ok(store) = DebloatStore::open(&root) {
        let _ = store.append_history(&record);
    }
    Ok(record)
}

pub fn startup_trash_orphans(
    app: &Services,
    ids: Vec<String>,
) -> ApiResult<dustbunny_core::startup::StartupOrphanCleanup> {
    let _guard = begin_run(&app.debloat)?;
    let (data_root, user_protected) = {
        let data_root = app.store.paths.root.clone();
        let user_protected: Vec<PathBuf> = app
            .settings()
            .protect_user_paths
            .iter()
            .map(PathBuf::from)
            .collect();
        (data_root, user_protected)
    };
    let app_handle = app.clone();
    let discovered = dustbunny_core::startup::discover_startup_items();
    let outcome = dustbunny_core::startup::trash_orphaned_startup_items(
        &discovered,
        &ids,
        &data_root,
        &user_protected,
    )?;
    if outcome.trashed > 0 {
        let _ = super::cleanup::append_pro_cleanup_journal(
            &data_root,
            "trash",
            "startup_orphans",
            outcome.trashed,
            outcome.result.failed,
            outcome.result.bytes,
            &dustbunny_core::now_rfc3339(),
        );
        app_handle.invalidate_cleanup_caches();
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::debloat::{Restart, TargetPlatform};

    #[test]
    fn restore_plan_preserves_unexpired_token_for_retry() {
        let state = DebloatState::default();
        let token = "token-retry";
        let stored = StoredPlan {
            plan: DebloatPlan {
                token: token.to_owned(),
                platform: TargetPlatform::MacOs,
                os_name: "macOS".to_owned(),
                changes: Vec::new(),
                skipped: Vec::new(),
                requires_admin: false,
                requires_consent: true,
                restart: Restart::None,
                warnings: Vec::new(),
                dry_run: true,
                generated_at: "2026-01-01T00:00:00Z".to_owned(),
                selection: vec![ChangeRequest {
                    id: "mac.system.spotlight-index".to_owned(),
                    enabled: false,
                }],
            },
            created: Instant::now(),
        };
        state.plans.lock().unwrap().insert(token.to_owned(), stored);

        let taken = take_plan(&state, token, false).unwrap();
        assert!(state.plans.lock().unwrap().get(token).is_none());

        restore_plan(&state, token, taken, false);
        assert!(take_plan(&state, token, false).is_ok());
    }
}
