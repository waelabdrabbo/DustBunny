//! Chart nodes the scan holds no entry for: remainders opened as a chart of
//! their own, filtered rows, and hidden space.

use super::filter::summed;
use crate::charts::{Metric, SYNTHETIC};
use crate::i18n::{t, t_with};
use crate::services::scan::{LayoutNode, NodeRow};
use dustbunny_core::coverage::{HiddenKind, HiddenSpace};
use dustbunny_core::filetypes::ExtensionStat;
use dustbunny_core::tree::NodeId;
use gpui::App;
use std::collections::HashSet;

pub const HIDDEN: NodeId = SYNTHETIC;
const HIDDEN_ROW: NodeId = SYNTHETIC + 1;
/// The filtered chart's remainder.
pub const FILTER_MORE: NodeId = SYNTHETIC + 0x1000;
const GROUP: NodeId = SYNTHETIC + 0x10_0000;
const GROUP_MORE: NodeId = SYNTHETIC + 0x800_0000;
/// Where the services number the extension groups of a layout.
const EXTENSION: NodeId = 0x7000_0000;

const ROWS: std::ops::RangeInclusive<usize> = 4..=48;

/// A remainder opened as its own chart, by its place in the folder's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub offset: usize,
    pub count: u32,
    pub allocated: u64,
    pub size: u64,
}

/// How many rows a list of this height holds without scrolling.
pub fn fit_rows(height: f32, row: f32, gap: f32, reserved: usize) -> Option<usize> {
    if height <= 0. {
        return None;
    }
    let rows = ((height + gap) / (row + gap)).floor() as usize;
    Some(
        rows.saturating_sub(reserved)
            .clamp(*ROWS.start(), *ROWS.end()),
    )
}

/// The entries one remainder page lists, leaving a slot for the next one.
pub fn page_limit(count: u32, slots: usize) -> usize {
    let slots = slots.max(2);
    if count as usize > slots {
        slots - 1
    } else {
        slots
    }
}

pub fn row_node(row: &NodeRow) -> LayoutNode {
    LayoutNode {
        id: row.id,
        name: row.name.clone(),
        kind: row.kind,
        size: row.size,
        allocated: row.allocated,
        mtime: row.mtime,
        file_count: row.file_count,
        dir_count: 0,
        flags: row.flags,
        is_dir: row.is_dir,
        is_other: false,
        other_count: 0,
        ext_group: None,
        children: Vec::new(),
    }
}

pub fn node_row(node: &LayoutNode) -> NodeRow {
    NodeRow {
        id: node.id,
        name: node.name.clone(),
        path: String::new(),
        kind: node.kind,
        size: node.size,
        allocated: node.allocated,
        mtime: node.mtime,
        file_count: node.file_count,
        flags: node.flags,
        is_dir: node.is_dir,
    }
}

fn made(id: NodeId, name: String, size: u64, allocated: u64) -> LayoutNode {
    LayoutNode {
        id,
        name,
        kind: "other",
        size,
        allocated,
        mtime: 0,
        file_count: 0,
        dir_count: 0,
        flags: 0,
        is_dir: false,
        is_other: false,
        other_count: 0,
        ext_group: None,
        children: Vec::new(),
    }
}

fn remainder(id: NodeId, count: u32, size: u64, allocated: u64) -> LayoutNode {
    LayoutNode {
        file_count: count,
        is_other: true,
        other_count: count,
        ..made(id, String::new(), size, allocated)
    }
}

pub fn extension_nodes(entries: &[ExtensionStat], offset: usize, unnamed: &str) -> Vec<LayoutNode> {
    let nodes = entries.iter().enumerate().map(|(index, entry)| LayoutNode {
        kind: "dir",
        file_count: entry.files as u32,
        is_dir: true,
        ext_group: Some(entry.ext.clone()),
        ..made(
            EXTENSION + (offset + index) as NodeId,
            if entry.ext.is_empty() {
                unnamed.to_owned()
            } else {
                format!(".{}", entry.ext)
            },
            entry.logical,
            entry.allocated,
        )
    });
    nodes.collect()
}

/// One page of a remainder, closed by what still does not fit. `total` counts
/// the folder's whole list, or is zero while it is not known.
pub fn group_node(
    frame: Frame,
    mut shown: Vec<LayoutNode>,
    total: usize,
    label: String,
    metric: Metric,
) -> LayoutNode {
    let allocated: u64 = shown.iter().map(|node| node.allocated).sum();
    let size: u64 = shown.iter().map(|node| node.size).sum();
    let left = if total > 0 {
        total.saturating_sub(frame.offset + shown.len())
    } else {
        (frame.count as usize).saturating_sub(shown.len())
    };
    let next = remainder(
        GROUP_MORE + (frame.offset + shown.len()) as NodeId,
        left as u32,
        frame.size.saturating_sub(size),
        frame.allocated.saturating_sub(allocated),
    );
    if left > 0 && metric.of(&next) > 0 {
        shown.push(next);
    }
    LayoutNode {
        kind: "dir",
        file_count: frame.count,
        is_dir: true,
        children: shown,
        ..made(
            GROUP + frame.offset as NodeId,
            label,
            frame.size.max(size),
            frame.allocated.max(allocated),
        )
    }
}

/// What a filtered list folds away below its last shown row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folded {
    pub count: u32,
    pub bytes: u64,
}

/// The filtered chart: its kept children, the matching rows the layout never
/// listed, and one remainder in place of the rows past `shown`.
pub fn filtered_rows(
    base: &LayoutNode,
    rows: &[NodeRow],
    shown: usize,
    folded: Option<Folded>,
) -> Option<LayoutNode> {
    let known: HashSet<_> = base.children.iter().map(|child| child.id).collect();
    let extra: Vec<_> = rows.iter().filter(|row| !known.contains(&row.id)).collect();
    if folded.is_none() && extra.is_empty() {
        return None;
    }
    let hidden: HashSet<_> = match folded {
        Some(_) => rows.iter().skip(shown).map(|row| row.id).collect(),
        None => HashSet::new(),
    };
    let mut children: Vec<_> = base
        .children
        .iter()
        .cloned()
        .chain(extra.into_iter().map(row_node))
        .filter(|child| !hidden.contains(&child.id))
        .collect();
    if let Some(folded) = folded {
        let Folded { count, bytes } = folded;
        children.push(remainder(FILTER_MORE, count, bytes, bytes));
    }
    Some(summed(base, children))
}

pub fn hidden_label(space: &HiddenSpace, cx: &App) -> gpui::SharedString {
    match space.kind {
        HiddenKind::SystemVolume => {
            t_with(cx, "coverage.hiddenSystemVolume", &[("name", &space.name)])
        }
        HiddenKind::LocalSnapshots => t(cx, "coverage.hiddenLocalSnapshots"),
        HiddenKind::Purgeable => t(cx, "coverage.hiddenPurgeable"),
        HiddenKind::SystemReserve => t(cx, "coverage.hiddenSystemReserve"),
        HiddenKind::Unreadable => t(cx, "coverage.hiddenUnreadable"),
    }
}

/// Used space no scanned file accounts for, as a folder of its causes.
pub fn hidden_node(hidden: &[HiddenSpace], cx: &App) -> Option<LayoutNode> {
    let children: Vec<_> = hidden
        .iter()
        .filter(|space| space.bytes > 0)
        .enumerate()
        .map(|(index, space)| {
            let label = hidden_label(space, cx).to_string();
            made(
                HIDDEN_ROW + index as NodeId,
                label,
                space.bytes,
                space.bytes,
            )
        })
        .collect();
    let total: u64 = children.iter().map(|child| child.allocated).sum();
    let title = t(cx, "coverage.hiddenTitle").to_string();
    (total > 0).then(|| LayoutNode {
        is_dir: true,
        children,
        ..made(HIDDEN, title, total, total)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::fixture::node;

    fn row(id: NodeId, bytes: u64) -> NodeRow {
        node_row(&node(id, bytes, Vec::new()))
    }

    #[test]
    fn rows_fit_the_list_and_a_page_leaves_a_slot_for_the_next() {
        assert_eq!(fit_rows(0., 46., 2., 0), None);
        assert_eq!(fit_rows(478., 46., 2., 0), Some(10));
        assert_eq!(fit_rows(478., 46., 2., 1), Some(9));
        assert_eq!(fit_rows(60., 46., 2., 0), Some(4));
        assert_eq!(page_limit(40, 12), 11);
        assert_eq!(page_limit(12, 12), 12);
    }

    #[test]
    fn a_group_keeps_every_byte_and_entry() {
        let frame = Frame {
            offset: 12,
            count: 30,
            allocated: 1000,
            size: 900,
        };
        let rows = [row(1, 300), row(2, 200)].map(|row| row_node(&row));
        let group = group_node(frame, rows.into(), 42, "30 more".into(), Metric::Allocated);
        let more = group.children.last().unwrap();
        assert_eq!(
            (more.other_count, more.allocated, more.size),
            (28, 500, 400)
        );
        assert_eq!((group.allocated, group.size), (1000, 900));
        let all = group_node(
            Frame { count: 1, ..frame },
            vec![row_node(&row(1, 1000))],
            13,
            String::new(),
            Metric::Allocated,
        );
        assert_eq!(all.children.len(), 1);
    }

    #[test]
    fn filtered_rows_join_the_chart_and_fold_into_one_slice() {
        let base = node(9, 500, vec![node(1, 300, vec![]), node(2, 200, vec![])]);
        assert!(filtered_rows(&base, &[row(1, 300)], 9, None).is_none());
        let rows = [row(1, 300), row(2, 200), row(3, 100)];
        let folded = Folded {
            count: 7,
            bytes: 350,
        };
        let chart = filtered_rows(&base, &rows, 1, Some(folded)).unwrap();
        let ids: Vec<_> = chart.children.iter().map(|child| child.id).collect();
        assert_eq!(ids, [1, FILTER_MORE]);
        assert_eq!(chart.allocated, 650);
    }
}
