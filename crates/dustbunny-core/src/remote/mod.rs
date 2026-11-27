//! Scans whose contents are read through a remote transport.
//!
//! SSH and cloud sources both write into the same mutable tree as a local
//! scan. They are deliberately read-only and point-in-time: there is no
//! watcher, no cleanup, and no way to open or delete a remote path.

pub mod cloud;
pub mod rclone;
pub mod ssh;

use crate::coverage::{
    CoverageBytes, CoverageCounts, CoverageIssue, CoverageReport, IssueKind, LiveCoverage,
    ScanScope, VolumeSpaceDetails, compute_confidence, scope_completeness,
};
use crate::paths::OsBytes;
use crate::scan::{PreparedRoot, PreparedScan, ScanOptions, ScanOutcome, ScanProgress, ScanStatus};
use crate::source::{RemoteSpec, ScanOrigin};
use crate::tree::Tree;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use time::OffsetDateTime;
use uuid::Uuid;

pub(crate) const MAX_ISSUES: usize = 500;

pub(crate) struct RemoteRun {
    pub progress: ScanProgress,
    pub issues: Vec<CoverageIssue>,
    pub issue_count: u64,
    pub mount_aliases: u64,
    pub volume: Option<crate::volumes::VolumeSnapshot>,
    pub started: Instant,
    pub last_emit: Instant,
}

impl RemoteRun {
    pub fn new() -> Self {
        let now = Instant::now();
        let progress = ScanProgress {
            total_dirs: 1,
            ..ScanProgress::default()
        };
        Self {
            progress,
            issues: Vec::new(),
            issue_count: 0,
            mount_aliases: 0,
            volume: None,
            started: now,
            last_emit: now,
        }
    }

    pub fn add_issue(&mut self, display_path: &str, kind: IssueKind, message: Option<String>) {
        self.issue_count += 1;
        self.progress.errors += 1;
        if self.issues.len() < MAX_ISSUES {
            self.issues.push(CoverageIssue {
                path_b64: BASE64.encode(OsBytes::from_path(std::path::Path::new(display_path)).0),
                display_path: display_path.to_owned(),
                kind,
                message,
            });
        }
    }

    pub fn set_current_path(&mut self, path: impl Into<String>) {
        self.progress.current_path = path.into();
    }

    pub fn maybe_emit<F>(&mut self, prepared: &PreparedScan, on_progress: &mut F, force: bool)
    where
        F: FnMut(&ScanProgress),
    {
        let now = Instant::now();
        if !force && now.duration_since(self.last_emit).as_millis() < 250 {
            return;
        }
        self.last_emit = now;
        let progress = self.snapshot(prepared);
        if let Ok(mut slot) = prepared.progress.lock() {
            *slot = progress.clone();
        }
        on_progress(&progress);
    }

    fn snapshot(&self, prepared: &PreparedScan) -> ScanProgress {
        let mut progress = self.progress.clone();
        progress.elapsed_ms = self.started.elapsed().as_millis() as u64;
        if progress.elapsed_ms > 0 {
            progress.files_per_sec = progress.files as f64 / (progress.elapsed_ms as f64 / 1000.0);
        }
        if let Ok(tree) = prepared.tree.read() {
            progress.total_files = tree.total_files;
            progress.total_dirs = tree.total_dirs;
            progress.logical = tree.total_logical;
            progress.allocated = tree.total_allocated;
        }
        progress
    }

    pub fn finish<F>(
        mut self,
        prepared: &PreparedScan,
        mut on_progress: F,
        status: ScanStatus,
        canceled: bool,
    ) -> ScanOutcome
    where
        F: FnMut(&ScanProgress),
    {
        let duration_ms = self.started.elapsed().as_millis() as u64;
        self.progress.status = status;
        self.progress.elapsed_ms = duration_ms;
        self.progress.current_path.clear();
        if duration_ms > 0 {
            self.progress.files_per_sec =
                self.progress.files as f64 / (duration_ms as f64 / 1000.0);
        }
        let (logical, allocated) = prepared
            .tree
            .read()
            .map(|tree| (tree.total_logical, tree.total_allocated))
            .unwrap_or((self.progress.logical, self.progress.allocated));
        self.progress.logical = logical;
        self.progress.allocated = allocated;
        if let Ok(mut slot) = prepared.progress.lock() {
            *slot = self.progress.clone();
        }
        on_progress(&self.progress);

        let completeness = scope_completeness(
            self.progress.dirs_visited,
            self.progress.dirs_denied,
            self.progress.dirs_errored,
        );
        let confidence = compute_confidence(completeness, canceled, self.progress.dirs_visited);
        let (volumes, volume_used_bytes, volume_coverage) = match self.volume.take() {
            Some(volume) => {
                let used = volume.used_bytes;
                let cov = (used > 0).then(|| (allocated as f64 / used as f64).min(1.0));
                (vec![volume], used, cov)
            }
            None => (Vec::new(), 0, None),
        };
        let coverage = CoverageReport {
            format: crate::SNAPSHOT_FORMAT_VERSION,
            scope: prepared.scope.clone(),
            volumes,
            counts: CoverageCounts {
                dirs_visited: self.progress.dirs_visited,
                dirs_denied: self.progress.dirs_denied,
                dirs_errored: self.progress.dirs_errored,
                files: self.progress.files,
                symlinks: self.progress.symlinks,
                special: self.progress.special,
                hardlinks: self.progress.hardlinks,
                cow_clones: self.progress.cow_clones,
                cow_shared_bytes: self.progress.cow_shared_bytes,
                placeholders: self.progress.placeholders,
                excluded_entries: self.progress.excluded_entries,
                skipped_mounts: 0,
                mount_aliases: self.mount_aliases,
                errors: self.progress.errors,
            },
            bytes: CoverageBytes { logical, allocated },
            scope_completeness: completeness,
            volume_coverage,
            volume_used_bytes,
            hidden: Vec::new(),
            space: VolumeSpaceDetails::default(),
            confidence,
            issues: self.issues,
            issue_count: self.issue_count,
            duration_ms,
            finished_at: crate::now_rfc3339(),
            canceled,
            live: LiveCoverage::default(),
        };

        ScanOutcome {
            scan_id: prepared.id.to_string(),
            status,
            progress: self.progress,
            coverage,
            duration_ms,
        }
    }
}

pub(crate) fn prepare(
    origin: ScanOrigin,
    remote: RemoteSpec,
    mut options: ScanOptions,
) -> crate::Result<PreparedScan> {
    if !origin.is_remote() {
        return Err(crate::Error::InvalidPath(
            "remote scan needs a remote origin".into(),
        ));
    }
    match (&origin, &remote) {
        (ScanOrigin::Ssh { .. }, RemoteSpec::Ssh(_))
        | (ScanOrigin::Cloud { .. }, RemoteSpec::Cloud(_)) => {}
        _ => {
            return Err(crate::Error::InvalidPath(
                "remote scan source and origin do not match".into(),
            ));
        }
    }
    let display = origin
        .display_path()
        .ok_or_else(|| crate::Error::InvalidPath("remote scan has no path".into()))?;
    options.live_updates = false;
    options.cross_filesystems = false;
    options.follow_symlinks = false;
    options.exclude_app_data = false;

    let mut tree = Tree::new();
    let node_id = tree.add_scan_root(std::path::Path::new(&display), 0, 0, 0);
    let path_b64 = BASE64.encode(OsBytes::from_path(std::path::Path::new(&display)).0);
    let root = crate::coverage::RootCoverage {
        display_path: display.clone(),
        path_b64,
        volume_id: None,
        is_volume_root: false,
        source: origin.source(),
        read_only: true,
        read_only_mount: false,
    };
    let scope = ScanScope {
        roots: vec![root],
        exclude_patterns: options.exclude_patterns.clone(),
        include_hidden: options.include_hidden,
        cross_filesystems: false,
        follow_symlinks: false,
    };
    let progress = ScanProgress {
        total_dirs: 1,
        ..ScanProgress::default()
    };
    let prepared = PreparedScan {
        id: Uuid::now_v7(),
        roots: vec![PreparedRoot {
            node_id,
            path: PathBuf::from(&display),
            volume_id: None,
            is_volume_root: false,
            device: 0,
        }],
        options,
        tree: Arc::new(RwLock::new(tree)),
        progress: Arc::new(Mutex::new(progress)),
        cancel: Arc::new(AtomicBool::new(false)),
        volumes: Vec::new(),
        mounts: Arc::new(HashSet::new()),
        scope,
        started_at: OffsetDateTime::now_utc(),
        origin,
        remote: Some(remote),
    };
    Ok(prepared)
}

pub(crate) fn run<F>(prepared: &PreparedScan, on_progress: F) -> crate::Result<ScanOutcome>
where
    F: FnMut(&ScanProgress),
{
    match &prepared.remote {
        Some(RemoteSpec::Ssh(_)) => ssh::run(prepared, on_progress),
        Some(RemoteSpec::Cloud(_)) => cloud::run(prepared, on_progress),
        None => Err(crate::Error::internal("remote scan has no transport")),
    }
}

/// A source's root display path, e.g. `gdrive:Media`.
pub(crate) fn remote_root(prepared: &PreparedScan) -> crate::Result<String> {
    prepared
        .origin
        .display_path()
        .ok_or_else(|| crate::Error::internal("remote scan has no display path"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::ScanOptions;
    use crate::source::{CloudTarget, RemoteSpec, ScanOrigin};

    #[test]
    fn prepares_a_read_only_cloud_root() {
        let origin = ScanOrigin::Cloud {
            remote: "gdrive".into(),
            path: "Media".into(),
            provider: Some("drive".into()),
        };
        let prepared = prepare(
            origin,
            RemoteSpec::Cloud(CloudTarget::new("gdrive", "Media", Some("drive".into()))),
            ScanOptions::default(),
        )
        .unwrap();
        assert!(prepared.is_remote());
        assert!(!prepared.options.live_updates);
        assert_eq!(prepared.scope.roots.len(), 1);
        assert!(prepared.scope.roots[0].read_only);
        assert_eq!(
            prepared.scope.roots[0].source,
            crate::source::RootSource::Cloud
        );
        assert_eq!(prepared.scope.roots[0].display_path, "gdrive:Media");
    }
}
