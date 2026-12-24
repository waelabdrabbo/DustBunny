//! How the home page groups and reads the mounted volumes.

use dustbunny_core::catalog::TypeTotal;
use dustbunny_core::filetypes::FileType;
use dustbunny_core::volumes::VolumeInfo;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub total: u64,
    pub used: u64,
}

impl Usage {
    /// Bad figures are held to the volume's total.
    pub fn of(volume: &VolumeInfo) -> Self {
        Self {
            total: volume.total_bytes,
            used: volume.used_bytes.min(volume.total_bytes),
        }
    }

    pub fn sum(volumes: &[VolumeInfo]) -> Self {
        volumes
            .iter()
            .map(Self::of)
            .fold(Self::default(), |a, b| Self {
                total: a.total + b.total,
                used: a.used + b.used,
            })
    }

    pub fn free(self) -> u64 {
        self.total - self.used
    }

    pub fn fraction(self) -> f64 {
        if self.total == 0 {
            0.
        } else {
            self.used as f64 / self.total as f64
        }
    }

    pub fn level(self) -> Level {
        if self.total == 0 {
            return Level::Ok;
        }
        match self.free() as f64 / self.total as f64 {
            ..0.1 => Level::Critical,
            ..0.2 => Level::Low,
            _ => Level::Ok,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Low,
    Critical,
}

#[derive(Clone, Debug)]
pub struct DiskGroup {
    pub id: String,
    /// The disk's media or model name; empty when the platform has none.
    pub name: String,
    pub index: Option<u32>,
    pub network: bool,
    pub volumes: Vec<VolumeInfo>,
}

/// Volumes by the physical disk they live on. A volume without a known disk
/// stands alone, except for network shares, which share one group.
pub fn group(volumes: &[VolumeInfo]) -> Vec<DiskGroup> {
    let mut groups: Vec<DiskGroup> = Vec::new();
    for volume in volumes {
        let id = if !volume.disk_id.is_empty() {
            volume.disk_id.clone()
        } else if volume.network {
            "network".to_owned()
        } else {
            format!("volume:{}", volume.id)
        };
        let slot = groups.iter().position(|group| group.id == id);
        let slot = slot.unwrap_or_else(|| {
            groups.push(DiskGroup {
                network: volume.disk_id.is_empty() && volume.network,
                id,
                name: String::new(),
                index: None,
                volumes: Vec::new(),
            });
            groups.len() - 1
        });
        groups[slot].volumes.push(volume.clone());
    }
    for group in &mut groups {
        let volumes = &mut group.volumes;
        volumes.sort_by(|a, b| (!a.is_home, &a.mount).cmp(&(!b.is_home, &b.mount)));
        let mut names = volumes.iter().map(|volume| &volume.disk_name);
        group.name = names
            .find(|name| !name.is_empty())
            .cloned()
            .unwrap_or_default();
        group.index = volumes.iter().find_map(|volume| volume.disk_index);
    }
    let rank = |group: &DiskGroup| match group {
        _ if group.network => 3,
        _ if group.volumes.iter().any(|volume| volume.is_home) => 0,
        _ if group.volumes.iter().any(|volume| volume.removable) => 2,
        _ => 1,
    };
    groups.sort_by_cached_key(|group| (rank(group), group.name.to_lowercase(), group.id.clone()));
    groups
}

/// One stretch of a volume's bar: a file type and its share of the capacity.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeShare {
    pub file_type: FileType,
    pub bytes: u64,
    pub share: f64,
}

/// The four largest named types of a volume's last scan, and the rest of what
/// is in use.
pub fn type_shares(types: &[TypeTotal], usage: Usage) -> Vec<TypeShare> {
    let catalog: u64 = types.iter().map(|it| it.bytes).sum();
    if catalog == 0 || usage.total == 0 {
        return Vec::new();
    }
    let scale = (catalog as f64 / usage.total as f64).min(1.);
    let mut named: Vec<_> = types
        .iter()
        .filter(|it| it.file_type != FileType::Other && it.bytes > 0)
        .collect();
    named.sort_by_key(|it| Reverse(it.bytes));
    let mut out: Vec<_> = named
        .into_iter()
        .take(4)
        .map(|it| TypeShare {
            file_type: it.file_type,
            bytes: it.bytes,
            share: it.bytes as f64 / catalog as f64 * scale,
        })
        .collect();
    let share: f64 = out.iter().map(|part| part.share).sum();
    let named: u64 = out.iter().map(|part| part.bytes).sum();
    let rest = usage.fraction() - share;
    if rest >= 0.015 && usage.used > named {
        out.push(TypeShare {
            file_type: FileType::Other,
            bytes: usage.used - named,
            share: rest,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(mount: &str, disk: &str) -> VolumeInfo {
        VolumeInfo {
            id: mount.into(),
            name: mount.trim_start_matches('/').into(),
            mount: mount.into(),
            file_system: "apfs".into(),
            total_bytes: 1_000,
            available_bytes: 100,
            used_bytes: 900,
            removable: false,
            network: false,
            read_only: false,
            kind: "ssd".into(),
            is_home: false,
            disk_id: disk.into(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        }
    }

    #[test]
    fn volumes_group_by_disk_with_the_home_disk_first() {
        let network = |mount: &str| VolumeInfo {
            network: true,
            ..volume(mount, "")
        };
        let volumes = [
            network("/nas"),
            volume("/usb", ""),
            volume("/data", "disk0"),
            VolumeInfo {
                is_home: true,
                disk_name: "Apple SSD".into(),
                ..volume("/", "disk0")
            },
            network("/media"),
        ];
        let groups = group(&volumes);
        let mounts: Vec<Vec<_>> = groups
            .iter()
            .map(|group| group.volumes.iter().map(|it| it.mount.as_str()).collect())
            .collect();
        assert_eq!(
            mounts,
            [vec!["/", "/data"], vec!["/usb"], vec!["/media", "/nas"]]
        );
        assert_eq!(groups[0].name, "Apple SSD");
        assert_eq!(Usage::sum(&volumes).used, 4_500);
    }

    #[test]
    fn levels_and_type_shares_stay_inside_the_volume() {
        let usage = |used| Usage { total: 1_000, used };
        assert_eq!(usage(0).level(), Level::Ok);
        assert_eq!(usage(850).level(), Level::Low);
        assert_eq!(usage(950).level(), Level::Critical);
        let mixed = [
            (FileType::Image, 100),
            (FileType::Other, 300),
            (FileType::Video, 200),
        ]
        .map(|(file_type, bytes)| TypeTotal {
            file_type,
            bytes,
            files: 1,
        });
        let shares = type_shares(&mixed, usage(700));
        let kinds: Vec<_> = shares.iter().map(|part| part.file_type).collect();
        assert_eq!(kinds, [FileType::Video, FileType::Image, FileType::Other]);
        let total: f64 = shares.iter().map(|part| part.share).sum();
        assert!((total - 0.7).abs() < 1e-9);
        assert_eq!(shares[2].bytes, 400);
        assert!(type_shares(&[], usage(500)).is_empty());
    }
}
