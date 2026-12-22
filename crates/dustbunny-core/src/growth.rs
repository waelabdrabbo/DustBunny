//! Growth across a location's history records.
//!
//! History keeps each run's largest folders. Comparing the newest run with the
//! newest run about a window earlier names the deepest folders that explain the
//! growth. Runs that read with other options or other access are never compared.

use crate::catalog::{CatalogEntry, MAX_DIRS, cutoff};
use crate::diff::{access_differs, options_differ};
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
    pub at_least: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderGrowth {
    pub path: String,
    pub name: String,
    pub base_allocated: u64,
    pub target_allocated: u64,
    pub delta: i64,
    /// The earlier size was not recorded, so `delta` is the smallest growth the
    /// records prove and `base_allocated` the largest size it can have had.
    pub at_least: bool,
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
    /// False when either run was recorded without folder sizes.
    pub folders_recorded: bool,
    pub folders: Vec<FolderGrowth>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaselineReason {
    Options,
    Access,
}

/// A location whose newest run has no earlier run it can be compared with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBaseline {
    pub location_key: String,
    pub roots: Vec<String>,
    pub at: String,
    pub reason: BaselineReason,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GrowthReport {
    pub window_days: u32,
    pub locations: Vec<LocationGrowth>,
    pub new_baselines: Vec<NewBaseline>,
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
    let mut locations: Vec<LocationGrowth> = Vec::new();
    let mut new_baselines: Vec<NewBaseline> = Vec::new();
    for (key, mut runs) in groups {
        runs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        let Some(&(_, newest)) = runs.last() else {
            continue;
        };
        let latest_mismatch = runs
            .iter()
            .rev()
            .find_map(|(_, meta)| mismatch(meta, newest));
        runs.retain(|(_, meta)| mismatch(meta, newest).is_none());
        match (runs.len(), latest_mismatch) {
            (1, Some(reason)) => new_baselines.push(NewBaseline {
                location_key: key,
                roots: root_paths(newest),
                at: newest.created_at.clone(),
                reason,
            }),
            _ => locations.extend(location_growth(key, &runs, window_days, max_folders)),
        }
    }
    new_baselines.sort_by(|a, b| a.location_key.cmp(&b.location_key));
    locations.sort_by(|a, b| {
        b.delta
            .cmp(&a.delta)
            .then_with(|| b.folders.len().cmp(&a.folders.len()))
            .then_with(|| a.location_key.cmp(&b.location_key))
    });
    GrowthReport {
        window_days,
        locations,
        new_baselines,
    }
}

/// Why the sizes two runs measured cannot be set against each other.
fn mismatch(base: &SnapshotMeta, target: &SnapshotMeta) -> Option<BaselineReason> {
    if options_differ(&base.scope, &target.scope) {
        Some(BaselineReason::Options)
    } else if access_differs(base, target) {
        Some(BaselineReason::Access)
    } else {
        None
    }
}

fn root_paths(meta: &SnapshotMeta) -> Vec<String> {
    meta.roots
        .iter()
        .map(|root| root.display_path.clone())
        .collect()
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
    if target_at <= base_at || mismatch(base, target).is_some() {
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
        roots: root_paths(end_meta),
        span_days,
        base_scan_id: base_meta.id.clone(),
        target_scan_id: end_meta.id.clone(),
        base_at: base_meta.created_at.clone(),
        target_at: end_meta.created_at.clone(),
        base_allocated: base_meta.totals.allocated,
        target_allocated: end_meta.totals.allocated,
        delta: end_meta.totals.allocated as i64 - base_meta.totals.allocated as i64,
        folders_recorded: base_meta.catalog.is_some() && end_meta.catalog.is_some(),
        folders,
    }
}

struct Grown<'a> {
    path: &'a str,
    base: u64,
    target: u64,
    delta: i64,
    at_least: bool,
}

/// Folders the later run recorded at a size the earlier run cannot match. A
/// full list drops everything at or below its smallest entry, so a folder
/// missing from it may already have been that large.
fn grown_entries<'a>(base: &[CatalogEntry], target: &'a [CatalogEntry]) -> Vec<Grown<'a>> {
    let base_lookup: HashMap<&str, u64> = base
        .iter()
        .map(|entry| (entry.path.as_str(), entry.allocated))
        .collect();
    let base_cutoff = cutoff(base, MAX_DIRS);
    target
        .iter()
        .filter_map(|entry| {
            let recorded = base_lookup.get(entry.path.as_str()).copied();
            let base = recorded.or(base_cutoff).unwrap_or(0);
            let delta = entry.allocated as i64 - base as i64;
            (delta > 0).then_some(Grown {
                path: &entry.path,
                base,
                target: entry.allocated,
                delta,
                at_least: recorded.is_none() && base_cutoff.is_some(),
            })
        })
        .collect()
}

/// Grown folders below `parent` with no other grown folder in between.
fn nearest<'g, 'a>(parent: Option<&str>, grown: &'g [Grown<'a>]) -> Vec<&'g Grown<'a>> {
    let below: Vec<&Grown> = grown
        .iter()
        .filter(|entry| parent.is_none_or(|parent| is_descendant(parent, entry.path)))
        .collect();
    below
        .iter()
        .filter(|entry| {
            !below
                .iter()
                .any(|other| is_descendant(other.path, entry.path))
        })
        .copied()
        .collect()
}

/// Replace a folder with the ones inside it for as long as those explain at
/// least two thirds of its growth, and pair the last one with the child that
/// grew the most.
fn explain<'g, 'a>(
    entry: &'g Grown<'a>,
    grown: &'g [Grown<'a>],
    found: &mut Vec<(&'g Grown<'a>, Option<&'g Grown<'a>>)>,
) {
    let inside = nearest(Some(entry.path), grown);
    let explained: i64 = inside.iter().map(|child| child.delta).sum();
    if explained > 0 && explained.saturating_mul(3) >= entry.delta.saturating_mul(2) {
        for child in inside {
            explain(child, grown, found);
        }
        return;
    }
    let top = inside
        .into_iter()
        .max_by(|a, b| a.delta.cmp(&b.delta).then_with(|| b.path.cmp(a.path)));
    found.push((entry, top));
}

fn folders_between(
    base_dirs: &[CatalogEntry],
    target_dirs: &[CatalogEntry],
    runs: &[(i64, &SnapshotMeta)],
    max_folders: usize,
) -> Vec<FolderGrowth> {
    let grown = grown_entries(base_dirs, target_dirs);
    let mut found = Vec::new();
    for entry in nearest(None, &grown) {
        explain(entry, &grown, &mut found);
    }
    found.sort_by(|(a, _), (b, _)| b.delta.cmp(&a.delta).then_with(|| a.path.cmp(b.path)));
    found.truncate(max_folders);
    found
        .into_iter()
        .map(|(entry, top)| FolderGrowth {
            path: entry.path.to_owned(),
            name: node_name(entry.path),
            base_allocated: entry.base,
            target_allocated: entry.target,
            delta: entry.delta,
            at_least: entry.at_least,
            points: runs
                .iter()
                .filter_map(|(_, meta)| {
                    let catalog = meta.catalog.as_ref()?;
                    Some(GrowthPoint {
                        at: meta.created_at.clone(),
                        allocated: find_entry(&catalog.dirs, entry.path)
                            .or_else(|| cutoff(&catalog.dirs, MAX_DIRS).is_none().then_some(0))?,
                    })
                })
                .collect(),
            top_child: top.map(|child| GrowthChild {
                path: child.path.to_owned(),
                name: node_name(child.path),
                delta: child.delta,
                allocated: child.target,
                at_least: child.at_least,
            }),
        })
        .collect()
}

fn find_entry(entries: &[CatalogEntry], path: &str) -> Option<u64> {
    entries
        .iter()
        .find(|entry| entry.path == path)
        .map(|entry| entry.allocated)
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

    const ROOT: &str = "/Users/me";

    #[test]
    fn names_grown_folders_with_their_recorded_sizes() {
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
        assert_eq!(caches.path, "/Users/me/Library/Caches/com.foo.app");
        assert_eq!(caches.name, "com.foo.app");
        assert_eq!(caches.base_allocated, 15);
        assert_eq!(caches.target_allocated, 45);
        assert_eq!(caches.delta, 30);
        assert_eq!(
            caches
                .points
                .iter()
                .map(|point| point.allocated)
                .collect::<Vec<_>>(),
            vec![15, 25, 45]
        );
        assert!(caches.top_child.is_none());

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
    fn descendants_match_on_whole_names_and_either_separator() {
        assert!(is_descendant("/a/b", "/a/b/c/d"));
        assert!(!is_descendant("/a/b", "/a/bc"));
        assert!(!is_descendant("/a/b", "/a/b"));
        assert!(is_descendant("/", "/Users/me"));
        assert!(!is_descendant("/", "/"));
        assert!(is_descendant("C:\\", "C:\\Users\\me"));
        assert!(is_descendant(
            "C:\\Users\\me\\AppData",
            "C:\\Users\\me\\AppData\\Local"
        ));
        assert_eq!(node_name("/a/b/c/"), "c");
        assert_eq!(node_name("C:\\Users\\me\\Thing"), "Thing");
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

    /// A full folder list: `named` plus unchanged filler down to `smallest`.
    fn full(named: &[(&str, u64)], smallest: u64) -> Vec<(String, u64)> {
        let mut entries: Vec<(String, u64)> = named
            .iter()
            .map(|(path, size)| ((*path).to_owned(), *size))
            .collect();
        for index in entries.len()..MAX_DIRS {
            entries.push((format!("/Users/me/Filler{index:02}"), smallest));
        }
        entries
    }

    fn pair(
        base: &[(String, u64)],
        target: &[(String, u64)],
        delta: u64,
    ) -> (SnapshotMeta, SnapshotMeta) {
        let borrow = |entries: &[(String, u64)]| -> Vec<CatalogEntry> {
            entries
                .iter()
                .map(|(path, allocated)| CatalogEntry {
                    path: path.clone(),
                    allocated: *allocated,
                })
                .collect()
        };
        let mut from = meta("base", "2026-12-01T00:00:00Z", 1_000, ROOT, Some(&[]));
        let mut to = meta(
            "end",
            "2026-12-08T00:00:00Z",
            1_000 + delta,
            ROOT,
            Some(&[]),
        );
        from.catalog.as_mut().unwrap().dirs = borrow(base);
        to.catalog.as_mut().unwrap().dirs = borrow(target);
        (from, to)
    }

    #[test]
    fn a_folder_new_to_a_full_list_grew_by_at_least_the_part_above_the_cutoff() {
        let base = full(&[], 100);
        let mut target = full(&[], 100);
        target[0] = ("/Users/me/Movies".to_owned(), 110);
        let (from, to) = pair(&base, &target, 15);
        let growth = between_runs(&from, &to, 5).expect("growth");
        assert_eq!(growth.folders.len(), 1);
        let folder = &growth.folders[0];
        assert_eq!(folder.path, "/Users/me/Movies");
        assert_eq!(folder.delta, 10);
        assert!(folder.at_least);
        assert_eq!(folder.points.len(), 1);
    }

    #[test]
    fn a_folder_new_to_a_short_list_grew_by_its_whole_size() {
        let (from, to) = pair(
            &[("/Users/me/Docs".to_owned(), 50)],
            &[
                ("/Users/me/Movies".to_owned(), 110),
                ("/Users/me/Docs".to_owned(), 50),
            ],
            110,
        );
        let folder = &between_runs(&from, &to, 5).expect("growth").folders[0];
        assert_eq!(folder.delta, 110);
        assert!(!folder.at_least);
    }

    #[test]
    fn a_child_never_claims_growth_its_unrecorded_size_could_explain() {
        let base = full(&[("/Users/me/Work", 400)], 100);
        let target = full(
            &[("/Users/me/Work", 430), ("/Users/me/Work/render", 105)],
            100,
        );
        let (from, to) = pair(&base, &target, 30);
        let folder = &between_runs(&from, &to, 5).expect("growth").folders[0];
        assert_eq!(folder.path, "/Users/me/Work");
        assert_eq!(folder.delta, 30);
        let child = folder.top_child.as_ref().expect("child");
        assert_eq!(child.delta, 5);
        assert!(child.at_least);
    }

    #[test]
    fn follows_the_growth_down_to_the_folder_that_explains_it() {
        let base = full(
            &[
                ("/Users", 900),
                ("/Users/me", 890),
                ("/Users/me/Library", 600),
                ("/Users/me/Library/Caches", 300),
                ("/Users/me/Library/Caches/com.foo.app", 200),
            ],
            100,
        );
        let target = full(
            &[
                ("/Users", 1_000),
                ("/Users/me", 990),
                ("/Users/me/Library", 698),
                ("/Users/me/Library/Caches", 395),
                ("/Users/me/Library/Caches/com.foo.app", 290),
            ],
            100,
        );
        let (from, to) = pair(&base, &target, 100);
        let folders = between_runs(&from, &to, 5).expect("growth").folders;
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].path, "/Users/me/Library/Caches/com.foo.app");
        assert_eq!(folders[0].delta, 90);
    }

    #[test]
    fn names_each_folder_when_the_growth_is_shared() {
        let base = full(
            &[
                ("/Users/me", 890),
                ("/Users/me/Library", 300),
                ("/Users/me/Downloads", 200),
            ],
            100,
        );
        let target = full(
            &[
                ("/Users/me", 990),
                ("/Users/me/Library", 340),
                ("/Users/me/Downloads", 250),
            ],
            100,
        );
        let (from, to) = pair(&base, &target, 100);
        let folders = between_runs(&from, &to, 5).expect("growth").folders;
        let named: Vec<_> = folders
            .iter()
            .map(|folder| (folder.path.as_str(), folder.delta))
            .collect();
        assert_eq!(
            named,
            vec![("/Users/me/Downloads", 50), ("/Users/me/Library", 40)]
        );
    }

    #[test]
    fn stays_on_the_parent_when_no_child_explains_the_growth() {
        let base = full(&[("/Users/me/Work", 400), ("/Users/me/Work/a", 200)], 100);
        let target = full(&[("/Users/me/Work", 500), ("/Users/me/Work/a", 230)], 100);
        let (from, to) = pair(&base, &target, 100);
        let folders = between_runs(&from, &to, 5).expect("growth").folders;
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].path, "/Users/me/Work");
        assert_eq!(folders[0].top_child.as_ref().expect("child").name, "a");
    }

    /// `unread` folders the run could not open out of `dirs` it visited.
    fn with_access(mut meta: SnapshotMeta, dirs: u32, unread: u32) -> SnapshotMeta {
        meta.totals.dirs = dirs;
        meta.coverage.scope_completeness = f64::from(dirs) / f64::from(dirs + unread);
        meta
    }

    #[test]
    fn newly_granted_access_starts_a_new_baseline_instead_of_growth() {
        let base = with_access(
            meta("base", "2026-12-01T00:00:00Z", 212, ROOT, None),
            405_026,
            538,
        );
        let end = with_access(
            meta("end", "2026-12-08T00:00:00Z", 245, ROOT, None),
            446_616,
            1,
        );
        assert!(between_runs(&base, &end, 5).is_none());
        let report = report(&[base, end], 7, 5);
        assert!(report.locations.is_empty());
        assert_eq!(report.new_baselines.len(), 1);
        assert_eq!(report.new_baselines[0].roots, vec![ROOT.to_owned()]);
        assert_eq!(report.new_baselines[0].at, "2026-12-08T00:00:00Z");
        assert_eq!(report.new_baselines[0].reason, BaselineReason::Access);
    }

    #[test]
    fn a_few_unreadable_folders_do_not_reset_the_baseline() {
        let base = with_access(
            meta("base", "2026-12-01T00:00:00Z", 230, ROOT, None),
            420_064,
            1,
        );
        let end = with_access(
            meta("end", "2026-12-08T00:00:00Z", 240, ROOT, None),
            420_053,
            5,
        );
        let report = report(&[base, end], 7, 5);
        assert_eq!(report.locations[0].delta, 10);
        assert!(report.new_baselines.is_empty());
    }

    #[test]
    fn compares_with_the_last_run_that_used_the_same_options() {
        let base = meta("base", "2026-12-01T00:00:00Z", 100, ROOT, None);
        let mut narrowed = meta("narrowed", "2026-12-04T00:00:00Z", 20, ROOT, None);
        narrowed.scope.exclude_patterns = vec!["**/Library".to_owned()];
        let end = meta("end", "2026-12-08T00:00:00Z", 110, ROOT, None);
        let mixed = report(&[base.clone(), narrowed.clone(), end], 3, 5);
        assert_eq!(mixed.locations[0].base_scan_id, "base");
        assert_eq!(mixed.locations[0].delta, 10);

        let reset = report(&[base, narrowed], 7, 5);
        assert!(reset.locations.is_empty());
        assert_eq!(reset.new_baselines[0].reason, BaselineReason::Options);
    }
}
