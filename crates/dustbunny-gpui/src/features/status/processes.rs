//! The busiest apps, ranked and searchable.

use super::process::ProcessDialog;
use super::{StatusPage, ready};
use crate::components::{
    Feedback, JustifyDir as _, LoadingShape, LoadingState, SearchField, SectionHeading, Segment,
    SegmentedControl, TextButton, control, skeleton, toolbar,
};
use crate::features::apps::kept_picture;
use crate::features::parts::query;
use crate::format::{count, ltr, memory, number, percent, rate};
use crate::i18n::{t, t_count};
use crate::services::{Services, system_status::app_icon};
use crate::theme::{FS_BODY, FS_META, FS_SECTION, RADIUS_MD, RADIUS_SM, RADIUS_XS, tokens};
use dustbunny_core::system_status::{ProcessEntry, ProcessList, Reading};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement, ObjectFit,
    ParentElement as _, Render, Role, SharedString, Subscription, WeakEntity, Window, div, img,
    prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;

pub const SHOWN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rank {
    Processor,
    Memory,
    Disk,
    Network,
    Graphics,
    Power,
}

pub struct Processes {
    page: WeakEntity<StatusPage>,
    feedback: Entity<Feedback>,
    list: Reading<ProcessList>,
    rank: Rank,
    search: Entity<InputState>,
    expanded: bool,
    /// Grows with its rows, for a page that scrolls as a whole.
    pub flowing: bool,
    _search: Subscription,
}

/// The impact figure: one decimal while it is small.
pub fn power(impact: f64) -> String {
    if impact >= 10. || impact == 0. {
        number(impact, 1)
    } else {
        format!("{impact:.1}")
    }
}

/// An app's icon, or its first letter.
pub fn process_icon(entry: &ProcessEntry, large: bool, cx: &mut App) -> Div {
    let (side, radius, letter) = if large {
        (40., RADIUS_SM, FS_SECTION)
    } else {
        (22., RADIUS_XS, FS_META)
    };
    let found = entry.app_path.as_ref().and_then(|path| {
        let load = |app: &Services, path: String| app_icon(app, &path);
        kept_picture(&SharedString::from(path), load, cx)
    });
    let slot = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(radius)
        .overflow_hidden();
    match found {
        Some(found) => slot.child(img(found).size_full().object_fit(ObjectFit::Contain)),
        None => {
            let colors = tokens(cx);
            let initial = entry.name.trim().chars().next().unwrap_or('?');
            slot.bg(colors.control_bg)
                .text_size(letter)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.text_soft)
                .child(initial.to_uppercase().to_string())
        }
    }
}

impl Processes {
    pub fn new(
        page: WeakEntity<StatusPage>,
        feedback: Entity<Feedback>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "status.searchApps")));
        Self {
            page,
            feedback,
            list: Reading::Measuring,
            rank: Rank::Processor,
            expanded: false,
            flowing: false,
            _search: cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            search,
        }
    }

    pub fn set(&mut self, list: Reading<ProcessList>, cx: &mut Context<Self>) {
        self.list = list;
        cx.notify();
    }

    /// The latest reading of an app, by name.
    pub fn find(&self, name: &str) -> Option<&ProcessEntry> {
        let list = ready(&self.list)?;
        let lists = [
            &list.entries,
            &list.by_memory,
            &list.by_disk,
            &list.by_network,
            &list.by_graphics,
            &list.by_power,
        ];
        lists.into_iter().flatten().find(|entry| entry.name == name)
    }

    pub fn refresh(&self, window: &mut Window, cx: &mut App) {
        let _ = self.page.update(cx, |page, cx| {
            if !page.paused {
                page.sample(window, cx);
            }
        });
    }

    fn table(
        &self,
        rows: Vec<&ProcessEntry>,
        ranks: &[(Rank, &'static str)],
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = tokens(cx).clone();
        let heads = [("status.columnName", None), ("status.columnPid", None)]
            .into_iter()
            .chain(ranks.iter().map(|(rank, key)| (*key, Some(*rank))));
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .text_size(FS_META)
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.muted)
            .children(heads.enumerate().map(|(index, (key, rank))| {
                column(index == 0, cx)
                    .when(rank == Some(self.rank), |this| this.text_color(colors.text))
                    .child(t(cx, key))
            }));
        let rows: Vec<_> = rows
            .into_iter()
            .map(|entry| self.row(entry, ranks, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .when(!self.flowing, |this| this.flex_1().min_h_0())
            .child(head)
            .child({
                let list = div()
                    .id("status-processes")
                    .role(Role::List)
                    .aria_label(t(cx, "status.topApps"))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows);
                if self.flowing {
                    list.into_any_element()
                } else {
                    list.flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .into_any_element()
                }
            })
    }

    fn row(
        &self,
        entry: &ProcessEntry,
        ranks: &[(Rank, &'static str)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let figures: Vec<_> = ranks
            .iter()
            .map(|&(rank, _)| {
                let value = match rank {
                    Rank::Processor => percent(entry.usage, 1),
                    Rank::Memory => memory(entry.memory_bytes),
                    Rank::Disk => rate(entry.disk_bytes_per_sec()),
                    Rank::Network => entry
                        .network_bytes_per_sec
                        .map_or_else(|| "—".to_owned(), rate),
                    Rank::Graphics => entry
                        .graphics_usage
                        .map_or_else(|| "—".to_owned(), |share| percent(share, 1)),
                    Rank::Power => power(entry.power_impact),
                };
                column(false, cx)
                    .map(|this| {
                        if rank == self.rank {
                            this.text_color(colors.text).font_weight(FontWeight::MEDIUM)
                        } else {
                            this.text_color(colors.text_soft)
                        }
                    })
                    .child(value)
            })
            .collect();
        let total = entry.process_count as u64;
        let several = (total > 1).then(|| {
            div()
                .flex_none()
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(t_count(
                    cx,
                    "status.processCount",
                    total,
                    &[("formatted", &count(total))],
                ))
        });
        let pid = column(false, cx)
            .text_size(FS_META)
            .text_color(colors.muted)
            .child(ltr(entry.pid));
        let name = SharedString::from(&entry.name);
        let opened = entry.clone();
        let mark = process_icon(entry, false, cx);
        control(SharedString::from(format!("process-{name}")), None, cx)
            .accessibility_label(name.clone())
            .w_full()
            .flex_row_dir(cx)
            .items_center()
            .rounded(RADIUS_SM)
            .text_size(FS_BODY)
            .hover(|style| style.bg(colors.row_hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                ProcessDialog::open(
                    opened.clone(),
                    cx.entity(),
                    this.feedback.clone(),
                    window,
                    cx,
                );
            }))
            .child(
                column(true, cx)
                    .gap(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(mark)
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_baseline()
                            .gap(px(8.))
                            .min_w_0()
                            .child(div().min_w_0().truncate().child(name))
                            .children(several),
                    ),
            )
            .child(pid)
            .children(figures)
            .into_any_element()
    }

    fn body(&self, list: &ProcessList, cx: &mut Context<Self>) -> [AnyElement; 3] {
        let colors = tokens(cx).clone();
        let wanted = query(&self.search, cx);
        let ranks = ranks(list);
        let ranked = match self.rank {
            Rank::Processor => &list.entries,
            Rank::Memory => &list.by_memory,
            Rank::Disk => &list.by_disk,
            Rank::Network => &list.by_network,
            Rank::Graphics => &list.by_graphics,
            Rank::Power => &list.by_power,
        };
        let found: Vec<_> = ranked
            .iter()
            .filter(|entry| {
                wanted.is_empty()
                    || entry.name.to_lowercase().contains(&wanted)
                    || entry.pid.to_string().contains(&wanted)
            })
            .collect();
        let total = found.len();
        let all = !wanted.is_empty() || self.expanded;
        let shown: Vec<_> = found
            .into_iter()
            .take(if all { usize::MAX } else { SHOWN })
            .collect();

        let this = cx.weak_entity();
        let bar = toolbar(false, cx)
            .justify_between()
            .gap_x(px(12.))
            .gap_y(px(10.))
            .child(
                div()
                    .w(px(300.))
                    .max_w_full()
                    .child(SearchField::new(&self.search, t(cx, "status.searchApps"))),
            )
            .child(SegmentedControl::new(
                "status-sort",
                t(cx, "status.sortApps"),
                self.rank,
                ranks
                    .iter()
                    .map(|(rank, key)| Segment::new(*rank, t(cx, key))),
                move |rank, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.rank = rank;
                        cx.notify();
                    });
                },
            ));
        let table = if shown.is_empty() {
            let key = if wanted.is_empty() {
                "status.noApps"
            } else {
                "status.noMatchingApps"
            };
            note(t(cx, key), cx).into_any_element()
        } else {
            self.table(shown, &ranks, cx).into_any_element()
        };
        let more = (wanted.is_empty() && total > SHOWN).then(|| {
            let label = if self.expanded {
                t(cx, "status.showFewerApps")
            } else {
                let formatted = count(total as u64);
                t_count(
                    cx,
                    "status.showAllApps",
                    total as u64,
                    &[("formatted", &formatted)],
                )
            };
            TextButton::new("status-more", label).on_click(cx.listener(|this, _, _, cx| {
                this.expanded = !this.expanded;
                cx.notify();
            }))
        });
        let foot = div()
            .flex_none()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(8.))
            .children(more)
            .when(list.partial, |this| {
                this.child(
                    div()
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(t(cx, "status.partial")),
                )
            });
        [bar.into_any_element(), table, foot.into_any_element()]
    }
}

fn note(text: SharedString, cx: &App) -> Div {
    div()
        .px(px(8.))
        .py(px(4.))
        .text_size(FS_META)
        .text_color(tokens(cx).muted)
        .child(text)
}

/// The figures this computer tells of an app, in the order of their columns.
fn ranks(list: &ProcessList) -> Vec<(Rank, &'static str)> {
    let mut ranks = vec![
        (Rank::Processor, "status.processor"),
        (Rank::Memory, "status.memory"),
        (Rank::Disk, "status.columnDisk"),
    ];
    if !list.by_network.is_empty() {
        ranks.push((Rank::Network, "status.columnNetwork"));
    }
    if !list.by_graphics.is_empty() {
        ranks.push((Rank::Graphics, "status.columnGraphics"));
    }
    ranks.push((Rank::Power, "status.columnPower"));
    ranks
}

/// A cell of the apps table, whose name gives way to its many figures.
fn column(name: bool, cx: &App) -> Div {
    let cell = cell(name, cx);
    if name { cell.w(relative(0.28)) } else { cell }
}

/// A table cell: the name takes the start, figures line up at the end.
pub fn cell(name: bool, cx: &App) -> Div {
    let cell = div()
        .flex_row_dir(cx)
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .px(px(12.))
        .py(px(8.));
    if name {
        cell.flex_none().w(relative(0.46))
    } else {
        cell.flex_1().justify_end_dir(cx)
    }
}

impl Render for Processes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let heading = SectionHeading::new(t(cx, "status.topApps")).compact();
        let list = ready(&self.list).cloned();
        let panel = div()
            .flex()
            .flex_col()
            .when(!self.flowing, |this| this.flex_1().min_h_0())
            .gap(px(8.))
            .p(px(12.))
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
            .overflow_hidden();
        let panel = match (&list, &self.list) {
            (Some(list), _) => panel.children(self.body(list, cx)),
            (None, Reading::Measuring) => panel
                .child(
                    toolbar(false, cx)
                        .justify_between()
                        .child(skeleton(px(300.).into(), 32., cx))
                        .child(skeleton(px(380.).into(), 30., cx)),
                )
                .child(LoadingState::new(
                    t(cx, "status.measuring"),
                    LoadingShape::PictureRows,
                    8,
                )),
            _ => panel.child(note(t(cx, "status.unavailable"), cx)),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .when(!self.flowing, |this| this.flex_1().min_h_0())
            .child(heading)
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_impacts_keep_a_decimal() {
        assert_eq!(power(0.), "0");
        assert_eq!(power(3.), "3.0");
        assert_eq!(power(12.), "12");
        assert_eq!(power(12.34), "12.3");
    }
}
