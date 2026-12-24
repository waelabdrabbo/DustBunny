use super::cleanup::append_pro_cleanup_journal;
use super::state::AppState;
use super::{ApiError, ApiResult, Event, InFlight, Services};
use dustbunny_core::domain_cleaners::{
    DomainCleanResult, DomainCleanSelection, DomainCleanerScan, execute_domain_clean,
    finish_domain_sizes, scan_domain_cleaners_fast,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set while the background junk size pass runs.
static DOMAIN_SIZING: AtomicBool = AtomicBool::new(false);

/// Junk lists still waiting for their sizes, at most one per
/// `include_system_wide` value; a pass picks them up.
static DOMAIN_SIZE_JOBS: Mutex<Vec<DomainSizeJob>> = Mutex::new(Vec::new());

struct DomainSizeJob {
    include_system_wide: bool,
    generation: u64,
    scan: DomainCleanerScan,
    pending: Vec<PathBuf>,
}

/// List App & System Junk at once from cached folder sizes. Folders that
/// changed or were never measured come back with `sizes_pending` and their
/// last known size, and a background pass measures them and emits
/// `domain-cleaners-updated`, the way the Apps page sizes apps.
pub fn domain_cleaners_scan(
    app: &Services,
    include_system_wide: bool,
    force: Option<bool>,
) -> ApiResult<DomainCleanerScan> {
    let state: &AppState = app;
    let generation = state.domain_generation[usize::from(include_system_wide)]
        .fetch_add(1, Ordering::SeqCst)
        + 1;
    let cache = state.load_domain_size_cache();
    let fast = scan_domain_cleaners_fast(include_system_wide, &cache, force.unwrap_or(false));
    if !fast.pending_paths.is_empty() {
        if let Ok(mut jobs) = DOMAIN_SIZE_JOBS.lock()
            && !jobs.iter().any(|job| {
                job.include_system_wide == include_system_wide && job.generation > generation
            })
        {
            jobs.retain(|job| job.include_system_wide != include_system_wide);
            jobs.push(DomainSizeJob {
                include_system_wide,
                generation,
                scan: fast.scan.clone(),
                pending: fast.pending_paths,
            });
        }
        start_domain_sizing(app.clone());
    }
    Ok(fast.scan)
}

/// Run queued junk size passes on one background thread. A list built while
/// a pass runs replaces its queued job, and the running pass takes it next.
fn start_domain_sizing(app: Services) {
    if DOMAIN_SIZING.load(Ordering::Acquire) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("dustbunny-junk-size".to_owned())
        .spawn(move || {
            loop {
                let Some(running) = InFlight::claim(&DOMAIN_SIZING) else {
                    return;
                };
                while let Some(job) = DOMAIN_SIZE_JOBS.lock().ok().and_then(|mut jobs| jobs.pop()) {
                    let DomainSizeJob {
                        include_system_wide,
                        generation,
                        mut scan,
                        pending,
                    } = job;
                    let state: &AppState = &app;
                    let mut cache = state.load_domain_size_cache();
                    finish_domain_sizes(&mut scan, &pending, &mut cache);
                    state.store_domain_size_cache(cache);
                    let current = state.domain_generation[usize::from(include_system_wide)]
                        .load(Ordering::SeqCst);
                    if current == generation {
                        app.emit(Event::DomainCleaners {
                            include_system_wide,
                            scan,
                        });
                    }
                }
                drop(running);
                if DOMAIN_SIZE_JOBS.lock().map_or(true, |jobs| jobs.is_empty()) {
                    return;
                }
            }
        });
}

pub fn domain_cleaners_execute(
    app: &Services,
    selections: Vec<DomainCleanSelection>,
    permanent: bool,
    confirmed: bool,
) -> ApiResult<DomainCleanResult> {
    if !confirmed {
        return Err(ApiError {
            code: "confirmation_required".to_owned(),
            message: "executing domain cleanup requires confirmation".to_owned(),
        });
    }
    let state: &AppState = app;
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let result = execute_domain_clean(
        &selections,
        permanent,
        &state.store.paths.root,
        &user_protected,
    )
    .map_err(ApiError::from)?;
    if result.cleaned > 0 {
        let mode = if permanent { "permanent" } else { "trash" };
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            mode,
            "domain_cleaners",
            result.cleaned,
            result.failed,
            result.bytes_reclaimed,
            &result.finished_at,
        );
        state.invalidate_cleanup_caches();
    }
    Ok(result)
}
