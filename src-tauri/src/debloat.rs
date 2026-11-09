//! Tauri commands for the OS Debloater page.
//!
//! The heavy probing and system work runs on a blocking thread. Plans are
//! single-use and expire; only one apply or restore may run at a time.

use crate::commands::{ApiError, ApiResult, off_thread};
use crate::state::AppState;
use dustbunny_core::debloat::{
    self, ChangeRequest, DebloatOverview, DebloatPlan, DebloatStore, HistoryRecord, ProgressUpdate,
    catalog_for,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

const PLAN_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_PLANS: usize = 4;
const HISTORY_LIMIT: usize = 40;

struct StoredPlan {
    plan: DebloatPlan,
    created: Instant,
}

#[derive(Default)]
pub struct DebloatState {
    plans: Mutex<HashMap<String, StoredPlan>>,
    running: Arc<AtomicBool>,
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

fn data_root(app: &AppHandle) -> PathBuf {
    app.state::<AppState>().store.paths.root.clone()
}

fn store_for(app: &AppHandle) -> ApiResult<DebloatStore> {
    DebloatStore::open(&data_root(app)).map_err(ApiError::from)
}

fn unsupported_overview() -> DebloatOverview {
    debloat::unsupported_overview()
}

#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    pub selection: Vec<ChangeRequest>,
}

#[derive(Debug, Deserialize)]
pub struct ApplyRequest {
    pub token: String,
    #[serde(default)]
    pub consent: bool,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Deserialize)]
pub struct RestoreRequest {
    pub history_id: String,
    #[serde(default)]
    pub tweak_ids: Vec<String>,
    #[serde(default)]
    pub consent: bool,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Deserialize)]
pub struct RestoreAllRequest {
    #[serde(default)]
    pub consent: bool,
    #[serde(default)]
    pub dry_run: bool,
}

#[tauri::command]
pub async fn debloat_overview(app: AppHandle) -> ApiResult<DebloatOverview> {
    let root = data_root(&app);
    off_thread("debloat overview", move || {
        let Some(executor) = debloat::current_executor(&root) else {
            return Ok(unsupported_overview());
        };
        let mut catalog = catalog_for(executor.platform());
        debloat::validate(&catalog)?;
        let probe = executor.probe(&mut catalog)?;
        let store = DebloatStore::open(&root)?;
        let baseline = store.load_baseline()?;
        let history = store.read_history(HISTORY_LIMIT)?;
        Ok(debloat::overview(&catalog, &probe, &baseline, history))
    })
    .await
}

#[tauri::command]
pub async fn debloat_plan(
    app: AppHandle,
    state: State<'_, DebloatState>,
    request: PlanRequest,
) -> ApiResult<DebloatPlan> {
    let root = data_root(&app);
    let selection = request.selection;
    let plan = off_thread("debloat plan", move || {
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
        let probe = executor.probe(&mut catalog)?;
        let store = DebloatStore::open(&root)?;
        let baseline = store.load_baseline()?;
        let token = uuid::Uuid::now_v7().to_string();
        let plan = debloat::build_plan(&catalog, &probe, &baseline, &selection, &token)?;
        Ok((plan, selection))
    })
    .await?;

    let (plan, selection) = plan;
    let token = plan.token.clone();
    if let Ok(mut plans) = state.plans.lock() {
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

#[tauri::command]
pub async fn debloat_apply(
    app: AppHandle,
    state: State<'_, DebloatState>,
    request: ApplyRequest,
) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&state)?;
    let stored = {
        let mut plans = state
            .plans
            .lock()
            .map_err(|_| ApiError::from("debloat plan lock poisoned".to_owned()))?;
        if request.dry_run {
            plans.get(&request.token).map(|stored| StoredPlan {
                plan: stored.plan.clone(),
                created: stored.created,
            })
        } else {
            plans.remove(&request.token)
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
    let selection = stored.plan.selection.clone();
    if selection.is_empty() {
        return Err(ApiError {
            code: "empty_selection".to_owned(),
            message: "There are no executable changes in that review.".to_owned(),
        });
    }
    let root = data_root(&app);
    let progress_app = app.clone();
    let run_id = uuid::Uuid::now_v7().to_string();
    let probe_run = run_id.clone();
    let record = off_thread("debloat apply", move || {
        let Some(executor) = debloat::current_executor(&root) else {
            return Err(ApiError {
                code: "unsupported".to_owned(),
                message: "This system is not supported.".to_owned(),
            });
        };
        let store = DebloatStore::open(&root)?;
        let mut emit = |update: ProgressUpdate| {
            let _ = progress_app.emit("debloat-progress", update);
        };
        let result = debloat::apply_selection(
            executor.as_ref(),
            &store,
            &selection,
            request.consent,
            request.dry_run,
            &probe_run,
            &mut emit,
        )?;
        Ok(result.record)
    })
    .await?;
    Ok(record)
}

#[tauri::command]
pub async fn debloat_history(app: AppHandle) -> ApiResult<Vec<HistoryRecord>> {
    off_thread("debloat history", move || {
        let store = store_for(&app)?;
        Ok(store.read_history(HISTORY_LIMIT)?)
    })
    .await
}

#[tauri::command]
pub async fn debloat_restore(
    app: AppHandle,
    state: State<'_, DebloatState>,
    request: RestoreRequest,
) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&state)?;
    let root = data_root(&app);
    let progress_app = app.clone();
    let run_id = uuid::Uuid::now_v7().to_string();
    let probe_run = run_id.clone();
    off_thread("debloat restore", move || {
        let Some(executor) = debloat::current_executor(&root) else {
            return Err(ApiError {
                code: "unsupported".to_owned(),
                message: "This system is not supported.".to_owned(),
            });
        };
        let store = DebloatStore::open(&root)?;
        let mut emit = |update: ProgressUpdate| {
            let _ = progress_app.emit("debloat-progress", update);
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
    })
    .await
}

#[tauri::command]
pub async fn debloat_restore_all(
    app: AppHandle,
    state: State<'_, DebloatState>,
    request: RestoreAllRequest,
) -> ApiResult<HistoryRecord> {
    let _guard = begin_run(&state)?;
    let root = data_root(&app);
    let progress_app = app.clone();
    let run_id = uuid::Uuid::now_v7().to_string();
    let probe_run = run_id.clone();
    off_thread("debloat restore all", move || {
        let Some(executor) = debloat::current_executor(&root) else {
            return Err(ApiError {
                code: "unsupported".to_owned(),
                message: "This system is not supported.".to_owned(),
            });
        };
        let store = DebloatStore::open(&root)?;
        let mut emit = |update: ProgressUpdate| {
            let _ = progress_app.emit("debloat-progress", update);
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
    })
    .await
}
