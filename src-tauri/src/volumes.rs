//! Mount and unmount detection for the volume list.
//!
//! The platforms do not agree on a mount notification, so the service polls a
//! fingerprint of the mount table and lists volumes only when it moved, or when
//! the tray readout or the low-disk pass needs fresh capacity. Disk identity
//! stays out of the poll: the frontend reads it through `volumes_list` when it
//! refreshes.

use crate::alerts;
use crate::commands::InFlight;
use crate::state::AppState;
use crate::tray;
use dustbunny_core::mount_table::mount_fingerprint;
use dustbunny_core::scan::ScanStatus;
use dustbunny_core::volumes::{VolumeInfo, list_volume_capacity, volume_changes};
use std::sync::atomic::Ordering;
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

/// How stale the tray's free-space readout may get while nothing mounts.
const TRAY_INTERVAL: Duration = Duration::from_secs(30);

/// One free-space reading per volume per hour feeds the disk-full forecast.
const SPACE_INTERVAL: Duration = Duration::from_secs(60 * 60);

pub fn start(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("dustbunny-volumes".to_owned())
        .spawn(move || watch(app));
    if let Err(error) = spawned {
        tracing::warn!(?error, "volume watcher unavailable");
    }
}

/// When the poller last refreshed each consumer of volume capacity.
#[derive(Default)]
struct Cadence {
    tray: Option<Instant>,
    alerts: Option<Instant>,
    space: Option<Instant>,
}

impl Cadence {
    fn due(last: Option<Instant>, interval: Duration) -> bool {
        last.is_none_or(|at| at.elapsed() >= interval)
    }

    /// Whether a tick that saw no mount change still has to list volumes.
    fn wants_capacity(&self, tray_enabled: bool) -> bool {
        (tray_enabled && Self::due(self.tray, TRAY_INTERVAL))
            || Self::due(self.alerts, ALERT_INTERVAL)
    }
}

fn watch(app: AppHandle) {
    // The disk identity cache costs a `diskutil` call per disk; filling it
    // here keeps that off the first volume list the window asks for.
    let mut known = dustbunny_core::volumes::list_volumes_with_disks();
    if app.state::<AppState>().settings().disk_health_enabled {
        let _ = dustbunny_core::disk_health::probe_disks_health_for(&known);
    }
    let mut known_mounts = mount_fingerprint();
    let mut cadence = Cadence::default();
    loop {
        std::thread::sleep(if scan_running(&app) {
            ACTIVE_POLL_INTERVAL
        } else {
            POLL_INTERVAL
        });
        let mounts = mount_fingerprint();
        let current = if mounts.is_some() && mounts == known_mounts {
            let tray_enabled = app.state::<AppState>().settings().tray_enabled;
            if !cadence.wants_capacity(tray_enabled) {
                continue;
            }
            list_volume_capacity()
        } else {
            known_mounts = mounts;
            list_volume_capacity()
        };
        refresh_companion(&app, &current, &mut cadence);
        if volume_changes(&known, &current).is_empty() {
            known = current;
            continue;
        }
        std::thread::sleep(SETTLE_INTERVAL);
        known_mounts = mount_fingerprint();
        let settled = list_volume_capacity();
        refresh_companion(&app, &settled, &mut cadence);
        record_space(&app, &settled);
        cadence.space = Some(Instant::now());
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
        app.state::<AppState>().invalidate_cleanup_scan();
        let _ = app.emit("volumes-changed", changes);
    }
}

/// Keep the tray menu's free-space readout current and run the low-disk pass on
/// its own, slower cadence.
fn refresh_companion(app: &AppHandle, volumes: &[VolumeInfo], cadence: &mut Cadence) {
    let settings = app.state::<AppState>().settings();
    tray::sync_with(app, &settings, volumes);
    cadence.tray = Some(Instant::now());
    if Cadence::due(cadence.space, SPACE_INTERVAL) {
        cadence.space = Some(Instant::now());
        record_space(app, volumes);
    }
    if Cadence::due(cadence.alerts, ALERT_INTERVAL) {
        cadence.alerts = Some(Instant::now());
        alerts::check_and_notify(app, volumes);
        run_due_automation(app);
    }
}

fn record_space(app: &AppHandle, volumes: &[VolumeInfo]) {
    app.state::<AppState>()
        .record_space_samples(volumes, alerts::now_unix());
}

fn run_due_automation(app: &AppHandle) {
    if scan_running(app) {
        return;
    }
    let state = app.state::<AppState>();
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
            let st = app_clone.state::<AppState>();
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
                match dustbunny_core::automation::execute_hygiene_rule(
                    &rule,
                    &data_root,
                    &user_protected,
                    false,
                    now,
                ) {
                    Ok(res) => {
                        if res.trashed > 0 {
                            ran = true;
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
            if ran {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_tick_lists_volumes_only_for_a_due_consumer() {
        let fresh = Cadence {
            tray: Some(Instant::now()),
            alerts: Some(Instant::now()),
            space: Some(Instant::now()),
        };
        assert!(!fresh.wants_capacity(true));
        assert!(!fresh.wants_capacity(false));

        let stale_tray = Cadence {
            tray: Instant::now().checked_sub(TRAY_INTERVAL),
            alerts: Some(Instant::now()),
            space: Some(Instant::now()),
        };
        assert!(stale_tray.wants_capacity(true));
        assert!(!stale_tray.wants_capacity(false));

        assert!(Cadence::default().wants_capacity(false));
    }
}
