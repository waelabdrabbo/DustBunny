//! Volume figures, and the watch that notices mounts.
//!
//! The platforms do not agree on a mount notification, so the watch polls a
//! fingerprint of the mount table and lists volumes only when it moved, or
//! when the hourly space reading is due.

use super::state::AppState;
use super::{ApiResult, Event, Services, alerts, automation, tray};
use dustbunny_core::automation::now_unix;
use dustbunny_core::coverage::VolumeSpaceDetails;
use dustbunny_core::mount_table::mount_fingerprint;
use dustbunny_core::scan::ScanStatus;
use dustbunny_core::storage_hidden;
use dustbunny_core::volumes::{VolumeInfo, list_volume_capacity, volume_changes};
use std::time::{Duration, Instant};

pub fn space_forecasts(app: &Services) -> ApiResult<Vec<dustbunny_core::forecast::SpaceForecast>> {
    let volumes = dustbunny_core::volumes::list_volume_capacity();
    let now = now_unix();
    Ok(app.space_forecasts(&volumes, now, true))
}

pub fn disks_health(state: &AppState) -> ApiResult<Vec<dustbunny_core::disk_health::DiskHealth>> {
    if !state.settings().disk_health_enabled {
        return Ok(Vec::new());
    }
    Ok(dustbunny_core::disk_health::probe_disks_health())
}

pub fn snapshots_list(mount: String) -> ApiResult<VolumeSpaceDetails> {
    Ok(storage_hidden::volume_space_details(&mount))
}

pub fn snapshot_delete(mount: String, snapshot_id: String) -> ApiResult<VolumeSpaceDetails> {
    storage_hidden::delete_local_snapshot(&mount, &snapshot_id)?;
    Ok(storage_hidden::volume_space_details(&mount))
}

pub fn snapshots_thin(mount: String, target_bytes: u64) -> ApiResult<VolumeSpaceDetails> {
    storage_hidden::thin_local_snapshots(&mount, target_bytes)?;
    Ok(storage_hidden::volume_space_details(&mount))
}

/// Idle polling is only here to catch mounts the platform does not announce; a
/// running scan needs the change before it finishes, so it polls faster.
const POLL_INTERVAL: Duration = Duration::from_secs(5);

const ACTIVE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// A container or disk image mounts its volumes in quick succession; waiting for
/// the burst keeps one appearance to one event.
const SETTLE_INTERVAL: Duration = Duration::from_millis(400);

/// How often the reminders, due hygiene rules and the scheduled scan are
/// looked at.
const ALERT_INTERVAL: Duration = Duration::from_secs(60);

/// One free-space reading per volume per hour feeds the disk-full forecast.
const SPACE_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// How stale the tray's free-space readout may get while nothing mounts.
const TRAY_INTERVAL: Duration = Duration::from_secs(30);

/// When the watch last refreshed each reader of volume capacity.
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

    fn wants_capacity(&self, tray_enabled: bool) -> bool {
        (tray_enabled && Self::due(self.tray, TRAY_INTERVAL))
            || Self::due(self.alerts, ALERT_INTERVAL)
    }

    fn refresh(&mut self, app: &Services, volumes: &[VolumeInfo]) {
        tray::sync_with(app, &app.settings(), volumes);
        self.tray = Some(Instant::now());
        if Self::due(self.space, SPACE_INTERVAL) {
            self.space = Some(Instant::now());
            app.record_space_samples(volumes, now_unix());
        }
        if Self::due(self.alerts, ALERT_INTERVAL) {
            self.alerts = Some(Instant::now());
            alerts::check_and_notify(app, volumes);
            automation::run_due_automation(app);
        }
    }
}

pub fn start(app: Services) {
    let spawned = std::thread::Builder::new()
        .name("dustbunny-volumes".to_owned())
        .spawn(move || watch(app));
    if let Err(error) = spawned {
        tracing::warn!(?error, "volume watcher unavailable");
    }
}

fn watch(app: Services) {
    // The disk identity cache costs a `diskutil` call per disk; filling it
    // here keeps that off the first volume list the window asks for.
    let mut known = dustbunny_core::volumes::list_volumes_with_disks();
    if app.settings().disk_health_enabled {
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
        let unchanged = mounts.is_some() && mounts == known_mounts;
        if unchanged && !cadence.wants_capacity(app.settings().tray_enabled) {
            continue;
        }
        known_mounts = mounts;
        let current = list_volume_capacity();
        cadence.refresh(&app, &current);
        if volume_changes(&known, &current).is_empty() {
            known = current;
            continue;
        }
        std::thread::sleep(SETTLE_INTERVAL);
        known_mounts = mount_fingerprint();
        let settled = list_volume_capacity();
        cadence.refresh(&app, &settled);
        app.record_space_samples(&settled, now_unix());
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
        app.invalidate_cleanup_scan();
        app.emit(Event::VolumesChanged);
    }
}

pub(super) fn scan_running(app: &Services) -> bool {
    let state: &AppState = app;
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
