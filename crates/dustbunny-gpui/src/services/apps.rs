//! The installed applications: the inventory, removing what they leave, and
//! the extensions and login items beside them.

use super::cleanup::append_pro_cleanup_journal;
use super::state::AppState;
use super::{ApiError, ApiResult, Event, InFlight, Services, app_icon};
use dustbunny_core::apps::*;
use dustbunny_core::cleanup::CleanupResult;
use dustbunny_core::settings::DeleteMode;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn load_apps(state: &AppState) -> Vec<InstalledAppRecord> {
    if let Some(apps) = state.cached_apps() {
        return apps;
    }
    let apps = list_apps();
    state.store_apps(apps.clone());
    apps
}

/// Serializes inventory builds: a caller that arrives while one is being built
/// waits for it and reads the result instead of building another.
static APPS_LIST_GATE: Mutex<()> = Mutex::new(());

/// Set while the background size pass runs.
static APPS_SIZING: AtomicBool = AtomicBool::new(false);

/// The newest inventory still waiting for its sizes; a pass picks it up.
static APPS_SIZE_JOB: Mutex<Option<AppsSizeJob>> = Mutex::new(None);

struct AppsSizeJob {
    generation: u64,
    records: Vec<InstalledAppRecord>,
    pending: Vec<PathBuf>,
    cache: AppSizeCache,
}

pub fn apps_list(app: &Services, force: Option<bool>) -> ApiResult<Vec<InstalledAppRecord>> {
    Ok(apps_inventory(app, force.unwrap_or(false)))
}

/// The installed-apps inventory every feature shares: the cached one while it
/// is fresh, otherwise a fast build whose missing sizes a background pass
/// fills in (`apps-updated`). Blocking; call it off the main thread.
fn apps_inventory(app: &Services, forced: bool) -> Vec<InstalledAppRecord> {
    let state: &AppState = app;
    let _building = APPS_LIST_GATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !forced && let Some(apps) = state.cached_apps() {
        return apps;
    }
    let generation = state.next_apps_generation();
    let previous_cache = state.load_apps_size_cache();
    let fast = if forced {
        discover_apps_fast_forced(&previous_cache)
    } else {
        discover_apps_fast(&previous_cache)
    };
    let job_cache = if forced {
        AppSizeCache::default()
    } else {
        previous_cache
    };
    let records = fast.records;
    state.store_apps(records.clone());
    if !fast.pending_paths.is_empty() {
        if let Ok(mut job) = APPS_SIZE_JOB.lock() {
            *job = Some(AppsSizeJob {
                generation,
                records: records.clone(),
                pending: fast.pending_paths,
                cache: job_cache,
            });
        }
        start_apps_sizing(app);
    }
    records
}

/// Run the queued size pass on one background thread. A list built while a
/// pass runs replaces the queued job, and the running pass takes it next.
fn start_apps_sizing(app: &Services) {
    let app = app.clone();
    if APPS_SIZING.load(Ordering::Acquire) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("dustbunny-apps-size".to_owned())
        .spawn(move || {
            loop {
                let Some(running) = InFlight::claim(&APPS_SIZING) else {
                    return;
                };
                while let Some(job) = APPS_SIZE_JOB.lock().ok().and_then(|mut slot| slot.take()) {
                    let AppsSizeJob {
                        generation,
                        mut records,
                        pending,
                        mut cache,
                    } = job;
                    finish_pending_sizes(&mut records, &pending, &mut cache);
                    let state: &AppState = &app;
                    state.store_apps_size_cache(cache);
                    if state.apps_generation() == generation
                        && let Some(apps) = state.merge_app_sizes(&records)
                    {
                        app.emit(Event::AppsUpdated(apps));
                    }
                }
                drop(running);
                if APPS_SIZE_JOB.lock().map_or(true, |slot| slot.is_none()) {
                    return;
                }
            }
        });
}

/// Bring the cached inventory in line after an action on one app, keeping
/// every other app and its icon.
fn refresh_cached_app(state: &AppState, app_id: &str, uninstalled: bool) {
    let Some(record) = state.find_cached_app(app_id) else {
        return;
    };
    let mut cache = state.load_apps_size_cache();
    match refresh_app_record(record, &mut cache, uninstalled) {
        Some(record) => state.update_cached_app(&record),
        None => state.remove_cached_app(app_id),
    }
    state.store_apps_size_cache(cache);
}

pub fn apps_icon(
    app: &Services,
    app_id: String,
    size_px: Option<u32>,
) -> ApiResult<Option<String>> {
    let state: &AppState = app;
    let size = size_px.unwrap_or(64).clamp(16, 256);
    let cache_key = format!("{app_id}:{size}");
    if let Ok(cache) = state.app_icons.lock()
        && let Some(cached) = cache.get(&cache_key)
    {
        return Ok(cached.clone());
    }
    let Some(record) = state.find_cached_app(&app_id) else {
        return Ok(None);
    };
    if record.install_path.trim().is_empty() && record.icon_hint.is_none() {
        return Ok(None);
    }
    let icon = app_icon::icon_data_url_for_app(
        Path::new(&record.install_path),
        record.icon_hint.as_deref(),
        size,
    );
    if let Ok(mut cache) = state.app_icons.lock() {
        cache.insert(cache_key, icon.clone());
    }
    Ok(icon)
}

pub fn apps_plan(
    app: &Services,
    app_id: String,
    mode: AppActionMode,
    selected_paths_b64: Vec<String>,
) -> ApiResult<AppActionPlan> {
    let state: &AppState = app;
    let mut record = state
        .find_cached_app(&app_id)
        .or_else(|| {
            load_apps(state)
                .into_iter()
                .find(|record| record.id == app_id)
        })
        .ok_or_else(|| ApiError {
            code: "not_found".to_owned(),
            message: format!("application {app_id} is not installed"),
        })?;
    if record.sizes_pending {
        let mut size_cache = state.load_apps_size_cache();
        measure_single_app(&mut record, &mut size_cache);
        state.store_apps_size_cache(size_cache);
        state.update_cached_app(&record);
    }
    let plan = Arc::new(plan_app_action(&record, mode, &selected_paths_b64)?);
    if let Ok(mut slot) = state.app_plans.lock() {
        slot.retain(|_, existing| existing.app_id != plan.app_id);
        slot.insert(plan.token.clone(), Arc::clone(&plan));
    }
    Ok((*plan).clone())
}

fn restore_app_plan(state: &AppState, plan: &Arc<AppActionPlan>) {
    if let Ok(mut slot) = state.app_plans.lock() {
        slot.insert(plan.token.clone(), Arc::clone(plan));
    }
}

pub fn apps_quit(app: &Services, app_id: String) -> ApiResult<InstalledAppRecord> {
    let state: &AppState = app;
    let mut record = match state.find_cached_app(&app_id) {
        Some(cached) => cached,
        None => list_apps()
            .into_iter()
            .find(|record| record.id == app_id)
            .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
    };
    refresh_app_status(&mut record);
    if record.running {
        let _ = quit_app(&record)?;
        refresh_app_status(&mut record);
    }
    state.update_cached_app(&record);
    Ok(record)
}

pub fn apps_uninstall_cask(app: &Services, app_id: String) -> ApiResult<String> {
    let state: &AppState = app;
    let mut record = match state.find_cached_app(&app_id) {
        Some(cached) => cached,
        None => list_apps()
            .into_iter()
            .find(|record| record.id == app_id)
            .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
    };
    refresh_app_status(&mut record);
    if record.protected {
        return Err(ApiError::from(format!(
            "{} is a protected system application",
            record.name
        )));
    }
    if record.running {
        return Err(ApiError::from(format!(
            "{} is running; quit it before uninstalling",
            record.name
        )));
    }
    let cask = record.cask_name.as_deref().ok_or_else(|| {
        ApiError::from(format!("{} is not managed by Homebrew Cask", record.name))
    })?;
    let output = uninstall_homebrew_cask(cask)?;
    state.invalidate_cleanup_caches();
    refresh_cached_app(state, &app_id, true);
    Ok(output)
}

pub fn apps_orphaned_leftovers(
    app: &Services,
) -> ApiResult<Vec<dustbunny_core::macos_extensions::OrphanedLeftoverGroup>> {
    // Owned paths come from the shared inventory the Apps list already
    // built, instead of discovering every app a second time.
    let apps = apps_inventory(app, false);
    let env = dustbunny_core::apps::AppEnvironment::discover();
    Ok(dustbunny_core::macos_extensions::discover_orphaned_leftovers_for(&env, &apps))
}

pub fn apps_clean_orphaned_leftovers(
    app: &Services,
    paths: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    let state: &AppState = app;
    let env = dustbunny_core::apps::AppEnvironment::discover();
    let user_protected: Vec<std::path::PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    let result = dustbunny_core::macos_extensions::clean_orphaned_leftovers(
        &env,
        &paths,
        mode,
        confirmed,
        &state.store.paths.root,
        &user_protected,
    )?;
    if result.removed > 0 {
        let mode_str = if mode == DeleteMode::Permanent {
            "permanent"
        } else {
            "trash"
        };
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            mode_str,
            "apps_leftovers",
            result.removed,
            result.failed,
            result.bytes,
            &result.finished_at,
        );
    }
    state.invalidate_cleanup_caches();
    Ok(result)
}

pub fn apps_extensions_list()
-> ApiResult<Vec<dustbunny_core::macos_extensions::SystemExtensionItem>> {
    Ok(dustbunny_core::macos_extensions::list_system_extensions())
}

pub fn apps_login_items_list()
-> ApiResult<Vec<dustbunny_core::macos_extensions::SystemExtensionItem>> {
    Ok(dustbunny_core::macos_extensions::list_login_items()?)
}

pub fn apps_extension_toggle(id: String, enabled: bool) -> ApiResult<()> {
    dustbunny_core::macos_extensions::toggle_system_extension(&id, enabled)?;
    Ok(())
}

pub fn apps_extension_remove(
    app: &Services,
    path: String,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    let state: &AppState = app;
    let user_protected: Vec<std::path::PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    let result = dustbunny_core::macos_extensions::remove_system_extension(
        &path,
        mode,
        confirmed,
        &state.store.paths.root,
        &user_protected,
    )?;
    if result.removed > 0 {
        let mode_str = if mode == DeleteMode::Permanent {
            "permanent"
        } else {
            "trash"
        };
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            mode_str,
            "apps_extensions",
            result.removed,
            result.failed,
            result.bytes,
            &result.finished_at,
        );
    }
    state.invalidate_cleanup_caches();
    Ok(result)
}

pub fn apps_space_tools_inspect(
    app: &Services,
    app_id: String,
) -> ApiResult<dustbunny_core::apps::AppSpaceToolsReport> {
    let state: &AppState = app;
    let record = match state.find_cached_app(&app_id) {
        Some(cached) => cached,
        None => list_apps()
            .into_iter()
            .find(|record| record.id == app_id)
            .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
    };
    Ok(dustbunny_core::apps::inspect_app_space_tools(&record)?)
}

pub fn apps_thin_binaries(
    app: &Services,
    app_id: String,
    keep_arch: String,
    confirmed: bool,
) -> ApiResult<dustbunny_core::apps::SpaceToolResult> {
    let state: &AppState = app;
    let mut record = match state.find_cached_app(&app_id) {
        Some(cached) => cached,
        None => list_apps()
            .into_iter()
            .find(|record| record.id == app_id)
            .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
    };
    refresh_app_status(&mut record);
    let result = dustbunny_core::apps::thin_app_binaries(&record, &keep_arch, confirmed)?;
    if result.processed > 0 {
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            "permanent",
            "apps_thin_binaries",
            result.processed,
            result.failed,
            result.bytes_reclaimed,
            &dustbunny_core::now_rfc3339(),
        );
        state.invalidate_cleanup_caches();
        refresh_cached_app(state, &app_id, false);
    }
    Ok(result)
}

pub fn apps_strip_localizations(
    app: &Services,
    app_id: String,
    keep_codes: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<dustbunny_core::apps::SpaceToolResult> {
    let state: &AppState = app;
    let mut record = match state.find_cached_app(&app_id) {
        Some(cached) => cached,
        None => list_apps()
            .into_iter()
            .find(|record| record.id == app_id)
            .ok_or_else(|| ApiError::from(format!("application {app_id} not found")))?,
    };
    refresh_app_status(&mut record);
    let result = dustbunny_core::apps::strip_app_localizations(
        &record,
        &keep_codes,
        mode,
        confirmed,
        &state.store.paths.root,
    )?;
    if result.processed > 0 {
        let mode_str = if mode == DeleteMode::Permanent {
            "permanent"
        } else {
            "trash"
        };
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            mode_str,
            "apps_localizations",
            result.processed,
            result.failed,
            result.bytes_reclaimed,
            &dustbunny_core::now_rfc3339(),
        );
        state.invalidate_cleanup_caches();
        refresh_cached_app(state, &app_id, false);
    }
    Ok(result)
}

pub fn apps_execute(
    app: &Services,
    plan_token: String,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    let state: &AppState = app;
    let plan = state
        .app_plans
        .lock()
        .ok()
        .and_then(|mut slot| slot.remove(&plan_token))
        .ok_or_else(|| ApiError::from("app action plan expired; review again".to_owned()))?;
    match execute_app_plan(state, &plan, mode, confirmed) {
        Ok(result) => {
            state.invalidate_cleanup_caches();
            refresh_cached_app(state, &plan.app_id, plan.mode == AppActionMode::Uninstall);
            Ok(result)
        }
        Err(err) => {
            restore_app_plan(state, &plan);
            Err(ApiError::from(err))
        }
    }
}

pub fn apps_execute_batch(
    app: &Services,
    plan_tokens: Vec<String>,
    mode: DeleteMode,
    confirmed: bool,
) -> ApiResult<CleanupResult> {
    let state: &AppState = app;
    let mut plans = Vec::with_capacity(plan_tokens.len());
    {
        let mut slot = state
            .app_plans
            .lock()
            .map_err(|_| ApiError::from("app plan store lock poisoned".to_owned()))?;
        for token in &plan_tokens {
            match slot.remove(token) {
                Some(plan) => plans.push(plan),
                None => {
                    for taken in plans {
                        slot.insert(taken.token.clone(), taken);
                    }
                    return Err(ApiError::from(
                        "app action plan expired; review again".to_owned(),
                    ));
                }
            }
        }
    }
    match execute_app_plans_batch(state, &plans, mode, confirmed) {
        Ok(result) => {
            state.invalidate_cleanup_caches();
            for plan in &plans {
                refresh_cached_app(state, &plan.app_id, plan.mode == AppActionMode::Uninstall);
            }
            Ok(result)
        }
        Err(err) => {
            for plan in &plans {
                restore_app_plan(state, plan);
            }
            Err(ApiError::from(err))
        }
    }
}

fn execute_app_plans_batch(
    state: &AppState,
    plans: &[Arc<AppActionPlan>],
    mode: DeleteMode,
    confirmed: bool,
) -> dustbunny_core::Result<CleanupResult> {
    let environment = AppEnvironment::discover();
    let mut fallback_inventory: Option<Vec<dustbunny_core::apps::InstalledAppRecord>> = None;
    let mut records = Vec::with_capacity(plans.len());
    for plan in plans {
        let mut record = match state.find_cached_app(&plan.app_id) {
            Some(cached) => cached,
            None => {
                let inventory =
                    fallback_inventory.get_or_insert_with(|| list_apps_with(&environment));
                inventory
                    .iter()
                    .find(|record| record.id == plan.app_id)
                    .cloned()
                    .ok_or_else(|| {
                        dustbunny_core::Error::NotFound(format!("application {}", plan.app_id))
                    })?
            }
        };
        refresh_app_status(&mut record);
        records.push(record);
    }
    let pairs: Vec<(&dustbunny_core::apps::InstalledAppRecord, &AppActionPlan)> =
        records.iter().zip(plans.iter().map(Arc::as_ref)).collect();
    execute_app_actions_batch(
        &environment,
        &pairs,
        mode,
        confirmed,
        &state.store.paths.root,
    )
}

fn execute_app_plan(
    state: &AppState,
    plan: &AppActionPlan,
    mode: DeleteMode,
    confirmed: bool,
) -> dustbunny_core::Result<CleanupResult> {
    let environment = AppEnvironment::discover();
    let mut record = match state.find_cached_app(&plan.app_id) {
        Some(cached) => cached,
        None => list_apps_with(&environment)
            .into_iter()
            .find(|record| record.id == plan.app_id)
            .ok_or_else(|| {
                dustbunny_core::Error::NotFound(format!("application {}", plan.app_id))
            })?,
    };
    refresh_app_status(&mut record);
    execute_app_action(
        &environment,
        &record,
        plan,
        mode,
        confirmed,
        &state.store.paths.root,
    )
}
