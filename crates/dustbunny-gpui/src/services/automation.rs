use super::cleanup::append_pro_cleanup_journal;
use super::state::AppState;
use super::volumes::scan_running;
use super::{ApiError, ApiResult, Event, InFlight, Services};
use dustbunny_core::automation::{
    HygieneRule, HygieneRulePreview, HygieneRuleRunResult, evaluate_hygiene_rule,
    execute_hygiene_rule,
};
use dustbunny_core::scan::{ScanRequest, prepare_scan, run_scan};
use dustbunny_core::store::SnapshotMeta;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

pub fn hygiene_rule_preview(app: &Services, rule: HygieneRule) -> ApiResult<HygieneRulePreview> {
    let state: &AppState = app;
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    evaluate_hygiene_rule(
        &rule,
        &state.store.paths.root,
        &user_protected,
        dustbunny_core::automation::now_unix(),
    )
    .map_err(ApiError::from)
}

pub fn hygiene_rule_run(
    app: &Services,
    rule: HygieneRule,
    dry_run: bool,
) -> ApiResult<HygieneRuleRunResult> {
    let state: &AppState = app;
    run_hygiene_rule_now(state, &rule, dry_run)
}

fn run_hygiene_rule_now(
    state: &AppState,
    rule: &HygieneRule,
    dry_run: bool,
) -> ApiResult<HygieneRuleRunResult> {
    // The manual run and the scheduled pass share one rule set; both walking
    // the same folder would trash one set of files twice.
    let _running = if dry_run {
        None
    } else {
        Some(
            InFlight::claim(&state.hygiene_running).ok_or_else(|| ApiError {
                code: "busy".to_owned(),
                message: "a hygiene rule run is already in progress".to_owned(),
            })?,
        )
    };
    let user_protected: Vec<PathBuf> = state
        .settings()
        .protect_user_paths
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let now = dustbunny_core::automation::now_unix();
    let result = execute_hygiene_rule(rule, &state.store.paths.root, &user_protected, dry_run, now)
        .map_err(ApiError::from)?;
    if !dry_run && result.trashed > 0 {
        let _ = append_pro_cleanup_journal(
            &state.store.paths.root,
            "trash",
            &format!("rule:{}", rule.id),
            result.trashed,
            result.failed,
            result.bytes,
            &result.ran_at,
        );
        let _ = state.update_settings(|settings| {
            if let Some(existing) = settings.hygiene_rules.iter_mut().find(|r| r.id == rule.id) {
                existing.last_run_at = Some(now);
            }
        });
        state.invalidate_cleanup_caches();
    }
    Ok(result)
}

pub fn scheduled_scan_run_now(app: &Services) -> ApiResult<SnapshotMeta> {
    run_scheduled_scan_sync(app)
}

/// Run the scheduled scan once. The run is stamped when it starts, so a scan
/// that fails waits for its next slot instead of retrying every minute, and it
/// uses half the workers so it stays out of the way of whatever the user does.
pub fn run_scheduled_scan_sync(app: &Services) -> ApiResult<SnapshotMeta> {
    let state: &AppState = app;
    let Some(_running) = InFlight::claim(&state.scheduled_scan_running) else {
        return Err(ApiError {
            code: "busy".to_owned(),
            message: "a scheduled scan is already running".to_owned(),
        });
    };
    let settings = state
        .update_settings(|settings| {
            settings.scheduled_scan.last_run_at = Some(dustbunny_core::automation::now_unix());
        })
        .map_err(ApiError::from)?;
    let roots: Vec<PathBuf> = if settings.scheduled_scan.roots.is_empty() {
        vec![
            dustbunny_core::volumes::home_dir()
                .ok_or_else(|| ApiError::from("cannot resolve home directory".to_owned()))?,
        ]
    } else {
        settings
            .scheduled_scan
            .roots
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .collect()
    };
    if roots.is_empty() {
        return Err(ApiError::from(
            "no valid roots configured for scheduled scan".to_owned(),
        ));
    }
    let mut options = settings.to_scan_options();
    options.live_updates = false;
    options.workers = (options.workers / 2).max(1);
    let request = ScanRequest { roots, options };
    let prepared = prepare_scan(request).map_err(ApiError::from)?;
    let outcome = run_scan(&prepared, |_| {}).map_err(ApiError::from)?;
    let finished = dustbunny_core::now_rfc3339();
    let meta = state
        .store
        .save_record(&prepared, &outcome, &finished)
        .map_err(ApiError::from)?;
    app.emit(Event::ScheduledScanFinished(Box::new(meta.clone())));
    super::alerts::check_growth_after_scan(app, &meta);
    Ok(meta)
}

pub(super) fn run_due_automation(app: &Services) {
    if scan_running(app) {
        return;
    }
    let state: &AppState = app;
    let settings = state.settings();
    let now = dustbunny_core::automation::now_unix();

    if !state.scheduled_scan_running.load(Ordering::Acquire)
        && dustbunny_core::automation::is_scheduled_scan_due(&settings.scheduled_scan, now)
    {
        let app_clone = app.clone();
        let _ = std::thread::Builder::new()
            .name("dustbunny-scheduled-scan".to_owned())
            .spawn(move || {
                dustbunny_core::platform::lower_thread_priority();
                if let Err(err) = run_scheduled_scan_sync(&app_clone) {
                    tracing::warn!(?err, "scheduled background scan failed");
                }
            });
    }

    let due_rules: Vec<_> = settings
        .hygiene_rules
        .iter()
        .filter(|rule| dustbunny_core::automation::is_rule_due(rule, now))
        .cloned()
        .collect();
    if due_rules.is_empty() || state.hygiene_running.load(Ordering::Acquire) {
        return;
    }

    let data_root = state.store.paths.root.clone();
    let user_protected: Vec<std::path::PathBuf> = settings
        .protect_user_paths
        .iter()
        .map(std::path::PathBuf::from)
        .collect();
    let app_clone = app.clone();
    let _ = std::thread::Builder::new()
        .name("dustbunny-hygiene-rules".to_owned())
        .spawn(move || {
            let st: &AppState = &app_clone;
            let Some(_running) = InFlight::claim(&st.hygiene_running) else {
                return;
            };
            let due_ids: Vec<String> = due_rules.iter().map(|rule| rule.id.clone()).collect();
            let stamped = st.update_settings(|current| {
                for rule in &mut current.hygiene_rules {
                    if due_ids.contains(&rule.id) {
                        rule.last_run_at = Some(now);
                    }
                }
            });
            if let Err(err) = stamped {
                tracing::warn!(?err, "cannot record the hygiene rules' run");
                return;
            }
            let mut ran = false;
            for rule in due_rules {
                match execute_hygiene_rule(&rule, &data_root, &user_protected, false, now) {
                    Ok(res) => {
                        if res.trashed > 0 {
                            ran = true;
                            let _ = append_pro_cleanup_journal(
                                &data_root,
                                "trash",
                                &format!("rule:{}", rule.id),
                                res.trashed,
                                res.failed,
                                res.bytes,
                                &res.ran_at,
                            );
                            app_clone.emit(Event::AutomationRuleRan(res));
                        }
                    }
                    Err(err) => {
                        tracing::warn!(rule = %rule.name, ?err, "hygiene rule failed");
                    }
                }
            }
            if ran {
                st.invalidate_cleanup_caches();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manual_hygiene_run_takes_the_scheduled_guard() {
        let data = std::env::temp_dir().join(format!(
            "dustbunny-hygiene-claim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&data).unwrap();
        let state = AppState::from_store(
            dustbunny_core::store::SnapshotStore::open(Some(data.clone())).unwrap(),
        );
        let folder = data.join("inbox");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("old.log"), vec![1u8; 4096]).unwrap();
        let rule = HygieneRule {
            id: "manual".to_owned(),
            name: "Old logs".to_owned(),
            enabled: true,
            folder: folder.display().to_string(),
            min_age_days: 0,
            extensions: vec!["log".to_owned()],
            action: dustbunny_core::automation::RuleAction::PreviewOnly,
            ..HygieneRule::default()
        };

        state.hygiene_running.store(true, Ordering::SeqCst);
        let err = run_hygiene_rule_now(&state, &rule, false)
            .expect_err("a manual run must wait for the scheduled pass");
        assert_eq!(err.code, "busy");
        assert!(
            run_hygiene_rule_now(&state, &rule, true).is_ok(),
            "a dry run changes nothing, so it does not need the guard"
        );
        state.hygiene_running.store(false, Ordering::SeqCst);

        run_hygiene_rule_now(&state, &rule, false).unwrap();
        assert!(
            !state.hygiene_running.load(Ordering::SeqCst),
            "the guard must be released when the run ends"
        );
        let _ = std::fs::remove_dir_all(data);
    }
}
