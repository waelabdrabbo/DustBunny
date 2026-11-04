//! Mount and unmount detection for the volume list.
//!
//! The platforms do not agree on a mount notification, so the service polls the
//! mount table and emits only when its set changes. Disk identity stays out of
//! the poll: the frontend reads it through `volumes_list` when it refreshes.

use dustbunny_core::volumes::{list_volumes, volume_changes};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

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
    let mut known = list_volumes();
    loop {
        std::thread::sleep(POLL_INTERVAL);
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
        let _ = app.emit("volumes-changed", changes);
    }
}
