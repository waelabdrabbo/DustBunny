//! Local AI models, container engines, Xcode data and package caches, and the
//! build output of the projects on this disk.

use super::cleanup::append_pro_cleanup_journal;
use super::state::AppState;
use super::{ApiError, ApiResult, Event, Services};
use dustbunny_core::cleanup::CleanupResult;
use dustbunny_core::runtimes::projects::*;
use dustbunny_core::runtimes::*;
use dustbunny_core::settings::DeleteMode;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn runtimes_probe(app: &Services, force: Option<bool>) -> ApiResult<Vec<RuntimeGroup>> {
    let state: &AppState = app;
    let environment = RuntimeEnvironment::discover()
        .with_sizes(Arc::clone(&state.runtime_sizes), SizeMode::Cached);
    let probe = Arc::new(dustbunny_core::runtimes::probe(&environment));
    let groups = probe.groups.clone();
    if let Ok(mut slot) = state.runtime_probe.lock()
        && slot.as_ref().is_none_or(|current| !current.is_sized())
    {
        *slot = Some(Arc::clone(&probe));
    }
    if force.unwrap_or(false) || !probe.is_sized() {
        spawn_runtime_size_pass(app, force.unwrap_or(false));
    }
    Ok(groups)
}

/// Measure the stores a cached probe left unmeasured, then tell the UI.
fn spawn_runtime_size_pass(app: &Services, refresh: bool) {
    let state: &AppState = app;
    if refresh {
        state.runtime_refresh.store(true, Ordering::Release);
    }
    if state.runtime_sizing.swap(true, Ordering::AcqRel) {
        return;
    }
    let worker = app.clone();
    let spawned = std::thread::Builder::new()
        .name("dustbunny-runtimes-size".to_owned())
        .spawn(move || {
            let state: &AppState = &worker;
            let _sizing = SizingPass(&state.runtime_sizing);
            loop {
                let generation = state.runtime_generation.load(Ordering::Acquire);
                let refresh = state.runtime_refresh.swap(false, Ordering::AcqRel);
                let mode = if refresh {
                    SizeMode::Refresh
                } else {
                    SizeMode::Measure
                };
                let environment = RuntimeEnvironment::discover()
                    .with_sizes(Arc::clone(&state.runtime_sizes), mode);
                let _gate = state
                    .runtime_probe_gate
                    .lock()
                    .unwrap_or_else(|err| err.into_inner());
                let probe = Arc::new(dustbunny_core::runtimes::probe(&environment));
                if state.runtime_generation.load(Ordering::Acquire) == generation {
                    if let Ok(mut slot) = state.runtime_probe.lock() {
                        *slot = Some(Arc::clone(&probe));
                    }
                    if let Ok(sizes) = state.runtime_sizes.lock()
                        && let Err(err) = sizes.save(&state.store.paths.root)
                    {
                        tracing::warn!(?err, "cannot save runtime size cache");
                    }
                    worker.emit(Event::RuntimesUpdated(probe.groups.clone()));
                }
                if !state.runtime_refresh.load(Ordering::Acquire) {
                    break;
                }
            }
        });
    if spawned.is_err() {
        state.runtime_sizing.store(false, Ordering::Release);
    }
}

struct SizingPass<'a>(&'a AtomicBool);

impl Drop for SizingPass<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// A probe whose every item size is measured, so a plan never prices an item
/// it has not sized. Waits for a measuring pass already in flight instead of
/// walking the same stores twice.
fn sized_runtime_probe(
    state: &AppState,
    environment: &RuntimeEnvironment,
    ids: &[String],
) -> Arc<RuntimeProbe> {
    let generation = state.runtime_generation.load(Ordering::Acquire);
    let _gate = state
        .runtime_probe_gate
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    if let Some(probe) = state
        .runtime_probe
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().cloned())
        .filter(|probe| probe.is_sized_for(ids))
    {
        return probe;
    }
    let probe = Arc::new(dustbunny_core::runtimes::probe(environment));
    if state.runtime_generation.load(Ordering::Acquire) == generation
        && let Ok(mut slot) = state.runtime_probe.lock()
    {
        *slot = Some(Arc::clone(&probe));
    }
    probe
}

pub fn runtimes_plan(app: &Services, item_ids: Vec<String>) -> ApiResult<RuntimePlan> {
    let state: &AppState = app;
    let environment = RuntimeEnvironment::discover()
        .with_sizes(Arc::clone(&state.runtime_sizes), SizeMode::Measure);
    let probe = sized_runtime_probe(state, &environment, &item_ids);
    let plan = Arc::new(dustbunny_core::runtimes::plan(
        &environment,
        &probe,
        &item_ids,
    )?);
    if let Ok(mut slot) = state.runtime_plans.lock() {
        slot.retain(|_, existing| !existing.is_expired());
        slot.insert(plan.token.clone(), Arc::clone(&plan));
    }
    Ok((*plan).clone())
}

pub fn runtimes_execute(
    app: &Services,
    plan_token: String,
    mode: Option<DeleteMode>,
    confirmed: Option<bool>,
) -> ApiResult<RuntimeExecuteResult> {
    let state: &AppState = app;
    let plan = state
        .runtime_plans
        .lock()
        .ok()
        .and_then(|mut slot| slot.remove(&plan_token))
        .ok_or_else(|| ApiError::from("runtime cleanup plan expired; review again".to_owned()))?;
    let environment = RuntimeEnvironment::discover();
    let progress_app = app.clone();
    // A measuring pass that started before this review must not publish
    // groups that describe what is about to be removed.
    state.runtime_generation.fetch_add(1, Ordering::AcqRel);
    let measured_roots = plan.measured_roots();
    let delete_mode = mode.unwrap_or(DeleteMode::Trash);
    let is_confirmed = confirmed.unwrap_or(delete_mode == DeleteMode::Trash);
    let result = dustbunny_core::runtimes::execute_with_mode(
        &environment,
        &plan,
        delete_mode,
        is_confirmed,
        &state.store.paths.root,
        &mut |event| {
            progress_app.emit(Event::RuntimesProgress(event.clone()));
        },
    )?;
    drop_measured_sizes(state, &measured_roots);
    state.invalidate_cleanup_caches();
    Ok(result)
}

/// Forget the sizes of stores a cleanup changed, so the next probe measures
/// them again instead of reporting what was just removed.
fn drop_measured_sizes(state: &AppState, roots: &[PathBuf]) {
    state.runtime_generation.fetch_add(1, Ordering::AcqRel);
    if let Ok(mut slot) = state.runtime_probe.lock() {
        *slot = None;
    }
    let _gate = state
        .runtime_probe_gate
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    if let Ok(mut sizes) = state.runtime_sizes.lock() {
        sizes.remove_under(roots);
        if let Err(err) = sizes.save(&state.store.paths.root) {
            tracing::warn!(?err, "cannot save runtime size cache");
        }
    }
}

pub fn runtimes_sweep_projects(
    app: &Services,
    roots: Option<Vec<String>>,
) -> ApiResult<ProjectSweepResult> {
    let state: &AppState = app;
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.project_sweep_cancel.lock()
        && let Some(prev) = slot.replace(cancel.clone())
    {
        prev.store(true, Ordering::Relaxed);
    }
    let search_roots: Vec<PathBuf> = match roots {
        Some(list) if !list.is_empty() => list
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect(),
        _ => {
            let home = dustbunny_core::volumes::home_dir()
                .ok_or_else(|| ApiError::from("cannot resolve home directory".to_owned()))?;
            default_project_roots(&home)
        }
    };
    let progress_app = app.clone();
    let result = sweep_project_artifacts_with_progress(
        &search_roots,
        Some(&state.runtime_sizes),
        Some(&cancel),
        |progress| {
            progress_app.emit(Event::ProjectSweep(progress.clone()));
        },
    );
    if let Ok(mut slot) = state.project_sweep_cancel.lock()
        && slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &cancel))
    {
        *slot = None;
    }
    Ok(result)
}

pub fn runtimes_cancel_project_sweep(state: &AppState) -> bool {
    if let Ok(slot) = state.project_sweep_cancel.lock()
        && let Some(flag) = slot.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

/// Drop the cached artifact sizes a cleanup removed. A rejected or failed
/// cleanup leaves every measured folder in place, so the cache stays valid.
fn invalidate_removed_project_sizes(
    sizes: &dustbunny_core::runtimes::SharedSizeCache,
    removed: usize,
    targets: &[PathBuf],
) {
    if removed == 0 {
        return;
    }
    if let Ok(mut sizes) = sizes.lock() {
        sizes.remove_under(targets);
    }
}

pub fn runtimes_clean_project_artifacts(
    app: &Services,
    paths: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    let state: &AppState = app;
    let home = dustbunny_core::volumes::home_dir()
        .ok_or_else(|| ApiError::from("cannot resolve home directory".to_owned()))?;
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let target_paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let result = clean_project_artifacts(
        &target_paths,
        &[home],
        mode,
        confirmed,
        &state.store.paths.root,
        &user_protected,
    )
    .map_err(ApiError::from)?;
    if result.removed > 0 {
        invalidate_removed_project_sizes(&state.runtime_sizes, result.removed, &target_paths);
        let mode_str = if mode == DeleteMode::Permanent {
            "permanent"
        } else {
            "trash"
        };
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            mode_str,
            "project_artifacts",
            result.removed,
            result.failed,
            result.bytes,
            &result.finished_at,
        );
        state.invalidate_cleanup_caches();
    }
    Ok(result)
}
