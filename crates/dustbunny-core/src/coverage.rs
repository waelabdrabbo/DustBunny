//! Coverage reporting: how much of the requested scope was actually read,
//! and how much of the containing volume it represents.

use crate::source::RootSource;
use crate::volumes::VolumeSnapshot;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RootCoverage {
    pub display_path: String,
    pub path_b64: String,
    pub volume_id: Option<String>,
    pub is_volume_root: bool,
    #[serde(default)]
    pub source: RootSource,
    #[serde(default)]
    pub read_only: bool,
    /// The filesystem holding this root is mounted read-only, so nothing in
    /// the scope can be removed.
    #[serde(default)]
    pub read_only_mount: bool,
}

/// Records saved before scan roots were stored in the ordinary form carry
/// Windows' `\\?\` prefix on every path; this brings one path to the form new
/// scans use.
fn strip_verbatim_encoded(path_b64: &mut String, display_path: &mut String) {
    let Ok(path) = crate::store::decode_path(path_b64) else {
        return;
    };
    let stripped = crate::paths::strip_verbatim(&path);
    if stripped != path {
        *path_b64 = crate::store::encode_path(&stripped);
        *display_path = crate::volumes::display_path(&stripped);
    }
}

impl RootCoverage {
    pub fn strip_verbatim(&mut self) {
        strip_verbatim_encoded(&mut self.path_b64, &mut self.display_path);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoverageCounts {
    pub dirs_visited: u64,
    pub dirs_denied: u64,
    pub dirs_errored: u64,
    pub files: u64,
    pub symlinks: u64,
    pub special: u64,
    pub hardlinks: u64,
    #[serde(default)]
    pub cow_clones: u64,
    #[serde(default)]
    pub cow_shared_bytes: u64,
    pub placeholders: u64,
    pub excluded_entries: u64,
    pub skipped_mounts: u64,
    #[serde(default)]
    pub mount_aliases: u64,
    pub errors: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoverageBytes {
    pub logical: u64,
    pub allocated: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    PermissionDenied,
    IoError,
    MountSkipped,
    SpecialFile,
    Placeholder,
    Excluded,
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoverageIssue {
    pub path_b64: String,
    pub display_path: String,
    pub kind: IssueKind,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanScope {
    pub roots: Vec<RootCoverage>,
    pub exclude_patterns: Vec<String>,
    pub include_hidden: bool,
    pub cross_filesystems: bool,
    pub follow_symlinks: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HiddenKind {
    /// A volume in the same pool that the walk never enters.
    SystemVolume,
    /// Snapshots the filesystem keeps on the volume itself.
    LocalSnapshots,
    /// Capacity the OS reports as reclaimable on demand.
    Purgeable,
    /// Fixed system files such as hibernation, paging, and swap files.
    SystemReserve,
    /// Used bytes no scanned path could reach: protected folders, metadata.
    Unreadable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HiddenSpace {
    pub kind: HiddenKind,
    pub name: String,
    pub mount: Option<String>,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LocalSnapshotInfo {
    pub id: String,
    pub name: String,
    pub volume: String,
    pub created_at: Option<String>,
    pub bytes: Option<u64>,
    pub deletable: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VolumeSpaceDetails {
    pub purgeable_bytes: Option<u64>,
    pub snapshots_bytes: Option<u64>,
    pub snapshots: Vec<LocalSnapshotInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveCoverage {
    pub enabled: bool,
    pub state: String,
    pub added: u64,
    pub removed: u64,
    pub modified: u64,
    pub net_allocated: i64,
    pub updated_at: Option<String>,
}

impl Default for LiveCoverage {
    fn default() -> Self {
        Self {
            enabled: false,
            state: "off".to_owned(),
            added: 0,
            removed: 0,
            modified: 0,
            net_allocated: 0,
            updated_at: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoverageReport {
    pub format: u32,
    pub scope: ScanScope,
    pub volumes: Vec<VolumeSnapshot>,
    pub counts: CoverageCounts,
    pub bytes: CoverageBytes,
    pub scope_completeness: f64,
    pub volume_coverage: Option<f64>,
    /// Used bytes of the volumes whose whole content was scanned; zero when
    /// nothing in the scope was a volume root.
    #[serde(default)]
    pub volume_used_bytes: u64,
    /// What makes up the used space no scanned file accounts for.
    #[serde(default)]
    pub hidden: Vec<HiddenSpace>,
    /// The platform's snapshot, purgeable, and reserve figures for the
    /// volumes in scope.
    #[serde(default)]
    pub space: VolumeSpaceDetails,
    pub confidence: Confidence,
    pub issues: Vec<CoverageIssue>,
    pub issue_count: u64,
    pub duration_ms: u64,
    pub finished_at: String,
    pub canceled: bool,
    pub live: LiveCoverage,
}

impl CoverageReport {
    /// Brings every root and issue path of an older record to the ordinary form.
    pub fn strip_verbatim(&mut self) {
        for root in &mut self.scope.roots {
            root.strip_verbatim();
        }
        for issue in &mut self.issues {
            strip_verbatim_encoded(&mut issue.path_b64, &mut issue.display_path);
        }
    }

    pub fn confidence_label(&self) -> &'static str {
        match self.confidence {
            Confidence::High => "high",
            Confidence::Medium => "medium",
            Confidence::Low => "low",
            Confidence::Unknown => "unknown",
        }
    }
}

/// Share of a volume's used space that a whole-volume scan accounted for.
///
/// This is a display figure, not a quality signal: snapshots and purgeable
/// space are used bytes no scan can attribute to a file, so the share sits
/// below 1.0 on a perfectly complete scan.
pub fn volume_share(scanned: u64, used: u64) -> Option<f64> {
    (used > 0).then(|| scanned as f64 / used as f64)
}

/// Platform-reported hidden-space figures, already in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlatformSpace {
    pub snapshots_bytes: Option<u64>,
    pub purgeable_bytes: Option<u64>,
    pub reserve_bytes: Option<u64>,
}

/// Split the used space no file accounts for into its named parts.
///
/// `mounts` holds the volumes the walk skipped that share the scanned volume's
/// pool, as `(name, mount, used bytes)`. Whatever they do not explain is the
/// remainder: protected folders, file-system metadata.
///
/// Categories are filled in order and each one is capped by what the earlier
/// ones left, so the rows always sum to exactly `used - accounted`. Purgeable
/// bytes are the OS's reclaimable-capacity figure rather than a file total, so
/// they only fill the gap that system volumes and snapshots do not already
/// claim.
pub fn hidden_space(
    used: u64,
    accounted: u64,
    mounts: &[(String, String, u64)],
    platform: &PlatformSpace,
) -> Vec<HiddenSpace> {
    let mut remaining = used.saturating_sub(accounted);
    let mut rows = Vec::new();
    let mut mounts = mounts.to_vec();
    mounts.sort_by(|left, right| right.2.cmp(&left.2).then_with(|| left.0.cmp(&right.0)));
    for (name, mount, bytes) in mounts {
        if remaining == 0 {
            break;
        }
        let bytes = bytes.min(remaining);
        if bytes == 0 {
            continue;
        }
        rows.push(HiddenSpace {
            kind: HiddenKind::SystemVolume,
            name,
            mount: Some(mount),
            bytes,
        });
        remaining -= bytes;
    }
    for (kind, name, bytes) in [
        (
            HiddenKind::LocalSnapshots,
            "Local snapshots",
            platform.snapshots_bytes,
        ),
        (HiddenKind::Purgeable, "Purgeable", platform.purgeable_bytes),
        (
            HiddenKind::SystemReserve,
            "System reserve",
            platform.reserve_bytes,
        ),
    ] {
        if remaining == 0 {
            break;
        }
        let Some(bytes) = bytes else {
            continue;
        };
        let bytes = bytes.min(remaining);
        if bytes == 0 {
            continue;
        }
        rows.push(HiddenSpace {
            kind,
            name: name.to_owned(),
            mount: None,
            bytes,
        });
        remaining -= bytes;
    }
    if remaining > 0 {
        rows.push(HiddenSpace {
            kind: HiddenKind::Unreadable,
            name: String::new(),
            mount: None,
            bytes: remaining,
        });
    }
    rows
}

pub fn compute_confidence(completeness: f64, canceled: bool, visited: u64) -> Confidence {
    if visited == 0 {
        return Confidence::Unknown;
    }
    if canceled {
        return Confidence::Low;
    }
    if completeness >= 0.995 {
        Confidence::High
    } else if completeness >= 0.95 {
        Confidence::Medium
    } else {
        Confidence::Low
    }
}

pub fn scope_completeness(visited: u64, denied: u64, errored: u64) -> f64 {
    let attempted = visited + denied + errored;
    if attempted == 0 {
        0.0
    } else {
        visited as f64 / attempted as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn an_older_windows_root_reads_in_the_ordinary_form() {
        let verbatim = Path::new(r"\\?\D:\");
        let mut root = RootCoverage {
            display_path: verbatim.display().to_string(),
            path_b64: crate::store::encode_path(verbatim),
            volume_id: None,
            is_volume_root: true,
            source: RootSource::default(),
            read_only: false,
            read_only_mount: false,
        };
        root.strip_verbatim();
        assert_eq!(root.display_path, r"D:\");
        assert_eq!(
            crate::store::decode_path(&root.path_b64).unwrap(),
            Path::new(r"D:\")
        );

        let ordinary = root.clone();
        root.strip_verbatim();
        assert_eq!(root.path_b64, ordinary.path_b64);
    }

    #[test]
    fn an_older_windows_issue_path_reads_in_the_ordinary_form() {
        let verbatim = Path::new(r"\\?\C:\Windows\CSC");
        let mut path_b64 = crate::store::encode_path(verbatim);
        let mut display_path = verbatim.display().to_string();
        strip_verbatim_encoded(&mut path_b64, &mut display_path);
        assert_eq!(display_path, r"C:\Windows\CSC");
    }

    #[test]
    fn confidence_boundaries() {
        assert_eq!(compute_confidence(1.0, false, 10), Confidence::High);
        assert_eq!(compute_confidence(0.96, false, 10), Confidence::Medium);
        assert_eq!(compute_confidence(0.5, false, 10), Confidence::Low);
        assert_eq!(compute_confidence(1.0, true, 10), Confidence::Low);
        assert_eq!(compute_confidence(0.0, false, 0), Confidence::Unknown);
    }

    #[test]
    fn volume_share_tracks_used_space() {
        assert_eq!(volume_share(338, 420), Some(338.0 / 420.0));
        assert_eq!(volume_share(0, 0), None);
        assert!(volume_share(420, 420) == Some(1.0));
    }

    #[test]
    fn hidden_space_names_the_volumes_and_the_remainder() {
        let mounts = vec![
            (
                "Preboot".to_owned(),
                "/System/Volumes/Preboot".to_owned(),
                20,
            ),
            ("VM".to_owned(), "/System/Volumes/VM".to_owned(), 5),
        ];
        let rows = hidden_space(100, 60, &mounts, &PlatformSpace::default());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].kind, HiddenKind::SystemVolume);
        assert_eq!(rows[0].name, "Preboot");
        assert_eq!(rows[0].bytes, 20);
        assert_eq!(rows[1].bytes, 5);
        assert_eq!(rows[2].kind, HiddenKind::Unreadable);
        assert_eq!(rows[2].bytes, 15);
    }

    #[test]
    fn hidden_space_never_exceeds_the_gap() {
        let mounts = vec![("Preboot".to_owned(), "/preboot".to_owned(), 50)];
        let rows = hidden_space(100, 90, &mounts, &PlatformSpace::default());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].bytes, 10);
    }

    #[test]
    fn hidden_space_is_empty_when_everything_is_accounted() {
        assert!(hidden_space(100, 120, &[], &PlatformSpace::default()).is_empty());
        assert!(hidden_space(0, 0, &[], &PlatformSpace::default()).is_empty());
    }

    #[test]
    fn hidden_space_orders_platform_categories_before_the_remainder() {
        let mounts = vec![("Preboot".to_owned(), "/preboot".to_owned(), 20)];
        let platform = PlatformSpace {
            snapshots_bytes: Some(10),
            purgeable_bytes: Some(5),
            reserve_bytes: Some(7),
        };
        let rows = hidden_space(100, 50, &mounts, &platform);
        let kinds: Vec<HiddenKind> = rows.iter().map(|row| row.kind).collect();
        assert_eq!(
            kinds,
            [
                HiddenKind::SystemVolume,
                HiddenKind::LocalSnapshots,
                HiddenKind::Purgeable,
                HiddenKind::SystemReserve,
                HiddenKind::Unreadable,
            ]
        );
        assert_eq!(rows[0].bytes, 20);
        assert_eq!(rows[1].bytes, 10);
        assert_eq!(rows[2].bytes, 5);
        assert_eq!(rows[3].bytes, 7);
        assert_eq!(rows[4].bytes, 8);
    }

    #[test]
    fn hidden_space_reconciles_to_the_gap() {
        let mounts = vec![
            ("Preboot".to_owned(), "/preboot".to_owned(), 12),
            ("Recovery".to_owned(), "/recovery".to_owned(), 3),
        ];
        let platform = PlatformSpace {
            snapshots_bytes: Some(9),
            purgeable_bytes: Some(4),
            reserve_bytes: Some(6),
        };
        let rows = hidden_space(100, 40, &mounts, &platform);
        let total: u64 = rows.iter().map(|row| row.bytes).sum();
        assert_eq!(total, 60);
    }

    #[test]
    fn purgeable_does_not_consume_bytes_already_attributed() {
        let mounts = vec![("Preboot".to_owned(), "/preboot".to_owned(), 20)];
        let platform = PlatformSpace {
            snapshots_bytes: Some(15),
            purgeable_bytes: Some(500),
            reserve_bytes: None,
        };
        // The gap is 40: system volumes take 20 and snapshots 15, leaving 5.
        let rows = hidden_space(60, 20, &mounts, &platform);
        assert_eq!(rows[0].kind, HiddenKind::SystemVolume);
        assert_eq!(rows[1].kind, HiddenKind::LocalSnapshots);
        assert_eq!(rows[1].bytes, 15);
        assert_eq!(rows[2].kind, HiddenKind::Purgeable);
        assert_eq!(rows[2].bytes, 5);
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn hidden_space_categories_saturate_the_gap_in_order() {
        let platform = PlatformSpace {
            snapshots_bytes: Some(500),
            purgeable_bytes: Some(500),
            reserve_bytes: Some(500),
        };
        let rows = hidden_space(30, 0, &[], &platform);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, HiddenKind::LocalSnapshots);
        assert_eq!(rows[0].bytes, 30);

        let mounts = [("VM".to_owned(), "/vm".to_owned(), 100)];
        let rows = hidden_space(25, 0, &mounts, &platform);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, HiddenKind::SystemVolume);
        assert_eq!(rows[0].bytes, 25);
    }

    #[test]
    fn zero_platform_figures_never_produce_rows() {
        let platform = PlatformSpace {
            snapshots_bytes: Some(0),
            purgeable_bytes: Some(0),
            reserve_bytes: Some(0),
        };
        let rows = hidden_space(40, 0, &[], &platform);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, HiddenKind::Unreadable);
        assert_eq!(rows[0].bytes, 40);
    }

    #[test]
    fn completeness_counts_attempts() {
        assert!((scope_completeness(90, 5, 5) - 0.9).abs() < 1e-9);
        assert_eq!(scope_completeness(0, 0, 0), 0.0);
    }
}
