use super::sensors::{self, BatteryStatus};
use super::{Problem, Reading};
use crate::low_disk;
use crate::settings::Settings;
use crate::storage_pool::pool_key;
use crate::volumes::{self, VolumeInfo};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiskSpace {
    pub volume_id: String,
    pub name: String,
    pub mount: String,
    pub file_system: String,
    pub kind: String,
    pub available_bytes: u64,
    pub total_bytes: u64,
    pub purgeable_bytes: Option<u64>,
}

/// The readings that change slowly or can block on a network mount, kept
/// apart so they never hold up the live ones.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StorageStatus {
    pub disk: Reading<DiskSpace>,
    pub battery: Option<Reading<BatteryStatus>>,
    pub problems: Vec<Problem>,
}

#[derive(Default)]
pub struct StorageSampler {
    session: Option<String>,
    has_battery: bool,
}

impl StorageSampler {
    pub fn sample(&mut self, session: &str, settings: &Settings) -> StorageStatus {
        let mut battery = sensors::battery();
        if self.session.as_deref() != Some(session) {
            self.session = Some(session.to_owned());
            battery = battery.or_else(sensors::battery);
            self.has_battery = battery.is_some();
        }
        let volumes = volumes::list_volume_capacity();
        let home = home_volume(&volumes);
        StorageStatus {
            disk: Reading::from_option(home.and_then(disk_space)),
            battery: self.has_battery.then(|| Reading::from_option(battery)),
            problems: low_disk_problems(&volumes, home, settings, pool_key),
        }
    }
}

fn home_volume(volumes: &[VolumeInfo]) -> Option<&VolumeInfo> {
    directories::BaseDirs::new()
        .and_then(|dirs| volumes::containing_volume(dirs.home_dir(), volumes))
        .or_else(|| volumes.iter().find(|volume| volume.is_home))
}

fn disk_space(volume: &VolumeInfo) -> Option<DiskSpace> {
    (volume.total_bytes > 0).then(|| DiskSpace {
        volume_id: volume.id.clone(),
        name: volume.name.clone(),
        mount: volume.mount.clone(),
        file_system: volume.file_system.clone(),
        kind: volume.kind.clone(),
        available_bytes: volume.available_bytes.min(volume.total_bytes),
        total_bytes: volume.total_bytes,
        purgeable_bytes: volume.purgeable_bytes,
    })
}

/// Fullest first, by the same threshold the alerts use, whether or not alert
/// notifications are on. Volumes that share free space are one problem, named
/// after the home volume where it is among them.
fn low_disk_problems(
    volumes: &[VolumeInfo],
    home: Option<&VolumeInfo>,
    settings: &Settings,
    pool: impl Fn(&VolumeInfo) -> String,
) -> Vec<Problem> {
    let mut low: Vec<&VolumeInfo> = volumes
        .iter()
        .filter(|volume| {
            low_disk::is_alertable_volume(volume) && low_disk::is_below_threshold(volume, settings)
        })
        .collect();
    low.sort_by_key(|volume| {
        let is_home = home.is_some_and(|home| home.id == volume.id);
        (!is_home, volume.mount.len())
    });
    let mut pools = HashSet::new();
    low.retain(|volume| pools.insert(pool(volume)));
    low.sort_by_key(|volume| volume.available_bytes);
    low.into_iter()
        .map(|volume| Problem::LowDisk {
            volume_id: volume.id.clone(),
            name: volume.name.clone(),
            available_bytes: volume.available_bytes,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn volume(name: &str, total_gb: u64, free_gb: u64) -> VolumeInfo {
        VolumeInfo {
            id: name.to_owned(),
            name: name.to_owned(),
            mount: format!("/{name}"),
            file_system: "apfs".to_owned(),
            total_bytes: total_gb * GB,
            available_bytes: free_gb * GB,
            used_bytes: (total_gb - free_gb) * GB,
            removable: false,
            network: false,
            read_only: false,
            kind: "ssd".to_owned(),
            is_home: false,
            disk_id: String::new(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        }
    }

    fn names(problems: Vec<Problem>) -> Vec<String> {
        problems
            .into_iter()
            .map(|problem| match problem {
                Problem::LowDisk { name, .. } => name,
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    fn own_pool(volume: &VolumeInfo) -> String {
        volume.mount.clone()
    }

    #[test]
    fn volumes_sharing_free_space_are_one_problem() {
        let volumes = [
            volume("root", 500, 5),
            volume("home", 500, 5),
            volume("usb", 500, 9),
        ];
        let shared = |volume: &VolumeInfo| match volume.name.as_str() {
            "usb" => "other".to_owned(),
            _ => "partition".to_owned(),
        };
        let settings = Settings::default();
        for order in [[0, 1, 2], [2, 1, 0]] {
            let volumes = order.map(|index| volumes[index].clone());
            let home = volumes.iter().find(|volume| volume.name == "home");
            let problems = low_disk_problems(&volumes, home, &settings, shared);
            assert_eq!(names(problems), ["home", "usb"]);
        }
    }

    #[test]
    fn low_disks_follow_the_alert_threshold_even_with_alerts_off() {
        let settings = Settings {
            low_disk_alert_enabled: false,
            low_disk_threshold_pct: 10,
            low_disk_threshold_gb: 15,
            ..Settings::default()
        };
        let mut share = volume("share", 500, 1);
        share.network = true;
        let volumes = [
            volume("roomy", 500, 300),
            volume("small", 500, 14),
            volume("full", 500, 2),
            share,
        ];
        let problems = low_disk_problems(&volumes, None, &settings, own_pool);
        assert_eq!(names(problems), ["full", "small"]);
    }

    #[test]
    fn this_computer_reports_its_home_disk() {
        let status = StorageSampler::default().sample("a", &Settings::default());
        assert!(matches!(status.disk, Reading::Ready { value } if value.total_bytes > 0));
    }
}
