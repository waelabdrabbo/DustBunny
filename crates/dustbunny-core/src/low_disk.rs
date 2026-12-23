//! The user's low-disk threshold, shared by alerts, the tray, and System status.

use crate::settings::Settings;
use crate::volumes::VolumeInfo;

const BYTES_PER_GB: u64 = 1_000_000_000;
const MIN_ALERTABLE_TOTAL_BYTES: u64 = BYTES_PER_GB;

/// A local, writable, mounted filesystem with enough capacity to be worth
/// warning about.
pub fn is_alertable_volume(volume: &VolumeInfo) -> bool {
    !volume.network
        && !volume.removable
        && !volume.read_only
        && volume.total_bytes >= MIN_ALERTABLE_TOTAL_BYTES
}

pub fn is_below_threshold(volume: &VolumeInfo, settings: &Settings) -> bool {
    free_percent(volume) <= f64::from(settings.low_disk_threshold_pct)
        || volume.available_bytes <= threshold_bytes(settings)
}

pub fn threshold_bytes(settings: &Settings) -> u64 {
    u64::from(settings.low_disk_threshold_gb) * BYTES_PER_GB
}

pub fn free_percent(volume: &VolumeInfo) -> f64 {
    if volume.total_bytes == 0 {
        return 0.0;
    }
    volume.available_bytes as f64 * 100.0 / volume.total_bytes as f64
}
