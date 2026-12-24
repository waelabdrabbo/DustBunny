//! The filter typed above the lists and applied to the chart.

use crate::charts::Metric;
use crate::services::scan::LayoutNode;
use dustbunny_core::filter::{CompareOp, FilterClause, Matcher};
use std::time::Duration;

/// How long typing pauses before a filter walks the folder again.
pub const SETTLE: Duration = Duration::from_millis(180);

const KIB: f64 = 1024.;
const DAY: f64 = 86_400.;

fn age_seconds(unit: &str) -> Option<f64> {
    Some(match unit {
        "m" | "min" => 60.,
        "h" | "hr" => 3600.,
        "d" => DAY,
        "w" => DAY * 7.,
        "mo" => DAY * 30.,
        "y" => DAY * 365.,
        _ => return None,
    })
}

fn size_bytes(unit: &str) -> Option<f64> {
    Some(match unit {
        "" | "b" => 1.,
        "k" | "kb" | "kib" => KIB,
        "m" | "mb" | "mib" => KIB.powi(2),
        "g" | "gb" | "gib" => KIB.powi(3),
        "t" | "tb" | "tib" => KIB.powi(4),
        _ => return None,
    })
}

fn compared(token: &str) -> Option<(CompareOp, f64, String)> {
    let (op, rest) = [
        (">=", CompareOp::GreaterOrEqual),
        ("<=", CompareOp::LessOrEqual),
        (">", CompareOp::Greater),
        ("<", CompareOp::Less),
    ]
    .into_iter()
    .find_map(|(sign, op)| Some((op, token.strip_prefix(sign)?)))?;
    let digits = rest
        .find(|it: char| !it.is_ascii_digit() && it != '.')
        .unwrap_or(rest.len());
    let (amount, unit) = rest.split_at(digits);
    if !amount.starts_with(|it: char| it.is_ascii_digit()) || amount.ends_with('.') {
        return None;
    }
    Some((op, amount.parse().ok()?, unit.to_ascii_lowercase()))
}

/// `*.log >100mb <30d !old*`: names, sizes and ages, each negated by `!` or
/// `-`. An `m` after a number reads as minutes, as it does in the web client.
pub fn parse(expression: &str) -> Vec<FilterClause> {
    expression
        .split_whitespace()
        .map(|token| {
            let bare = token
                .strip_prefix(['!', '-'])
                .filter(|rest| !rest.is_empty());
            let (negated, token) = (bare.is_some(), bare.unwrap_or(token));
            if let Some((op, amount, unit)) = compared(token) {
                if let Some(scale) = age_seconds(&unit) {
                    let seconds = (amount * scale).round() as u64;
                    return FilterClause::Age {
                        negated,
                        op,
                        seconds,
                    };
                }
                if let Some(scale) = size_bytes(&unit) {
                    let bytes = (amount * scale).round() as u64;
                    return FilterClause::Size { negated, op, bytes };
                }
            }
            FilterClause::Glob {
                negated,
                pattern: token.to_owned(),
            }
        })
        .collect()
}

/// The laid-out tree with only what matches, its folders summed again, and
/// how many entries matched.
pub fn filter_tree(
    root: &LayoutNode,
    clauses: &[FilterClause],
    metric: Metric,
    now: i64,
) -> (LayoutNode, u64) {
    let matcher = Matcher::new(clauses);
    let mut matched = 0;
    if root.children.is_empty() {
        return (root.clone(), 0);
    }
    let kept = kept_children(root, &matcher, metric, now, &mut matched);
    (summed(root, kept), matched)
}

fn bare(node: &LayoutNode) -> LayoutNode {
    LayoutNode {
        name: node.name.clone(),
        ext_group: node.ext_group.clone(),
        children: Vec::new(),
        ..*node
    }
}

pub fn summed(node: &LayoutNode, children: Vec<LayoutNode>) -> LayoutNode {
    let mut out = LayoutNode {
        size: 0,
        allocated: 0,
        file_count: 0,
        dir_count: 0,
        ..bare(node)
    };
    for child in &children {
        out.size += child.size;
        out.allocated += child.allocated;
        if child.is_dir {
            out.file_count += child.file_count;
            out.dir_count += child.dir_count + 1;
        } else {
            out.file_count += child.other_count.max(1);
        }
    }
    out.children = children;
    out
}

fn kept_children(
    node: &LayoutNode,
    matcher: &Matcher,
    metric: Metric,
    now: i64,
    matched: &mut u64,
) -> Vec<LayoutNode> {
    let mut kept = Vec::new();
    for child in &node.children {
        if child.is_other || (child.is_dir && matcher.excludes(&child.name)) {
            continue;
        }
        if child.is_dir && !child.children.is_empty() {
            let below = kept_children(child, matcher, metric, now, matched);
            if !below.is_empty() {
                kept.push(summed(child, below));
                continue;
            }
        }
        if matcher.matches(&child.name, metric.of(child), child.mtime, now) {
            *matched += 1;
            kept.push(bare(child));
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::fixture::node;

    const NOW: i64 = 1_750_000_000;
    const MB: u64 = 1024 * 1024;

    fn file(id: u32, name: &str, bytes: u64, days: i64) -> LayoutNode {
        LayoutNode {
            name: name.into(),
            is_dir: false,
            mtime: NOW - days * 86_400,
            ..node(id, bytes, Vec::new())
        }
    }

    fn dir(id: u32, name: &str, children: Vec<LayoutNode>) -> LayoutNode {
        let bytes = children.iter().map(|child| child.size).sum();
        LayoutNode {
            name: name.into(),
            ..node(id, bytes, children)
        }
    }

    fn sample() -> LayoutNode {
        let logs = vec![
            file(3, "app.log", 150 * MB, 2),
            file(4, "old.log", 100 * MB, 90),
        ];
        dir(
            1,
            "root",
            vec![
                dir(2, "logs", logs),
                dir(5, "node_modules", vec![file(6, "bundle.js", 120 * MB, 10)]),
                file(7, "scratch.tmp", 30 * MB, 1),
            ],
        )
    }

    fn names(expression: &str) -> (Vec<String>, u64, u64) {
        let (root, matched) = filter_tree(&sample(), &parse(expression), Metric::Allocated, NOW);
        let names = root.children.iter().map(|child| child.name.clone());
        (names.collect(), root.allocated, matched)
    }

    #[test]
    fn names_sizes_ages_and_negations_parse() {
        let clauses = parse("*.log >=1.5gb <30d !old* >10m >5 >x -");
        let glob = |negated, pattern: &str| FilterClause::Glob {
            negated,
            pattern: pattern.into(),
        };
        assert_eq!(
            format!("{clauses:?}"),
            format!(
                "{:?}",
                [
                    glob(false, "*.log"),
                    FilterClause::Size {
                        negated: false,
                        op: CompareOp::GreaterOrEqual,
                        bytes: 1536 * MB,
                    },
                    FilterClause::Age {
                        negated: false,
                        op: CompareOp::Less,
                        seconds: 30 * 86_400,
                    },
                    glob(true, "old*"),
                    FilterClause::Age {
                        negated: false,
                        op: CompareOp::Greater,
                        seconds: 600,
                    },
                    FilterClause::Size {
                        negated: false,
                        op: CompareOp::Greater,
                        bytes: 5,
                    },
                    glob(false, ">x"),
                    glob(false, "-"),
                ]
            )
        );
    }

    #[test]
    fn a_filtered_tree_keeps_matches_and_sums_their_folders() {
        assert_eq!(
            names("*.log >100mb <30d"),
            (vec!["logs".to_owned()], 150 * MB, 1)
        );
        let (kept, bytes, matched) = names("!node_modules");
        assert_eq!(kept, ["logs", "scratch.tmp"]);
        assert_eq!((bytes, matched), (280 * MB, 3));
        assert_eq!(names("nothing"), (vec![], 0, 0));
    }
}
