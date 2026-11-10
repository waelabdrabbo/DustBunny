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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoverageCounts {
    pub dirs_visited: u64,
    pub dirs_denied: u64,
    pub dirs_errored: u64,
    pub files: u64,
    pub symlinks: u64,
    pub special: u64,
    pub hardlinks: u64,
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
    pub confidence: Confidence,
    pub issues: Vec<CoverageIssue>,
    pub issue_count: u64,
    pub duration_ms: u64,
    pub finished_at: String,
    pub canceled: bool,
    pub live: LiveCoverage,
}

impl CoverageReport {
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

/// Split the used space no file accounts for into its named parts.
///
/// `mounts` holds the volumes the walk skipped that share the scanned volume's
/// pool, as `(name, mount, used bytes)`. Whatever they do not explain is the
/// remainder: protected folders, snapshot blocks and file-system metadata.
pub fn hidden_space(
    used: u64,
    accounted: u64,
    mounts: &[(String, String, u64)],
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
        let rows = hidden_space(100, 60, &mounts);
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
        let rows = hidden_space(100, 90, &mounts);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].bytes, 10);
    }

    #[test]
    fn hidden_space_is_empty_when_everything_is_accounted() {
        assert!(hidden_space(100, 120, &[]).is_empty());
        assert!(hidden_space(0, 0, &[]).is_empty());
    }

    #[test]
    fn completeness_counts_attempts() {
        assert!((scope_completeness(90, 5, 5) - 0.9).abs() < 1e-9);
        assert_eq!(scope_completeness(0, 0, 0), 0.0);
    }
}
