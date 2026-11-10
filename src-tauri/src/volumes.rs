//! Mount and unmount detection for the volume list.
//!
//! The platforms do not agree on a mount notification, so the service polls the
//! mount table and emits only when its set changes. Disk identity stays out of
//! the poll: the frontend reads it through `volumes_list` when it refreshes.

use crate::state::AppState;
use dustbunny_core::scan::ScanStatus;
use dustbunny_core::volumes::{list_volumes, volume_changes};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// Idle polling is only here to catch mounts the platform does not announce; a
/// running scan needs the change before it finishes, so it polls faster.
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const ACTIVE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// A container or disk image mounts its volumes in quick succession; waiting for
/// the burst keeps one appearance to one event.
const SETTLE_INTERVAL: Duration = Duration::from_millis(400);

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
    let _ = dustbunny_core::volumes::list_volumes_with_disks();
    let mut known = list_volumes();
    loop {
        std::thread::sleep(if scan_running(&app) {
            ACTIVE_POLL_INTERVAL
        } else {
            POLL_INTERVAL
        });
        let current = list_volumes();
        if volume_changes(&known, &current).is_empty() {
            known = current;
            continue;
        }
        std::thread::sleep(SETTLE_INTERVAL);
        let settled = list_volumes();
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
        app.state::<AppState>().invalidate_cleanup_caches();
        let _ = app.emit("volumes-changed", changes);
    }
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
