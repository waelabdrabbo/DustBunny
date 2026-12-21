//! Growth across a location's history records.
//!
//! History keeps each run's largest folders. Comparing the newest run with the
//! newest run about a window earlier names the folders that grew and, under
//! each one, the child that grew the most.

use crate::catalog::{MAX_DIRS, compare_entries};
use crate::scan::ScanStatus;
use crate::store::SnapshotMeta;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const SECONDS_PER_DAY: f64 = 86_400.0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthPoint {
    pub at: String,
    pub allocated: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthChild {
    pub path: String,
    pub name: String,
    pub delta: i64,
    pub allocated: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderGrowth {
    pub path: String,
    pub name: String,
    pub base_allocated: u64,
    pub target_allocated: u64,
    pub delta: i64,
    pub points: Vec<GrowthPoint>,
    pub top_child: Option<GrowthChild>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocationGrowth {
    pub location_key: String,
    pub roots: Vec<String>,
    pub span_days: f64,
    pub base_scan_id: String,
    pub target_scan_id: String,
    pub base_at: String,
    pub target_at: String,
    pub base_allocated: u64,
    pub target_allocated: u64,
    pub delta: i64,
    pub folders: Vec<FolderGrowth>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GrowthReport {
    pub window_days: u32,
    pub locations: Vec<LocationGrowth>,
}

/// What grew at each scanned location over `window_days`, anchored to the
/// newest run of that location.
pub fn report(history: &[SnapshotMeta], window_days: u32, max_folders: usize) -> GrowthReport {
    let window_days = window_days.max(1);
    let mut groups: HashMap<String, Vec<(i64, &SnapshotMeta)>> = HashMap::new();
    for meta in history {
        if meta.status != ScanStatus::Complete {
            continue;
        }
        let Some(key) = meta.location_key() else {
            continue;
        };
        let Some(at) = parse_at(&meta.created_at) else {
            continue;
        };
        groups.entry(key).or_default().push((at, meta));
    }
    let mut locations: Vec<LocationGrowth> = groups
        .into_iter()
        .filter_map(|(key, mut runs)| {
            runs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
            location_growth(key, &runs, window_days, max_folders)
        })
        .collect();
    locations.sort_by(|a, b| {
        b.delta
            .cmp(&a.delta)
            .then_with(|| b.folders.len().cmp(&a.folders.len()))
            .then_with(|| a.location_key.cmp(&b.location_key))
    });
    GrowthReport {
        window_days,
        locations,
    }
}

/// Growth between two runs of the same location, for a scan that just finished.
pub fn between_runs(
    base: &SnapshotMeta,
    target: &SnapshotMeta,
    max_folders: usize,
) -> Option<LocationGrowth> {
    if base.status != ScanStatus::Complete || target.status != ScanStatus::Complete {
        return None;
    }
    let base_at = parse_at(&base.created_at)?;
    let target_at = parse_at(&target.created_at)?;
    let key = base.location_key()?;
    if key != target.location_key()? {
        return None;
    }
    if target_at <= base_at {
        return None;
    }
    let runs = vec![(base_at, base), (target_at, target)];
    location_growth(key, &runs, 0, max_folders)
}

fn location_growth(
    location_key: String,
    runs: &[(i64, &SnapshotMeta)],
    window_days: u32,
    max_folders: usize,
) -> Option<LocationGrowth> {
    let end_index = runs.len().checked_sub(1)?;
    let (end_at, _) = *runs.get(end_index)?;
    if window_days == 0 {
        if end_index == 0 || end_at <= runs[0].0 {
            return None;
        }
        return Some(build_location(
            location_key,
            runs,
            0,
            end_index,
            max_folders,
        ));
    }
    let cutoff = end_at - i64::from(window_days) * SECONDS_PER_DAY as i64;
    let base_index = runs
        .iter()
        .position(|(at, _)| *at > cutoff)
        .map(|index| index.saturating_sub(1))
        .unwrap_or(0);
    if base_index == end_index {
        return None;
    }
    let (base_at, _) = runs[base_index];
    if end_at <= base_at {
        return None;
    }
    Some(build_location(
        location_key,
        runs,
        base_index,
        end_index,
        max_folders,
    ))
}

fn build_location(
    location_key: String,
    runs: &[(i64, &SnapshotMeta)],
    base_index: usize,
    end_index: usize,
    max_folders: usize,
) -> LocationGrowth {
    let (base_at, base_meta) = runs[base_index];
    let (end_at, end_meta) = runs[end_index];
    let span_days = (end_at - base_at) as f64 / SECONDS_PER_DAY;
    let folders = match (base_meta.catalog.as_ref(), end_meta.catalog.as_ref()) {
        (Some(base_catalog), Some(target_catalog)) => folders_between(
            &base_catalog.dirs,
            &target_catalog.dirs,
            &runs[base_index..=end_index],
            max_folders,
        ),
        _ => Vec::new(),
    };
    LocationGrowth {
        location_key,
        roots: end_meta
            .roots
            .iter()
            .map(|root| root.display_path.clone())
            .collect(),
        span_days,
        base_scan_id: base_meta.id.clone(),
        target_scan_id: end_meta.id.clone(),
        base_at: base_meta.created_at.clone(),
        target_at: end_meta.created_at.clone(),
        base_allocated: base_meta.totals.allocated,
        target_allocated: end_meta.totals.allocated,
        delta: end_meta.totals.allocated as i64 - base_meta.totals.allocated as i64,
        folders,
    }
}

fn folders_between(
    base_dirs: &[crate::catalog::CatalogEntry],
    target_dirs: &[crate::catalog::CatalogEntry],
    runs: &[(i64, &SnapshotMeta)],
    max_folders: usize,
) -> Vec<FolderGrowth> {
    let base_lookup: HashMap<&str, u64> = base_dirs
        .iter()
        .map(|entry| (entry.path.as_str(), entry.allocated))
        .collect();
    let rows = compare_entries(base_dirs, target_dirs, MAX_DIRS);
    let grown: Vec<_> = rows.into_iter().filter(|row| row.delta > 0).collect();
    let grown: Vec<_> = grown
        .iter()
        .filter(|row| {
            !grown
                .iter()
                .any(|other| other.path != row.path && is_descendant(&other.path, &row.path))
        })
        .cloned()
        .collect();
    let mut folders = Vec::new();
    for row in grown {
        if folders.len() >= max_folders {
            break;
        }
        let base_allocated = base_lookup.get(row.path.as_str()).copied().unwrap_or(0);
        let mut points: Vec<GrowthPoint> = Vec::new();
        for (index, (_, meta)) in runs.iter().enumerate() {
            let value = if index == 0 {
                Some(base_allocated)
            } else {
                meta.catalog
                    .as_ref()
                    .and_then(|catalog| find_entry(&catalog.dirs, &row.path))
            };
            if let Some(allocated) = value {
                points.push(GrowthPoint {
                    at: meta.created_at.clone(),
                    allocated,
                });
            }
        }
        if points.is_empty() {
            continue;
        }
        let top_child = best_child(&row.path, target_dirs, &base_lookup);
        folders.push(FolderGrowth {
            path: row.path.clone(),
            name: node_name(&row.path),
            base_allocated,
            target_allocated: row.target_allocated,
            delta: row.delta,
            points,
            top_child,
        });
    }
    folders
}

fn find_entry(entries: &[crate::catalog::CatalogEntry], path: &str) -> Option<u64> {
    entries
        .iter()
        .find(|entry| entry.path == path)
        .map(|entry| entry.allocated)
}

fn best_child(
    parent: &str,
    target_dirs: &[crate::catalog::CatalogEntry],
    base_lookup: &HashMap<&str, u64>,
) -> Option<GrowthChild> {
    let mut best: Option<GrowthChild> = None;
    for entry in target_dirs {
        let Some(name) = direct_child(parent, &entry.path) else {
            continue;
        };
        let base = base_lookup.get(entry.path.as_str()).copied().unwrap_or(0);
        let delta = entry.allocated as i64 - base as i64;
        if delta <= 0 {
            continue;
        }
        let candidate = GrowthChild {
            path: entry.path.clone(),
            name: name.to_owned(),
            delta,
            allocated: entry.allocated,
        };
        let replace = match &best {
            Some(current) => {
                delta > current.delta || (delta == current.delta && candidate.path < current.path)
            }
            None => true,
        };
        if replace {
            best = Some(candidate);
        }
    }
    best
}

fn strip_parent<'a>(parent: &str, path: &'a str) -> Option<&'a str> {
    let rest = if parent.ends_with('/') || parent.ends_with('\\') {
        path.strip_prefix(parent)?
    } else {
        let rest = path.strip_prefix(parent)?;
        rest.strip_prefix('/').or_else(|| rest.strip_prefix('\\'))?
    };
    if rest.is_empty() {
        return None;
    }
    Some(rest)
}

/// The leaf name when `path` sits directly inside `parent`.
fn direct_child<'a>(parent: &str, path: &'a str) -> Option<&'a str> {
    let rest = strip_parent(parent, path)?;
    if rest.contains('/') || rest.contains('\\') {
        return None;
    }
    Some(rest)
}

fn is_descendant(parent: &str, path: &str) -> bool {
    strip_parent(parent, path).is_some()
}

fn node_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_owned()
}

fn parse_at(value: &str) -> Option<i64> {
    OffsetDateTime::parse(value, &Rfc3339)
        .ok()
        .map(OffsetDateTime::unix_timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogEntry, ScanCatalog};
    use crate::coverage::{Confidence, RootCoverage, ScanScope};
    use crate::scan::ScanOptions;
    use crate::store::{CoverageSummary, LiveStateMeta, SnapshotTotals};

    fn root(path: &str) -> RootCoverage {
        RootCoverage {
            display_path: path.to_owned(),
            path_b64: String::new(),
            volume_id: None,
            is_volume_root: false,
            source: Default::default(),
            read_only: false,
            read_only_mount: false,
        }
    }

    fn meta(
        id: &str,
        at: &str,
        total: u64,
        root_path: &str,
        dirs: Option<&[(&str, u64)]>,
    ) -> SnapshotMeta {
        let catalog = dirs.map(|entries| ScanCatalog {
            dirs: entries
                .iter()
                .map(|(path, allocated)| CatalogEntry {
                    path: (*path).to_owned(),
                    allocated: *allocated,
                })
                .collect(),
            files: Vec::new(),
            types: Vec::new(),
        });
        SnapshotMeta {
            format: 3,
            tree_format: 1,
            id: id.to_owned(),
            app_version: "test".to_owned(),
            created_at: at.to_owned(),
            finished_at: Some(at.to_owned()),
            updated_at: Some(at.to_owned()),
            status: ScanStatus::Complete,
            roots: vec![root(root_path)],
            scope: ScanScope {
                roots: vec![root(root_path)],
                exclude_patterns: Vec::new(),
                include_hidden: true,
                cross_filesystems: false,
                follow_symlinks: false,
            },
            options: ScanOptions::default(),
            totals: SnapshotTotals {
                logical: total,
                allocated: total,
                files: 1,
                dirs: 1,
            },
            coverage: CoverageSummary {
                scope_completeness: 1.0,
                volume_coverage: None,
                volume_used_bytes: 0,
                confidence: Confidence::High,
                issue_count: 0,
                canceled: false,
            },
            duration_ms: 0,
            pinned: false,
            keep_tree: false,
            tree_bytes: None,
            live: LiveStateMeta::default(),
            origin: Default::default(),
            catalog,
        }
    }

    fn dirs(entries: &[(&str, u64)]) -> Vec<CatalogEntry> {
        entries
            .iter()
            .map(|(path, allocated)| CatalogEntry {
                path: (*path).to_owned(),
                allocated: *allocated,
            })
            .collect()
    }

    const ROOT: &str = "/Users/me";

    #[test]
    fn names_grown_folders_and_the_child_that_grew_most() {
        let base = meta(
            "base",
            "2026-12-01T00:00:00Z",
            100,
            ROOT,
            Some(&[
                ("/Users/me/Library/Caches", 20),
                ("/Users/me/Library/Caches/com.foo.app", 15),
                ("/Users/me/Projects", 10),
                ("/Users/me/Library/Caches/com.bar.app", 5),
            ]),
        );
        let middle = meta(
            "middle",
            "2026-12-06T00:00:00Z",
            115,
            ROOT,
            Some(&[
                ("/Users/me/Library/Caches", 30),
                ("/Users/me/Library/Caches/com.foo.app", 25),
                ("/Users/me/Projects", 11),
                ("/Users/me/Library/Caches/com.bar.app", 5),
            ]),
        );
        let end = meta(
            "end",
            "2026-12-11T00:00:00Z",
            140,
            ROOT,
            Some(&[
                ("/Users/me/Library/Caches", 50),
                ("/Users/me/Library/Caches/com.foo.app", 45),
                ("/Users/me/Projects", 12),
                ("/Users/me/Library/Caches/com.bar.app", 5),
            ]),
        );
        let report = report(&[end.clone(), base.clone(), middle.clone()], 7, 10);
        assert_eq!(report.window_days, 7);
        assert_eq!(report.locations.len(), 1);
        let location = &report.locations[0];
        assert_eq!(location.base_scan_id, "base");
        assert_eq!(location.target_scan_id, "end");
        assert_eq!(location.delta, 40);
        assert_eq!(location.roots, vec![ROOT.to_owned()]);
        assert!((location.span_days - 10.0).abs() < 1e-9);

        assert_eq!(location.folders.len(), 2);
        let caches = &location.folders[0];
        assert_eq!(caches.path, "/Users/me/Library/Caches");
        assert_eq!(caches.name, "Caches");
        assert_eq!(caches.base_allocated, 20);
        assert_eq!(caches.target_allocated, 50);
        assert_eq!(caches.delta, 30);
        assert_eq!(
            caches
                .points
                .iter()
                .map(|point| point.allocated)
                .collect::<Vec<_>>(),
            vec![20, 30, 50]
        );
        let child = caches.top_child.as_ref().expect("top child");
        assert_eq!(child.name, "com.foo.app");
        assert_eq!(child.path, "/Users/me/Library/Caches/com.foo.app");
        assert_eq!(child.delta, 30);

        let projects = &location.folders[1];
        assert_eq!(projects.path, "/Users/me/Projects");
        assert_eq!(projects.delta, 2);
        assert!(projects.top_child.is_none());
    }

    #[test]
    fn anchors_the_window_to_the_newest_run() {
        let runs = [
            meta("d0", "2026-12-01T00:00:00Z", 100, ROOT, None),
            meta("d5", "2026-12-06T00:00:00Z", 120, ROOT, None),
            meta("d10", "2026-12-11T00:00:00Z", 150, ROOT, None),
        ];
        let weekly = report(&runs, 7, 5);
        assert_eq!(weekly.locations[0].base_scan_id, "d0");
        let short = report(&runs, 3, 5);
        assert_eq!(short.locations[0].base_scan_id, "d5");
        assert_eq!(short.locations[0].delta, 30);
        assert!(short.locations[0].folders.is_empty());
    }

    #[test]
    fn falls_back_to_the_earliest_run_when_history_is_young() {
        let runs = [
            meta("d9", "2026-12-10T00:00:00Z", 100, ROOT, None),
            meta("d10", "2026-12-11T00:00:00Z", 110, ROOT, None),
        ];
        let report = report(&runs, 30, 5);
        assert_eq!(report.locations[0].base_scan_id, "d9");
        assert!((report.locations[0].span_days - 1.0).abs() < 1e-9);
        assert_eq!(report.locations[0].delta, 10);
    }

    #[test]
    fn skips_locations_with_a_single_run_or_unfinished_runs() {
        let single = meta("only", "2026-12-11T00:00:00Z", 100, ROOT, None);
        assert!(report(&[single], 7, 5).locations.is_empty());

        let mut canceled = meta("canceled", "2026-12-11T00:00:00Z", 130, ROOT, None);
        canceled.status = ScanStatus::Canceled;
        let base = meta("base", "2026-12-01T00:00:00Z", 100, ROOT, None);
        assert!(report(&[base, canceled], 7, 5).locations.is_empty());
    }

    #[test]
    fn groups_locations_and_orders_them_by_growth() {
        let a0 = meta("a0", "2026-12-01T00:00:00Z", 100, "/Users/me/Photos", None);
        let a1 = meta("a1", "2026-12-11T00:00:00Z", 110, "/Users/me/Photos", None);
        let b0 = meta("b0", "2026-12-01T00:00:00Z", 100, "/Users/me/Work", None);
        let b1 = meta("b1", "2026-12-11T00:00:00Z", 300, "/Users/me/Work", None);
        let report = report(&[a0, b0, a1, b1], 7, 5);
        assert_eq!(report.locations.len(), 2);
        assert_eq!(report.locations[0].roots, vec!["/Users/me/Work".to_owned()]);
        assert_eq!(report.locations[0].delta, 200);
        assert_eq!(
            report.locations[1].roots,
            vec!["/Users/me/Photos".to_owned()]
        );
    }

    #[test]
    fn child_matching_is_direct_and_cross_platform() {
        assert_eq!(direct_child("/a/b", "/a/b/c"), Some("c"));
        assert_eq!(direct_child("/a/b", "/a/b/c/d"), None);
        assert_eq!(direct_child("/a/b", "/a/bc"), None);
        assert_eq!(direct_child("/a/b", "/a/b"), None);
        assert_eq!(
            direct_child("C:\\Users\\me\\AppData", "C:\\Users\\me\\AppData\\Local"),
            Some("Local")
        );
        assert_eq!(direct_child("/", "/Users"), Some("Users"));
        assert_eq!(direct_child("/", "/"), None);
        assert!(is_descendant("/", "/Users/me"));
        assert!(!is_descendant("/", "/"));
        assert_eq!(direct_child("C:\\", "C:\\Users"), Some("Users"));
        assert!(is_descendant("C:\\", "C:\\Users\\me"));
        assert_eq!(node_name("/a/b/c/"), "c");
        assert_eq!(node_name("C:\\Users\\me\\Thing"), "Thing");
    }

    #[test]
    fn child_skips_descendants_and_unrelated_paths() {
        let base_lookup: HashMap<&str, u64> =
            [("/a/Parent/Grand/Deep", 5u64)].into_iter().collect();
        let target = dirs(&[
            ("/a/Parent", 100),
            ("/a/Parent/Grand", 40),
            ("/a/Parent/Grand/Deep", 80),
            ("/a/Parent/Other", 25),
            ("/a/Parent2/Nope", 90),
            ("/b/Parent/Nope", 90),
        ]);
        let child = best_child("/a/Parent", &target, &base_lookup).expect("child");
        assert_eq!(child.name, "Grand");
        assert_eq!(child.delta, 40);
    }

    #[test]
    fn between_runs_compares_the_newest_pair() {
        let base = meta("base", "2026-12-01T00:00:00Z", 100, ROOT, None);
        let target = meta("target", "2026-12-11T00:00:00Z", 140, ROOT, None);
        let growth = between_runs(&base, &target, 5).expect("growth");
        assert_eq!(growth.base_scan_id, "base");
        assert_eq!(growth.target_scan_id, "target");
        assert_eq!(growth.delta, 40);
        assert!(between_runs(&target, &base, 5).is_none());

        let other = meta("other", "2026-12-11T00:00:00Z", 140, "/Users/me/Work", None);
        assert!(between_runs(&base, &other, 5).is_none());
    }
}
