//! Lifetime cleanup impact derived from the cleanup journal.
//!
//! Bytes are split by what actually happened to them: moved to the Trash,
//! freed directly, or freed when the Trash was emptied. Categories come from
//! each item when recorded, otherwise from the entry's category or the label a
//! pro cleanup stores in `scan_id`. A path cleaned more than once is reported
//! as a refill, with the median gap between cleanups.

use crate::cleanup::{CleanupJournalEntry, CleanupJournalItem};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const SECONDS_PER_DAY: f64 = 86_400.0;

/// Refill candidates returned to the interface at most.
pub const REFILL_LIMIT: usize = 12;
/// Repeat-cleaned bytes a path needs before it is worth reporting.
pub const MIN_REFILL_BYTES: u64 = 1_048_576;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptCategory {
    pub category: String,
    pub bytes: u64,
    pub freed_bytes: u64,
    pub trashed_bytes: u64,
    pub cleaned: usize,
    pub last_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RefillCandidate {
    pub path: String,
    pub cleaned: usize,
    pub total_bytes: u64,
    /// Bytes removed by the second and later cleanups of this path.
    pub repeat_bytes: u64,
    pub first_at: String,
    pub last_at: String,
    /// Median days between cleanups.
    pub interval_days: f64,
    pub present_now: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CleanupReceipts {
    pub entry_count: usize,
    pub first_at: Option<String>,
    pub last_at: Option<String>,
    /// Direct frees plus bytes freed when the Trash was emptied.
    pub confirmed_freed_bytes: u64,
    /// Permanent deletions, archives, offloads, cloud evictions, and dedup.
    pub direct_freed_bytes: u64,
    pub trash_empty_bytes: u64,
    /// Bytes moved to the Trash; still on disk until it is emptied.
    pub trashed_bytes: u64,
    /// Entries written before a mode was recorded.
    pub unknown_bytes: u64,
    pub categories: Vec<ReceiptCategory>,
    pub refills: Vec<RefillCandidate>,
    /// Repeat-cleaned bytes across every refilled path, before the list cap.
    pub refill_bytes: u64,
    /// Number of paths cleaned more than once, before the list cap.
    pub refill_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Trashed,
    Freed,
    None,
}

struct RefillState {
    cleaned: usize,
    total_bytes: u64,
    repeat_bytes: u64,
    first_at: String,
    last_ts: i64,
    last_at: String,
    intervals: Vec<f64>,
}

pub fn analyze(
    entries: &[CleanupJournalEntry],
    refill_limit: usize,
    min_refill_bytes: u64,
) -> CleanupReceipts {
    let mut receipts = CleanupReceipts::default();
    let mut categories: HashMap<String, ReceiptCategory> = HashMap::new();
    let mut states: HashMap<String, RefillState> = HashMap::new();
    let mut order: Vec<(Option<i64>, usize)> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (parse_at(&entry.at), index))
        .collect();
    order.sort_by_key(|(at, _)| *at);

    for (ts, index) in order {
        let entry = &entries[index];
        receipts.entry_count += 1;
        if let Some(ts) = ts {
            if receipts
                .first_at
                .as_ref()
                .is_none_or(|first| ts < parse_at(first).unwrap_or(i64::MAX))
            {
                receipts.first_at = Some(entry.at.clone());
            }
            if receipts
                .last_at
                .as_ref()
                .is_none_or(|last| ts >= parse_at(last).unwrap_or(i64::MIN))
            {
                receipts.last_at = Some(entry.at.clone());
            }
        }

        let mode = entry.mode.as_str();
        let bucket = match mode {
            "trash" => {
                receipts.trashed_bytes = receipts.trashed_bytes.saturating_add(entry.bytes);
                Bucket::Trashed
            }
            "permanent" | "archive" | "offload" | "evict" | "zero_loss_dedup" => {
                receipts.direct_freed_bytes =
                    receipts.direct_freed_bytes.saturating_add(entry.bytes);
                Bucket::Freed
            }
            "trash_empty" => {
                receipts.trash_empty_bytes = receipts.trash_empty_bytes.saturating_add(entry.bytes);
                Bucket::None
            }
            _ => {
                receipts.unknown_bytes = receipts.unknown_bytes.saturating_add(entry.bytes);
                Bucket::None
            }
        };

        if bucket != Bucket::None {
            if entry.items.is_empty() {
                let category = classify(entry, None);
                add_category(
                    &mut categories,
                    &category,
                    entry.bytes,
                    bucket,
                    &entry.at,
                    entry.removed.max(1),
                );
            } else {
                for item in &entry.items {
                    let category = classify(entry, Some(item));
                    add_category(
                        &mut categories,
                        &category,
                        item.allocated,
                        bucket,
                        &entry.at,
                        1,
                    );
                }
            }
        }

        if mode == "trash_empty" || entry.items.is_empty() {
            continue;
        }
        let Some(now_ts) = ts else {
            continue;
        };
        let mut per_path: HashMap<&str, u64> = HashMap::new();
        for item in &entry.items {
            let path = item.path.trim();
            if path.is_empty() {
                continue;
            }
            let slot = per_path.entry(path).or_default();
            *slot = slot.saturating_add(item.allocated);
        }
        for (path, allocated) in per_path {
            let state = states
                .entry(path.to_owned())
                .or_insert_with(|| RefillState {
                    cleaned: 0,
                    total_bytes: 0,
                    repeat_bytes: 0,
                    first_at: entry.at.clone(),
                    last_ts: now_ts,
                    last_at: entry.at.clone(),
                    intervals: Vec::new(),
                });
            if state.cleaned > 0 {
                state.repeat_bytes = state.repeat_bytes.saturating_add(allocated);
                if now_ts > state.last_ts {
                    state
                        .intervals
                        .push((now_ts - state.last_ts) as f64 / SECONDS_PER_DAY);
                }
                state.last_ts = now_ts;
                state.last_at = entry.at.clone();
            }
            state.cleaned += 1;
            state.total_bytes = state.total_bytes.saturating_add(allocated);
        }
    }

    receipts.confirmed_freed_bytes = receipts
        .direct_freed_bytes
        .saturating_add(receipts.trash_empty_bytes);

    let mut category_rows: Vec<ReceiptCategory> = categories.into_values().collect();
    category_rows.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| b.cleaned.cmp(&a.cleaned))
            .then_with(|| a.category.cmp(&b.category))
    });
    receipts.categories = category_rows;

    let mut candidates: Vec<RefillCandidate> = states
        .into_iter()
        .filter_map(|(path, state)| {
            if state.cleaned < 2 || state.repeat_bytes < min_refill_bytes {
                return None;
            }
            let mut intervals = state.intervals;
            let interval_days = median(&mut intervals);
            Some(RefillCandidate {
                path,
                cleaned: state.cleaned,
                total_bytes: state.total_bytes,
                repeat_bytes: state.repeat_bytes,
                first_at: state.first_at,
                last_at: state.last_at,
                interval_days,
                present_now: false,
            })
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.repeat_bytes
            .cmp(&a.repeat_bytes)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
            .then_with(|| a.path.cmp(&b.path))
    });
    receipts.refill_count = candidates.len();
    receipts.refill_bytes = candidates.iter().fold(0u64, |sum, candidate| {
        sum.saturating_add(candidate.repeat_bytes)
    });
    candidates.truncate(refill_limit);
    receipts.refills = candidates;
    receipts
}

fn add_category(
    categories: &mut HashMap<String, ReceiptCategory>,
    category: &str,
    bytes: u64,
    bucket: Bucket,
    at: &str,
    cleaned: usize,
) {
    let row = categories
        .entry(category.to_owned())
        .or_insert_with(|| ReceiptCategory {
            category: category.to_owned(),
            ..ReceiptCategory::default()
        });
    row.bytes = row.bytes.saturating_add(bytes);
    row.cleaned += cleaned;
    if bucket == Bucket::Trashed {
        row.trashed_bytes = row.trashed_bytes.saturating_add(bytes);
    } else if bucket == Bucket::Freed {
        row.freed_bytes = row.freed_bytes.saturating_add(bytes);
    }
    row.last_at = Some(at.to_owned());
}

fn classify(entry: &CleanupJournalEntry, item: Option<&CleanupJournalItem>) -> String {
    if let Some(category) = item.and_then(|item| item.category) {
        return category.as_str().to_owned();
    }
    if let Some(category) = entry
        .category
        .as_deref()
        .map(str::trim)
        .filter(|category| !category.is_empty())
    {
        return category.to_owned();
    }
    if entry.mode == "zero_loss_dedup" {
        return "duplicates".to_owned();
    }
    if entry
        .scan_id
        .strip_prefix("rule:")
        .is_some_and(|id| !id.trim().is_empty())
    {
        return "hygiene_rules".to_owned();
    }
    match entry.scan_id.trim() {
        "apps_leftovers" => return "app_leftovers".to_owned(),
        "apps_extensions" => return "app_extensions".to_owned(),
        "apps_thin_binaries" => return "app_binaries".to_owned(),
        "apps_localizations" => return "app_localizations".to_owned(),
        "project_artifacts" => return "project_artifacts".to_owned(),
        "domain_cleaners" => return "domain_cleaners".to_owned(),
        "reclaim_offload" => return "reclaim_offload".to_owned(),
        "reclaim_archive" => return "reclaim_archive".to_owned(),
        "cloud_local_copies" => return "cloud_local_copies".to_owned(),
        _ => {}
    }
    "other".to_owned()
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

fn parse_at(value: &str) -> Option<i64> {
    OffsetDateTime::parse(value, &Rfc3339)
        .ok()
        .map(OffsetDateTime::unix_timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::CleanupCategory;

    fn item(path: &str, category: Option<&str>, allocated: u64) -> CleanupJournalItem {
        let category = category.map(|key| {
            serde_json::from_str::<CleanupCategory>(&format!("\"{key}\""))
                .expect("known cleanup category")
        });
        CleanupJournalItem {
            path: path.to_owned(),
            category,
            allocated,
        }
    }

    fn entry(
        at: &str,
        mode: &str,
        category: Option<&str>,
        scan_id: &str,
        bytes: u64,
        removed: usize,
        items: Vec<CleanupJournalItem>,
    ) -> CleanupJournalEntry {
        CleanupJournalEntry {
            at: at.to_owned(),
            scan_id: scan_id.to_owned(),
            mode: mode.to_owned(),
            category: category.map(str::to_owned),
            bytes,
            removed,
            failed: 0,
            items,
        }
    }

    #[test]
    fn splits_bytes_by_outcome() {
        let entries = vec![
            entry(
                "2026-01-01T00:00:00Z",
                "trash",
                None,
                "s1",
                1_000,
                1,
                vec![],
            ),
            entry(
                "2026-01-02T00:00:00Z",
                "permanent",
                None,
                "s2",
                500,
                1,
                vec![],
            ),
            entry(
                "2026-01-03T00:00:00Z",
                "trash_empty",
                None,
                "",
                300,
                0,
                vec![],
            ),
            entry(
                "2026-01-04T00:00:00Z",
                "archive",
                None,
                "reclaim_archive",
                200,
                1,
                vec![],
            ),
            entry("2026-01-05T00:00:00Z", "", None, "s3", 50, 1, vec![]),
            entry(
                "2026-01-06T00:00:00Z",
                "trash",
                None,
                "s4",
                40,
                1,
                vec![item("/a", Some("caches"), 40)],
            ),
        ];
        let receipts = analyze(&entries, 10, 0);
        assert_eq!(receipts.entry_count, 6);
        assert_eq!(receipts.trashed_bytes, 1_040);
        assert_eq!(receipts.direct_freed_bytes, 700);
        assert_eq!(receipts.trash_empty_bytes, 300);
        assert_eq!(receipts.confirmed_freed_bytes, 1_000);
        assert_eq!(receipts.unknown_bytes, 50);
        assert_eq!(receipts.first_at.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(receipts.last_at.as_deref(), Some("2026-01-06T00:00:00Z"));
    }

    #[test]
    fn attributes_categories_from_items_and_entry_labels() {
        let entries = vec![
            entry(
                "2026-01-01T00:00:00Z",
                "trash",
                None,
                "s1",
                150,
                2,
                vec![
                    item("/caches/a", Some("caches"), 100),
                    item("/logs/b", Some("logs"), 50),
                ],
            ),
            entry(
                "2026-01-02T00:00:00Z",
                "permanent",
                Some("app_uninstall"),
                "",
                400,
                1,
                vec![],
            ),
            entry(
                "2026-01-03T00:00:00Z",
                "archive",
                None,
                "reclaim_archive",
                200,
                1,
                vec![],
            ),
            entry(
                "2026-01-04T00:00:00Z",
                "trash",
                None,
                "rule:rule-1",
                30,
                3,
                vec![],
            ),
            entry(
                "2026-01-05T00:00:00Z",
                "trash",
                None,
                "apps_leftovers",
                20,
                1,
                vec![],
            ),
            entry(
                "2026-01-06T00:00:00Z",
                "permanent",
                None,
                "01a18786-3977-76d0-9dec-e5c046e6889c",
                10,
                1,
                vec![],
            ),
            entry(
                "2026-01-07T00:00:00Z",
                "zero_loss_dedup",
                None,
                "s2",
                70,
                1,
                vec![],
            ),
        ];
        let receipts = analyze(&entries, 10, 0);
        let row = |key: &str| {
            receipts
                .categories
                .iter()
                .find(|row| row.category == key)
                .unwrap_or_else(|| panic!("missing category {key}"))
        };
        assert_eq!(row("caches").bytes, 100);
        assert_eq!(row("caches").cleaned, 1);
        assert_eq!(row("caches").trashed_bytes, 100);
        assert_eq!(row("caches").freed_bytes, 0);
        assert_eq!(row("logs").bytes, 50);
        assert_eq!(row("app_uninstall").bytes, 400);
        assert_eq!(row("app_uninstall").freed_bytes, 400);
        assert_eq!(row("app_uninstall").cleaned, 1);
        assert_eq!(row("reclaim_archive").bytes, 200);
        assert_eq!(row("reclaim_archive").freed_bytes, 200);
        assert_eq!(row("hygiene_rules").bytes, 30);
        assert_eq!(row("hygiene_rules").cleaned, 3);
        assert_eq!(row("app_leftovers").bytes, 20);
        assert_eq!(row("other").bytes, 10);
        assert_eq!(row("duplicates").bytes, 70);
        assert_eq!(receipts.categories[0].category, "app_uninstall");
        assert_eq!(receipts.categories.len(), 8);
    }

    #[test]
    fn finds_repeated_paths_with_median_interval() {
        let entries = vec![
            entry(
                "2026-01-01T00:00:00Z",
                "trash",
                None,
                "s1",
                100,
                1,
                vec![item("/cache/a", Some("caches"), 100)],
            ),
            entry(
                "2026-01-05T00:00:00Z",
                "trash",
                None,
                "s2",
                200,
                1,
                vec![item("/cache/a", Some("caches"), 200)],
            ),
            entry(
                "2026-01-11T00:00:00Z",
                "trash",
                None,
                "s3",
                300,
                1,
                vec![item("/cache/a", Some("caches"), 300)],
            ),
            entry(
                "2026-01-02T00:00:00Z",
                "permanent",
                None,
                "s4",
                50,
                1,
                vec![item("/cache/b", Some("caches"), 50)],
            ),
            entry(
                "2026-01-03T00:00:00Z",
                "permanent",
                None,
                "s5",
                50,
                1,
                vec![item("/cache/b", Some("caches"), 50)],
            ),
        ];
        let receipts = analyze(&entries, 10, 0);
        assert_eq!(receipts.refill_count, 2);
        assert_eq!(receipts.refill_bytes, 550);
        let first = &receipts.refills[0];
        assert_eq!(first.path, "/cache/a");
        assert_eq!(first.cleaned, 3);
        assert_eq!(first.total_bytes, 600);
        assert_eq!(first.repeat_bytes, 500);
        assert!((first.interval_days - 5.0).abs() < 1e-9);
        assert_eq!(first.first_at, "2026-01-01T00:00:00Z");
        assert_eq!(first.last_at, "2026-01-11T00:00:00Z");
        assert_eq!(receipts.refills[1].path, "/cache/b");
        assert_eq!(receipts.refills[1].repeat_bytes, 50);

        let filtered = analyze(&entries, 10, 100);
        assert_eq!(filtered.refill_count, 1);
        assert_eq!(filtered.refill_bytes, 500);
        assert_eq!(filtered.refills.len(), 1);

        let capped = analyze(&entries, 1, 0);
        assert_eq!(capped.refill_count, 2);
        assert_eq!(capped.refill_bytes, 550);
        assert_eq!(capped.refills.len(), 1);
    }

    #[test]
    fn sums_duplicate_paths_within_one_entry_once() {
        let entries = vec![
            entry(
                "2026-01-01T00:00:00Z",
                "trash",
                None,
                "s1",
                300,
                2,
                vec![
                    item("/cache/a", Some("caches"), 100),
                    item("/cache/a", Some("caches"), 200),
                ],
            ),
            entry(
                "2026-01-02T00:00:00Z",
                "trash",
                None,
                "s2",
                50,
                1,
                vec![item("/cache/a", Some("caches"), 50)],
            ),
        ];
        let receipts = analyze(&entries, 10, 0);
        assert_eq!(receipts.refill_count, 1);
        let candidate = &receipts.refills[0];
        assert_eq!(candidate.cleaned, 2);
        assert_eq!(candidate.total_bytes, 350);
        assert_eq!(candidate.repeat_bytes, 50);
    }

    #[test]
    fn ignores_untimestamped_entries_for_refills_but_counts_them() {
        let entries = vec![
            entry(
                "not a time",
                "trash",
                None,
                "s1",
                100,
                1,
                vec![item("/cache/a", Some("caches"), 100)],
            ),
            entry(
                "2026-01-01T00:00:00Z",
                "trash",
                None,
                "s2",
                100,
                1,
                vec![item("/cache/a", Some("caches"), 100)],
            ),
            entry(
                "2026-01-02T00:00:00Z",
                "trash",
                None,
                "s3",
                100,
                1,
                vec![item("/cache/a", Some("caches"), 100)],
            ),
        ];
        let receipts = analyze(&entries, 10, 0);
        assert_eq!(receipts.entry_count, 3);
        assert_eq!(receipts.refills.len(), 1);
        assert_eq!(receipts.refills[0].cleaned, 2);
        assert_eq!(receipts.refills[0].interval_days, 1.0);
    }

    #[test]
    fn empty_journal_has_empty_receipts() {
        let receipts = analyze(&[], 10, 1_048_576);
        assert_eq!(receipts.entry_count, 0);
        assert!(receipts.categories.is_empty());
        assert!(receipts.refills.is_empty());
        assert_eq!(receipts.confirmed_freed_bytes, 0);
        assert!(receipts.first_at.is_none());
    }
}
