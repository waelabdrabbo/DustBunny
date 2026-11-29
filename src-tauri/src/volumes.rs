//! Mount and unmount detection for the volume list.
//!
//! The platforms do not agree on a mount notification, so the service polls the
//! mount table and emits only when its set changes. Disk identity stays out of
//! the poll: the frontend reads it through `volumes_list` when it refreshes.

use crate::alerts;
use crate::state::AppState;
use crate::tray;
use dustbunny_core::scan::ScanStatus;
use dustbunny_core::volumes::{VolumeInfo, list_volumes, volume_changes};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Idle polling is only here to catch mounts the platform does not announce; a
/// running scan needs the change before it finishes, so it polls faster.
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const ACTIVE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// A container or disk image mounts its volumes in quick succession; waiting for
/// the burst keeps one appearance to one event.
const SETTLE_INTERVAL: Duration = Duration::from_millis(400);

/// The low-disk pass reads the alerts state and may notify; once a minute is
/// enough to notice a volume crossing the threshold.
const ALERT_INTERVAL: Duration = Duration::from_secs(60);

pub fn start(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("dustbunny-volumes".to_owned())
        .spawn(move || watch(app));
    if let Err(error) = spawned {
        tracing::warn!(?error, "volume watcher unavailable");
    }
}

fn watch(app: AppHandle) {
    // The disk identity cache costs a `diskutil` call per disk; filling it
    // here keeps that off the first volume list the window asks for.
    let mut known = dustbunny_core::volumes::list_volumes_with_disks();
    if app.state::<AppState>().settings().disk_health_enabled {
        let _ = dustbunny_core::disk_health::probe_disks_health_for(&known);
    }
    let mut last_alert_check: Option<Instant> = None;
    loop {
        std::thread::sleep(if scan_running(&app) {
            ACTIVE_POLL_INTERVAL
        } else {
            POLL_INTERVAL
        });
        let current = list_volumes();
        refresh_companion(&app, &current, &mut last_alert_check);
        if volume_changes(&known, &current).is_empty() {
            known = current;
            continue;
        }
        std::thread::sleep(SETTLE_INTERVAL);
        let settled = list_volumes();
        refresh_companion(&app, &settled, &mut last_alert_check);
        let changes = volume_changes(&known, &settled);
        known = settled;
        if changes.is_empty() {
            continue;
        }
        tracing::debug!(
            added = changes.added.len(),
            removed = changes.removed.len(),
            "mounted volumes changed"
        );
        dustbunny_core::volumes::invalidate_disk_identity_cache();
        dustbunny_core::disk_health::invalidate_disk_health_cache();
        app.state::<AppState>().invalidate_cleanup_caches();
        let _ = app.emit("volumes-changed", changes);
    }
}

/// Keep the tray menu's free-space readout current and run the low-disk pass on
/// its own, slower cadence.
fn refresh_companion(
    app: &AppHandle,
    volumes: &[VolumeInfo],
    last_alert_check: &mut Option<Instant>,
) {
    let settings = app.state::<AppState>().settings();
    tray::sync_with(app, &settings, volumes);
    let due = last_alert_check.is_none_or(|checked| checked.elapsed() >= ALERT_INTERVAL);
    if due {
        *last_alert_check = Some(Instant::now());
        alerts::check_and_notify(app, volumes);
        run_due_automation(app);
    }
}

fn run_due_automation(app: &AppHandle) {
    if scan_running(app) {
        return;
    }
    let state = app.state::<AppState>();
    let settings = state.settings();
    let now = dustbunny_core::automation::now_unix();

    if dustbunny_core::automation::is_scheduled_scan_due(&settings.scheduled_scan, now) {
        let app_clone = app.clone();
        let _ = std::thread::Builder::new()
            .name("dustbunny-scheduled-scan".to_owned())
            .spawn(move || {
                if let Err(err) = crate::commands::run_scheduled_scan_sync(&app_clone) {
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
    if due_rules.is_empty() {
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
            let mut updated_ids = Vec::new();
            for rule in due_rules {
                match dustbunny_core::automation::execute_hygiene_rule(
                    &rule,
                    &data_root,
                    &user_protected,
                    false,
                    now,
                ) {
                    Ok(res) => {
                        updated_ids.push(rule.id.clone());
                        if res.trashed > 0 {
                            let _ = crate::commands::append_pro_cleanup_journal(
                                &data_root,
                                "trash",
                                &format!("rule:{}", rule.id),
                                res.trashed,
                                res.failed,
                                res.bytes,
                                &res.ran_at,
                            );
                            let _ = app_clone.emit("automation-rule-ran", &res);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(rule = %rule.name, ?err, "hygiene rule failed");
                    }
                }
            }
            if !updated_ids.is_empty() {
                let st = app_clone.state::<AppState>();
                let mut current = st.settings();
                for rule in &mut current.hygiene_rules {
                    if updated_ids.contains(&rule.id) {
                        rule.last_run_at = Some(now);
                    }
                }
                let _ = st.save_settings(current);
                st.invalidate_cleanup_caches();
            }
        });
}

fn scan_running(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    state
        .scans
        .lock()
        .map(|scans| {
            scans
                .values()
                .any(|view| view.status() == ScanStatus::Scanning)
        })
        .unwrap_or(false)
}
