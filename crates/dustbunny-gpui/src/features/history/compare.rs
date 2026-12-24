//! What changed between two recorded runs of one place.

use crate::components::{
    DisclosureChevron, EmptyState, Illustration, JustifyDir as _, SectionHeading, Segment,
    SegmentedControl, Stat, StatLayout, TextButton, control, icon, stat_list,
};
use crate::format::{bytes, count, ltr, percent, short_name, signed};
use crate::i18n::{t, t_count, t_with};
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, Tokens, tokens};
use dustbunny_core::catalog::{CatalogChange, TypeChange};
use dustbunny_core::diff::HistoryComparison;
use gpui::{
    AnyElement, App, Context, Div, FontWeight, Hsla, IntoElement, Render, Role, SharedString,
    Stateful, Window, div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Rows a list opens with; a run records far more than a pane can show.
const VISIBLE_ROWS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Files,
    Folders,
    Types,
}

/// Growth reads as a warning, room won back as good news.
pub fn change_ink(change: i64, colors: &Tokens) -> Option<Hsla> {
    match change {
        0 => None,
        1.. => Some(colors.negative),
        _ => Some(colors.positive),
    }
}

pub struct CompareDetail {
    data: Rc<HistoryComparison>,
    tab: Option<Tab>,
    tree: bool,
    expanded: bool,
    folded: HashSet<String>,
    roots: Vec<DiffNode>,
}

impl CompareDetail {
    pub fn new(data: HistoryComparison) -> Self {
        Self {
            roots: diff_tree(&data.folder_changes, &data.file_changes),
            data: Rc::new(data),
            tab: None,
            tree: false,
            expanded: false,
            folded: HashSet::new(),
        }
    }

    fn figures(&self, cx: &App) -> Div {
        let data = &self.data;
        let colors = tokens(cx);
        let figure = |label: &str, change: i64, value: String, from: String, to: String| Stat {
            label: t(cx, label),
            value: value.into(),
            muted: change == 0,
            ink: change_ink(change, colors),
            caption: Some(ltr(format_args!("{from} → {to}")).into()),
        };
        let (base, target) = (&data.base_totals, &data.target_totals);
        let (covered, now) = (&data.base_coverage, &data.target_coverage);
        let points = now.scope_completeness - covered.scope_completeness;
        // Per mille, so a change too small to print counts as none.
        let covered_change = (points * 1_000.).round() as i64;
        let issues = now.issue_count as i64 - covered.issue_count as i64;
        let items = [
            figure(
                "chart.allocated",
                data.net_allocated,
                signed(data.net_allocated, bytes),
                bytes(base.allocated),
                bytes(target.allocated),
            ),
            figure(
                "inspector.logical",
                data.net_logical,
                signed(data.net_logical, bytes),
                bytes(base.logical),
                bytes(target.logical),
            ),
            figure(
                "history.files",
                data.file_delta,
                signed(data.file_delta, count),
                count(base.files.into()),
                count(target.files.into()),
            ),
            figure(
                "history.folders",
                data.dir_delta,
                signed(data.dir_delta, count),
                count(base.dirs.into()),
                count(target.dirs.into()),
            ),
            figure(
                "coverage.scopeCompleteness",
                -covered_change,
                signed(covered_change, |_| percent(points.abs(), 1)),
                percent(covered.scope_completeness, 1),
                percent(now.scope_completeness, 1),
            ),
            figure(
                "coverage.issues",
                issues,
                signed(issues, count),
                count(covered.issue_count),
                count(now.issue_count),
            ),
        ];
        stat_list(items, StatLayout::Figures, cx)
            .flex_none()
            .pb(px(16.))
    }

    fn ledger(
        &self,
        rows: &[CatalogChange],
        title: SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let shown = if self.expanded {
            rows.len()
        } else {
            rows.len().min(VISIBLE_ROWS)
        };
        let largest = largest(rows[..shown].iter().map(|row| row.delta));
        let colors = tokens(cx).clone();
        let hidden = rows.len() - shown;
        div()
            .id("changes")
            .role(Role::List)
            .aria_label(title)
            .children(rows[..shown].iter().map(|row| {
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .px(px(2.))
                    .py(px(8.))
                    .child(
                        share(1.35)
                            .flex()
                            .flex_col()
                            .items_start_dir(cx)
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_size(FS_META)
                                    .child(ltr(short_name(&row.path))),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_size(FS_MICRO)
                                    .text_color(colors.muted)
                                    .child(ltr(&row.path)),
                            ),
                    )
                    .child(
                        share(0.9)
                            .min_w(px(96.))
                            .child(butterfly(row.delta, largest, cx)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_end_dir(cx)
                            .gap(px(2.))
                            .text_size(FS_MICRO)
                            .child(delta(row.delta, &colors))
                            .child(div().text_color(colors.muted).child(ltr(format_args!(
                                "{} → {}",
                                bytes(row.base_allocated),
                                bytes(row.target_allocated)
                            )))),
                    )
            }))
            .when(hidden > 0, |this| {
                let more = t_count(cx, "history.showMore", hidden as u64, &[]);
                this.child(TextButton::new("show-more", more).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.expanded = true;
                        cx.notify();
                    },
                )))
            })
    }

    fn tree(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = tokens(cx).clone();
        let mut rows = Vec::new();
        flatten(&self.roots, 0, &self.folded, &mut rows);
        let nested = rows.iter().any(|(node, _)| !node.children.is_empty());
        let largest = self.roots.iter().map(DiffNode::largest).max().unwrap_or(1);
        let gauge = |size: u64, fill: Hsla| {
            let width = if size == 0 {
                0.
            } else {
                (size as f64 / largest as f64).max(0.02) as f32
            };
            div()
                .flex_1()
                .min_w(px(110.))
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .flex_row_dir(cx)
                        .h(px(6.))
                        .rounded_full()
                        .bg(colors.track)
                        .child(div().h_full().w(relative(width)).rounded_full().bg(fill)),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(64.))
                        .text_color(colors.muted)
                        .child(bytes(size)),
                )
        };
        let head = |text: &str| div().flex_1().min_w(px(110.)).child(t(cx, text));
        div()
            .id("tree-diff")
            .role(Role::Group)
            .aria_label(t(cx, "history.visualTreeDiff"))
            .text_size(FS_MICRO)
            .child(
                div()
                    .flex_row_dir(cx)
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.muted)
                    .child(share(1.3).min_w(px(160.)).child(t(cx, "inspector.name")))
                    .child(head("history.baseSnapshot"))
                    .child(head("history.targetSnapshot"))
                    .child(
                        div()
                            .flex_none()
                            .w(px(96.))
                            .flex()
                            .justify_end_dir(cx)
                            .child(t(cx, "history.netChange")),
                    ),
            )
            .children(rows.into_iter().map(|(node, depth)| {
                let open = !self.folded.contains(&node.key);
                let key = node.key.clone();
                let label = t(
                    cx,
                    if open {
                        "common.collapse"
                    } else {
                        "common.expand"
                    },
                );
                let twist = if node.children.is_empty() {
                    nested.then(|| div().flex_none().size(px(16.)).into_any_element())
                } else {
                    Some(
                        control(SharedString::from(format!("fold-{key}")), None, cx)
                            .accessibility_label(label)
                            .aria_expanded(open)
                            .size(px(16.))
                            .rounded_full()
                            .child(DisclosureChevron::new(open).leading().size(12.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.folded.remove(&key) {
                                    this.folded.insert(key.clone());
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    )
                };
                let fill = match node.delta {
                    0 => colors.muted,
                    1.. => colors.negative,
                    _ => colors.positive,
                };
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .mt(px(2.))
                    .rounded(RADIUS_SM)
                    .map(|this| {
                        if node.delta == 0 {
                            this.hover(|style| style.bg(colors.row_hover))
                        } else {
                            this.bg(fill.alpha(0.08))
                        }
                    })
                    .child(
                        share(1.3)
                            .min_w(px(160.))
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(6.))
                            .ps(px(16. * depth as f32), cx)
                            .children(twist)
                            .child(icon(
                                if node.folder {
                                    "folder-bold"
                                } else {
                                    "file-bold"
                                },
                                px(13.),
                                colors.muted,
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(FS_META)
                                    .child(ltr(&node.name)),
                            ),
                    )
                    .child(gauge(node.base, colors.muted))
                    .child(gauge(node.target, fill))
                    .child(
                        div()
                            .flex_none()
                            .w(px(96.))
                            .flex()
                            .justify_end_dir(cx)
                            .child(delta(node.delta, &colors)),
                    )
            }))
    }
}

/// A flexible column of a row; its share is of what the fixed ones leave.
fn share(grow: f32) -> Div {
    div().flex_basis(px(0.)).flex_grow(grow).min_w_0()
}

fn delta(change: i64, colors: &Tokens) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .when_some(change_ink(change, colors), |this, ink| this.text_color(ink))
        .child(signed(change, bytes))
}

fn largest(changes: impl Iterator<Item = i64>) -> u64 {
    changes.map(i64::unsigned_abs).max().unwrap_or(1).max(1)
}

/// A bar from a middle axis: room won back to one side, growth to the other.
fn butterfly(change: i64, largest: u64, cx: &App) -> Div {
    let colors = tokens(cx);
    let width = (change.unsigned_abs() as f64 / largest as f64).max(0.04) as f32;
    let bar = |color| div().h(px(7.)).w(relative(width)).rounded_full().bg(color);
    let half = || div().flex_1().flex_row_dir(cx).px(px(3.));
    div()
        .w_full()
        .flex_row_dir(cx)
        .items_center()
        .h(px(14.))
        .child(
            half()
                .justify_end_dir(cx)
                .children((change < 0).then(|| bar(colors.positive))),
        )
        .child(
            div()
                .flex_none()
                .w(px(1.))
                .h_full()
                .bg(colors.border_strong),
        )
        .child(half().children((change > 0).then(|| bar(colors.warning_mark))))
}

fn type_rows(rows: &[TypeChange], cx: &App) -> Div {
    let colors = tokens(cx).clone();
    let largest = largest(rows.iter().map(|row| row.delta));
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .text_size(FS_MICRO)
        .children(rows.iter().map(|row| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .w(px(78.))
                        .text_color(colors.muted)
                        .child(t(cx, &format!("types.{}", row.file_type.as_str()))),
                )
                .child(div().flex_1().child(butterfly(row.delta, largest, cx)))
                .child(
                    div()
                        .flex_none()
                        .w(px(72.))
                        .flex()
                        .flex_col()
                        .items_end_dir(cx)
                        .child(delta(row.delta, &colors)),
                )
        }))
}

fn note(text: SharedString, cx: &App) -> Div {
    div()
        .mt(px(16.))
        .text_size(FS_META)
        .text_color(tokens(cx).muted)
        .child(text)
}

impl Render for CompareDetail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.data.clone();
        let warnings = [
            (data.scope_mismatch, "history.scopeMismatch"),
            (data.options_mismatch, "history.optionsMismatch"),
            (data.coverage_mismatch, "history.coverageMismatch"),
        ];
        let tabs: Vec<(Tab, &str, usize)> = [
            (Tab::Files, "history.tabFiles", data.file_changes.len()),
            (
                Tab::Folders,
                "history.tabFolders",
                data.folder_changes.len(),
            ),
            (Tab::Types, "history.tabTypes", data.type_changes.len()),
        ]
        .into_iter()
        .filter(|(.., count)| *count > 0)
        .collect();
        // Numbers can differ by scan noise alone, but only then do lists stay empty.
        let unchanged = tabs.is_empty()
            && [
                data.net_allocated,
                data.net_logical,
                data.file_delta,
                data.dir_delta,
            ] == [0; 4];
        let view = div().flex_1().min_h_0().flex().flex_col();
        if unchanged && warnings.iter().all(|(shown, _)| !shown) {
            return view.justify_center().child(
                EmptyState::new(t(cx, "history.noChanges")).illustration(Illustration::NoChanges),
            );
        }
        let colors = tokens(cx).clone();
        let view = view.child(self.figures(cx)).children(
            warnings
                .into_iter()
                .filter(|(shown, _)| *shown)
                .map(|(_, key)| {
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(10.))
                        .mb(px(16.))
                        .px(px(15.))
                        .py(px(12.))
                        .rounded(RADIUS_MD)
                        .bg(colors.warning_mark.alpha(0.06))
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(icon("shield-warning-bold", px(18.), colors.warning))
                        .child(div().flex_1().min_w_0().child(t(cx, key)))
                }),
        );
        if !data.detail_recorded {
            return view.child(note(t(cx, "history.detailMissing"), cx));
        }
        let Some(first) = tabs.first() else {
            return view.child(note(t(cx, "history.noCatalogChanges"), cx));
        };
        let active = self
            .tab
            .filter(|tab| tabs.iter().any(|(id, ..)| id == tab))
            .unwrap_or(first.0);
        let branches = data.folder_changes.len() + data.file_changes.len();
        let this = cx.weak_entity();
        let choice = (tabs.len() > 1).then(|| {
            SegmentedControl::new(
                "compare-tabs",
                t(cx, "history.changes"),
                active,
                tabs.iter().map(|(tab, key, total)| {
                    let label = t_with(cx, key, &[("formatted", &count(*total as u64))]);
                    Segment::new(*tab, label)
                }),
                move |tab, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.tab = Some(tab);
                        this.tree = false;
                        this.expanded = false;
                        cx.notify();
                    });
                },
            )
        });
        let tree_label = if self.tree {
            t(cx, "history.changes")
        } else {
            t_with(
                cx,
                "history.tabTree",
                &[("formatted", &count(branches as u64))],
            )
        };
        let heading = |key: &str| {
            (tabs.len() == 1).then(|| SectionHeading::new(t(cx, key)).nested().compact())
        };
        let list: AnyElement = if self.tree && branches > 0 {
            self.tree(cx).into_any_element()
        } else {
            let (title, rows) = match active {
                Tab::Types => {
                    let heading = heading("history.byType");
                    let rows = type_rows(&data.type_changes, cx);
                    return view
                        .child(self.controls(choice, tree_label, branches, cx))
                        .child(self.scroll(div().children(heading).child(rows), cx));
                }
                Tab::Files => ("history.filesChanged", &data.file_changes),
                Tab::Folders => ("history.foldersChanged", &data.folder_changes),
            };
            let heading = heading(title);
            div()
                .children(heading)
                .child(self.ledger(rows, t(cx, title), cx))
                .into_any_element()
        };
        view.child(self.controls(choice, tree_label, branches, cx))
            .child(self.scroll(list, cx))
    }
}

impl CompareDetail {
    fn controls(
        &self,
        choice: Option<impl IntoElement>,
        tree_label: SharedString,
        branches: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(12.))
            .children(choice)
            .when(branches > 0, |this| {
                this.child(
                    TextButton::new("compare-tree", tree_label).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.tree = !this.tree;
                            cx.notify();
                        },
                    )),
                )
            })
    }

    fn scroll(&self, list: impl IntoElement, cx: &App) -> AnyElement {
        div()
            .id("compare-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .pe(px(4.), cx)
            .text_size(FS_BODY)
            .child(div().mt(px(16.)).child(list))
            .child(note(t(cx, "history.catalogNote"), cx))
            .into_any_element()
    }
}

/// A folder or file in the tree the two recorded lists make together.
#[derive(Debug)]
struct DiffNode {
    key: String,
    name: String,
    folder: bool,
    base: u64,
    target: u64,
    delta: i64,
    children: Vec<DiffNode>,
}

impl DiffNode {
    fn largest(&self) -> u64 {
        let own = self.delta.unsigned_abs().max(self.base).max(self.target);
        let children = self.children.iter().map(Self::largest).max();
        own.max(children.unwrap_or(1))
    }
}

/// Hangs each recorded path under its nearest recorded folder, largest change
/// first.
fn diff_tree(folders: &[CatalogChange], files: &[CatalogChange]) -> Vec<DiffNode> {
    let mut rows: HashMap<String, (&CatalogChange, bool)> = HashMap::new();
    for (changes, folder) in [(folders, true), (files, false)] {
        for row in changes {
            let key = row.path.replace('\\', "/");
            let key = match key.trim_end_matches('/') {
                "" => "/".to_owned(),
                key => key.to_owned(),
            };
            let was_folder = rows.get(&key).is_some_and(|(_, folder)| *folder);
            rows.insert(key, (row, folder || was_folder));
        }
    }
    let mut under: HashMap<Option<String>, Vec<String>> = HashMap::new();
    for key in rows.keys() {
        let mut parent = key.as_str();
        let parent = loop {
            match parent.rfind('/') {
                None | Some(0) => break None,
                Some(cut) => parent = &parent[..cut],
            }
            if rows.contains_key(parent) {
                break Some(parent.to_owned());
            }
        };
        under.entry(parent).or_default().push(key.clone());
    }
    fn build(
        parent: Option<String>,
        rows: &HashMap<String, (&CatalogChange, bool)>,
        under: &mut HashMap<Option<String>, Vec<String>>,
    ) -> Vec<DiffNode> {
        let keys = under.remove(&parent).unwrap_or_default();
        let mut nodes: Vec<_> = keys
            .into_iter()
            .map(|key| {
                let (row, folder) = rows[&key];
                let children = build(Some(key.clone()), rows, under);
                DiffNode {
                    name: short_name(&key).to_owned(),
                    folder: folder || !children.is_empty(),
                    base: row.base_allocated,
                    target: row.target_allocated,
                    delta: row.delta,
                    children,
                    key,
                }
            })
            .collect();
        nodes.sort_by_cached_key(|node| (Reverse(node.delta.unsigned_abs()), node.key.clone()));
        nodes
    }
    build(None, &rows, &mut under)
}

fn flatten<'a>(
    nodes: &'a [DiffNode],
    depth: usize,
    folded: &HashSet<String>,
    out: &mut Vec<(&'a DiffNode, usize)>,
) {
    for node in nodes {
        out.push((node, depth));
        if !folded.contains(&node.key) {
            flatten(&node.children, depth + 1, folded, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_paths_hang_under_their_nearest_recorded_folder() {
        let row = |path: &str, delta: i64| CatalogChange {
            path: path.into(),
            base_allocated: 100,
            target_allocated: 100u64.saturating_add_signed(delta),
            delta,
        };
        let folders = [
            row("/home/a", 5),
            row("/home/a/deep/er", -40),
            row("/usr", 9),
        ];
        let files = [row("/home/a/movie.mov", 20), row(r"C:\logs\x.log", 1)];
        let tree = diff_tree(&folders, &files);
        let names: Vec<_> = tree.iter().map(|node| node.key.as_str()).collect();
        assert_eq!(names, ["/usr", "/home/a", "C:/logs/x.log"]);
        let inner: Vec<_> = tree[1].children.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(inner, ["er", "movie.mov"]);
        assert!(tree[1].folder && !tree[1].children[1].folder);

        let mut rows = Vec::new();
        flatten(&tree, 0, &HashSet::from(["/home/a".to_owned()]), &mut rows);
        assert_eq!(rows.len(), 3);
        rows.clear();
        flatten(&tree, 0, &HashSet::new(), &mut rows);
        assert_eq!(rows.iter().map(|(_, depth)| *depth).max(), Some(1));
    }
}
