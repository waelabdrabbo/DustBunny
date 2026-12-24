//! The chart filter (`*.log >100mb <30d -*.tmp`) evaluated over a whole
//! subtree, for the flat match lists of the table and columns views.
//!
//! A clause matches the same way the chart applies it to a laid-out node: a
//! glob with `*` or `?` matches the whole name and plain text matches anywhere
//! in it (both ignoring case), sizes compare in the chosen metric, and ages
//! compare against the modification time. A negated glob that names a folder
//! drops everything inside it.

use crate::platform::EntryKind;
use crate::search::SearchHit;
use crate::tree::{NodeId, Tree};
use globset::{GlobBuilder, GlobMatcher};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum CompareOp {
    #[serde(rename = ">")]
    Greater,
    #[serde(rename = ">=")]
    GreaterOrEqual,
    #[serde(rename = "<")]
    Less,
    #[serde(rename = "<=")]
    LessOrEqual,
}

impl CompareOp {
    fn holds(self, actual: u64, target: u64) -> bool {
        match self {
            CompareOp::Greater => actual > target,
            CompareOp::GreaterOrEqual => actual >= target,
            CompareOp::Less => actual < target,
            CompareOp::LessOrEqual => actual <= target,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FilterClause {
    Glob {
        negated: bool,
        pattern: String,
    },
    Size {
        negated: bool,
        op: CompareOp,
        bytes: u64,
    },
    Age {
        negated: bool,
        op: CompareOp,
        seconds: u64,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FilterMetric {
    Allocated,
    Logical,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FilterResponse {
    pub hits: Vec<SearchHit>,
    pub total_matched: usize,
    pub truncated: bool,
}

enum NameMatcher {
    Glob(GlobMatcher),
    Contains(String),
}

impl NameMatcher {
    fn new(pattern: &str) -> Option<Self> {
        if pattern.contains('*') || pattern.contains('?') {
            GlobBuilder::new(pattern)
                .case_insensitive(true)
                .literal_separator(false)
                .backslash_escape(false)
                .build()
                .ok()
                .map(|glob| NameMatcher::Glob(glob.compile_matcher()))
        } else {
            Some(NameMatcher::Contains(pattern.to_lowercase()))
        }
    }

    fn is_match(&self, name: &str, lower: &str) -> bool {
        match self {
            NameMatcher::Glob(glob) => glob.is_match(name),
            NameMatcher::Contains(needle) => lower.contains(needle.as_str()),
        }
    }
}

enum Compiled {
    Name {
        negated: bool,
        matcher: NameMatcher,
    },
    Size {
        negated: bool,
        op: CompareOp,
        bytes: u64,
    },
    Age {
        negated: bool,
        op: CompareOp,
        seconds: u64,
    },
}

fn compile(clauses: &[FilterClause]) -> Vec<Compiled> {
    clauses
        .iter()
        .filter_map(|clause| match clause {
            FilterClause::Glob { negated, pattern } => {
                NameMatcher::new(pattern).map(|matcher| Compiled::Name {
                    negated: *negated,
                    matcher,
                })
            }
            FilterClause::Size { negated, op, bytes } => Some(Compiled::Size {
                negated: *negated,
                op: *op,
                bytes: *bytes,
            }),
            FilterClause::Age {
                negated,
                op,
                seconds,
            } => Some(Compiled::Age {
                negated: *negated,
                op: *op,
                seconds: *seconds,
            }),
        })
        .collect()
}

/// Clauses made ready to test many entries.
pub struct Matcher(Vec<Compiled>);

impl Matcher {
    pub fn new(clauses: &[FilterClause]) -> Self {
        Self(compile(clauses))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn names_folders(&self) -> bool {
        self.0
            .iter()
            .any(|clause| matches!(clause, Compiled::Name { negated: false, .. }))
    }

    /// Whether an entry passes every clause on its own name, size and age.
    pub fn matches(&self, name: &str, bytes: u64, mtime: i64, now_secs: i64) -> bool {
        let lower = name.to_lowercase();
        self.0.iter().all(|clause| match clause {
            Compiled::Name { negated, matcher } => matcher.is_match(name, &lower) != *negated,
            Compiled::Size {
                negated,
                op,
                bytes: target,
            } => op.holds(bytes, *target) != *negated,
            Compiled::Age {
                negated,
                op,
                seconds,
            } => {
                let matched =
                    mtime > 0 && op.holds(now_secs.saturating_sub(mtime).max(0) as u64, *seconds);
                matched != *negated
            }
        })
    }

    /// Whether a negated name rules out a folder with everything in it.
    pub fn excludes(&self, folder: &str) -> bool {
        self.0.iter().any(|clause| match clause {
            Compiled::Name {
                negated: true,
                matcher,
            } => matcher.is_match(folder, &folder.to_lowercase()),
            _ => false,
        })
    }
}

/// The direct children of `focus` that pass every clause on their own name,
/// size, or age. This is the folder listing's filter, so it stays a single
/// level; a folder that only holds matches is not listed.
pub fn matched_children(
    tree: &Tree,
    focus: NodeId,
    clauses: &[FilterClause],
    metric: FilterMetric,
    now_secs: i64,
) -> Vec<NodeId> {
    let matcher = Matcher::new(clauses);
    if matcher.is_empty() || focus as usize >= tree.nodes.len() || tree.nodes[focus as usize].dead {
        return Vec::new();
    }
    let bytes_of = |id: NodeId| {
        let node = &tree.nodes[id as usize];
        match metric {
            FilterMetric::Allocated => node.allocated,
            FilterMetric::Logical => node.size,
        }
    };
    tree.children(focus)
        .iter()
        .copied()
        .filter(|&id| {
            let node = &tree.nodes[id as usize];
            if node.dead {
                return false;
            }
            matcher.matches(&tree.name(id), bytes_of(id), node.mtime, now_secs)
        })
        .collect()
}

/// Every entry under `focus` (not `focus` itself) that passes all clauses,
/// largest first in `metric`. Files always count; a folder counts only when a
/// positive name clause picked it, so a size or age alone lists files rather
/// than every folder above them.
pub fn filter_subtree(
    tree: &Tree,
    focus: NodeId,
    clauses: &[FilterClause],
    metric: FilterMetric,
    now_secs: i64,
    limit: usize,
    posix_paths: bool,
) -> FilterResponse {
    let matcher = Matcher::new(clauses);
    let names_folders = matcher.names_folders();
    let bytes_of = |id: NodeId| {
        let node = &tree.nodes[id as usize];
        match metric {
            FilterMetric::Allocated => node.allocated,
            FilterMetric::Logical => node.size,
        }
    };

    let mut ranked: BinaryHeap<Reverse<(u64, Reverse<NodeId>)>> =
        BinaryHeap::with_capacity(limit.saturating_add(1));
    let mut total_matched = 0usize;
    let valid_focus = (focus as usize) < tree.nodes.len() && !tree.nodes[focus as usize].dead;
    let mut stack: Vec<NodeId> = if valid_focus {
        tree.children(focus).to_vec()
    } else {
        Vec::new()
    };

    while let Some(id) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead {
            continue;
        }
        let name = tree.name(id);
        let is_dir = node.kind == EntryKind::Directory;
        if is_dir && matcher.excludes(&name) {
            continue;
        }
        if is_dir {
            stack.extend_from_slice(tree.children(id));
        }
        if is_dir && !names_folders {
            continue;
        }
        let bytes = bytes_of(id);
        if !matcher.matches(&name, bytes, node.mtime, now_secs) {
            continue;
        }
        total_matched += 1;
        if limit == 0 {
            continue;
        }
        let candidate = Reverse((bytes, Reverse(id)));
        if ranked.len() < limit {
            ranked.push(candidate);
        } else if let Some(worst) = ranked.peek()
            && candidate < *worst
        {
            ranked.pop();
            ranked.push(candidate);
        }
    }

    let mut ids: Vec<(u64, NodeId)> = ranked
        .into_iter()
        .map(|Reverse((bytes, Reverse(id)))| (bytes, id))
        .collect();
    ids.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let hits = ids
        .into_iter()
        .map(|(_, id)| {
            let node = &tree.nodes[id as usize];
            SearchHit {
                node_id: id,
                parent_id: node.parent,
                name: tree.name(id),
                path: tree.display_path_for(id, posix_paths),
                kind: match node.kind {
                    EntryKind::Directory => "dir",
                    EntryKind::File => "file",
                    EntryKind::Symlink => "symlink",
                    EntryKind::Other => "other",
                }
                .to_owned(),
                size: node.size,
                allocated: node.allocated,
                mtime: node.mtime,
                is_dir: node.kind == EntryKind::Directory,
                score: 0,
            }
        })
        .collect::<Vec<_>>();
    FilterResponse {
        truncated: total_matched > hits.len(),
        hits,
        total_matched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NewEntry;
    use std::path::Path;

    const NOW: i64 = 1_700_000_000;
    const DAY: i64 = 86_400;

    fn entry(name: &str, kind: EntryKind, size: u64, mtime: i64) -> NewEntry {
        NewEntry {
            name: name.as_bytes().to_vec(),
            kind,
            flags: 0,
            size,
            allocated: size,
            mtime,
        }
    }

    /// root/{big.log, small.log, logs/{deep.log, cache.tmp}, node_modules/{pkg.log}}
    fn sample() -> (Tree, NodeId) {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/root"), 0, 0, NOW);
        tree.insert_entry(
            root,
            entry("big.log", EntryKind::File, 200 << 20, NOW - DAY),
        );
        tree.insert_entry(
            root,
            entry("small.log", EntryKind::File, 10, NOW - 90 * DAY),
        );
        let logs = tree
            .insert_entry(root, entry("logs", EntryKind::Directory, 0, NOW))
            .unwrap();
        tree.insert_entry(logs, entry("deep.log", EntryKind::File, 5 << 20, NOW - DAY));
        tree.insert_entry(logs, entry("cache.tmp", EntryKind::File, 300 << 20, NOW));
        let modules = tree
            .insert_entry(root, entry("node_modules", EntryKind::Directory, 0, NOW))
            .unwrap();
        tree.insert_entry(modules, entry("pkg.log", EntryKind::File, 1 << 20, NOW));
        (tree, root)
    }

    fn names(response: &FilterResponse) -> Vec<String> {
        response.hits.iter().map(|hit| hit.name.clone()).collect()
    }

    fn glob(pattern: &str, negated: bool) -> FilterClause {
        FilterClause::Glob {
            negated,
            pattern: pattern.to_owned(),
        }
    }

    fn run(tree: &Tree, root: NodeId, clauses: &[FilterClause], limit: usize) -> FilterResponse {
        filter_subtree(
            tree,
            root,
            clauses,
            FilterMetric::Allocated,
            NOW,
            limit,
            true,
        )
    }

    #[test]
    fn finds_matches_at_any_depth_largest_first() {
        let (tree, root) = sample();
        let response = run(&tree, root, &[glob("*.log", false)], 50);
        assert_eq!(
            names(&response),
            ["big.log", "deep.log", "pkg.log", "small.log"]
        );
        assert_eq!(response.total_matched, 4);
        assert!(!response.truncated);
        assert_eq!(response.hits[1].path, "/tmp/root/logs/deep.log");
    }

    #[test]
    fn a_negated_folder_glob_drops_its_subtree() {
        let (tree, root) = sample();
        let response = run(
            &tree,
            root,
            &[glob("*.log", false), glob("node_modules", true)],
            50,
        );
        assert_eq!(names(&response), ["big.log", "deep.log", "small.log"]);
    }

    #[test]
    fn size_and_age_list_files_not_their_folders() {
        let (tree, root) = sample();
        let response = run(
            &tree,
            root,
            &[
                FilterClause::Size {
                    negated: false,
                    op: CompareOp::Greater,
                    bytes: 4 << 20,
                },
                FilterClause::Age {
                    negated: false,
                    op: CompareOp::Less,
                    seconds: 30 * DAY as u64,
                },
                glob("*.tmp", true),
            ],
            50,
        );
        assert_eq!(names(&response), ["big.log", "deep.log"]);
    }

    #[test]
    fn plain_text_matches_folders_by_name_ignoring_case() {
        let (tree, root) = sample();
        let response = run(&tree, root, &[glob("LOGS", false)], 50);
        assert_eq!(names(&response), ["logs"]);
    }

    #[test]
    fn matched_children_filters_one_level() {
        let (tree, root) = sample();
        let names_of = |ids: Vec<NodeId>| {
            let mut names: Vec<String> = ids.iter().map(|id| tree.name(*id).to_owned()).collect();
            names.sort();
            names
        };

        let log = glob("*.log", false);
        assert_eq!(
            names_of(matched_children(
                &tree,
                root,
                &[log],
                FilterMetric::Allocated,
                NOW
            )),
            ["big.log", "small.log"]
        );

        let size = FilterClause::Size {
            negated: false,
            op: CompareOp::Greater,
            bytes: 100 << 20,
        };
        assert_eq!(
            names_of(matched_children(
                &tree,
                root,
                &[size],
                FilterMetric::Allocated,
                NOW
            )),
            ["big.log", "logs"]
        );

        let recent = FilterClause::Age {
            negated: false,
            op: CompareOp::Less,
            seconds: 30 * DAY as u64,
        };
        assert_eq!(
            names_of(matched_children(
                &tree,
                root,
                &[recent],
                FilterMetric::Allocated,
                NOW
            )),
            ["big.log", "logs", "node_modules"]
        );

        assert!(matched_children(&tree, root, &[], FilterMetric::Allocated, NOW).is_empty());
    }

    #[test]
    fn keeps_the_largest_within_the_limit_and_counts_the_rest() {
        let (tree, root) = sample();
        let response = run(&tree, root, &[glob("*.log", false)], 2);
        assert_eq!(names(&response), ["big.log", "deep.log"]);
        assert_eq!(response.total_matched, 4);
        assert!(response.truncated);
    }
}
