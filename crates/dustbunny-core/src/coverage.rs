//! Coverage reporting: how much of the requested scope was actually read,
//! and how much of the containing volume it represents.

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

pub fn compute_confidence(
    completeness: f64,
    volume_coverage: Option<f64>,
    canceled: bool,
    visited: u64,
) -> Confidence {
    if visited == 0 {
        return Confidence::Unknown;
    }
    if canceled {
        return Confidence::Low;
    }
    let scope_ok = completeness >= 0.995;
    let volume_ok = volume_coverage.is_none_or(|value| value >= 0.95);
    if scope_ok && volume_ok {
        Confidence::High
    } else if completeness >= 0.95 && volume_coverage.is_none_or(|value| value >= 0.85) {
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
        assert_eq!(
            compute_confidence(1.0, Some(0.99), false, 10),
            Confidence::High
        );
        assert_eq!(
            compute_confidence(0.96, Some(0.90), false, 10),
            Confidence::Medium
        );
        assert_eq!(compute_confidence(0.5, None, false, 10), Confidence::Low);
        assert_eq!(compute_confidence(1.0, None, true, 10), Confidence::Low);
        assert_eq!(compute_confidence(0.0, None, false, 0), Confidence::Unknown);
    }

    #[test]
    fn completeness_counts_attempts() {
        assert!((scope_completeness(90, 5, 5) - 0.9).abs() < 1e-9);
        assert_eq!(scope_completeness(0, 0, 0), 0.0);
    }
}
