//! Every place that was scanned, newest run first, and what grew since.

use super::location::{Live, is_remote, location_menu, open_entry, open_label};
use super::sparkline::sparkline;
use crate::components::{
    Button, ButtonVariant, DialogFrame, EmptyState, Feedback, Illustration, JustifyDir as _,
    ListNav, LoadingShape, LoadingState, Modal, RowMarkSize, Segment, SegmentedControl, TagTone,
    TextButton, context_menu, control, cut_text, error_state, icon, live_mark, open_modal,
    row_feedback, row_mark, row_menu, tag,
};
use crate::format::{bytes, compact_path, count, date_of, ltr, percent, signed};
use crate::i18n::{t, t_with};
use crate::services::history::{HistoryEntry, growth_report};
use crate::store::{Loaded, by_location, load, path_key, store};
use crate::theme::{FS_BODY, FS_CARD, FS_META, RADIUS_SM, tokens};
use dustbunny_core::coverage::Confidence;
use dustbunny_core::growth::{BaselineReason, GrowthReport, LocationGrowth};
use dustbunny_core::source::RootSource;
use dustbunny_core::volumes::VolumeInfo;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement, KeyDownEvent,
    Render, Role, ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_base::{LogicalStyledExt as _, ScrollBounce};
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;

/// Runs a row's trend line covers.
const TREND_RUNS: usize = 12;
/// Places the growth view lists.
const GROWN_PLACES: usize = 12;

pub struct HistoryDialog {
    growth_view: bool,
    days: u32,
    growth: Loaded<GrowthReport>,
    rows: Entity<Feedback>,
    nav: ListNav,
    scroll: ScrollHandle,
    _store: Subscription,
}

pub fn open(window: &mut Window, cx: &mut App) {
    store(cx).update(cx, |store, cx| store.load_history(cx));
    let dialog = cx.new(|cx| {
        let mut this = HistoryDialog {
            growth_view: false,
            days: 7,
            growth: Loaded::default(),
            rows: cx.new(|_| Feedback::default()),
            nav: ListNav::default(),
            scroll: ScrollHandle::new(),
            _store: cx.observe(&store(cx), |_, _, cx| cx.notify()),
        };
        this.load_growth(cx);
        this
    });
    open_modal(dialog, window, cx);
}

impl HistoryDialog {
    fn load_growth(&mut self, cx: &mut Context<Self>) {
        let days = self.days;
        load(
            self,
            |this| &mut this.growth,
            cx,
            move |app| growth_report(app, Some(days)),
        );
    }

    fn view_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, window) = (cx.weak_entity(), cx.weak_entity());
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .mt(px(-6.))
            .pb(px(8.))
            .child(SegmentedControl::new(
                "history-view",
                t(cx, "history.viewLabel"),
                self.growth_view,
                [
                    Segment::new(false, t(cx, "history.viewHistory")),
                    Segment::new(true, t(cx, "history.growthTitle")),
                ],
                move |growth, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.growth_view = growth;
                        cx.notify();
                    });
                },
            ))
            .when(self.growth_view, |this| {
                this.child(SegmentedControl::new(
                    "growth-window",
                    t(cx, "history.growthWindowLabel"),
                    self.days,
                    [7, 30, 90].map(|days| {
                        Segment::new(days, t(cx, &format!("history.growthWindow{days}")))
                    }),
                    move |days, _, cx| {
                        let _ = window.update(cx, |this, cx| {
                            this.days = days;
                            this.load_growth(cx);
                            cx.notify();
                        });
                    },
                ))
            })
    }

    fn row(
        &mut self,
        index: usize,
        runs: Vec<HistoryEntry>,
        mounted: &[VolumeInfo],
        names: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let entry = runs[0].clone();
        let meta = &entry.meta;
        let id = SharedString::from(meta.id.clone());
        let (name, shown) = place_names(&entry, mounted);
        let remote = is_remote(&entry);
        let drive = matches!(meta.roots.as_slice(), [root] if mounted
            .iter()
            .any(|volume| path_key(&volume.mount) == path_key(&root.display_path)));
        let glyph = match (remote, drive) {
            (true, _) => "globe-simple-bold",
            (_, true) => "hard-drive-bold",
            _ => "folder-bold",
        };
        let action = t(cx, open_label(&entry));
        let size = bytes(meta.totals.allocated);
        let change = runs.get(1).map_or(0, |before| {
            meta.totals.allocated as i64 - before.meta.totals.allocated as i64
        });
        let trend: Vec<_> = runs
            .iter()
            .take(TREND_RUNS)
            .rev()
            .map(|run| (run.meta.totals.allocated, run.meta.created_at.clone()))
            .collect();
        let trend = sparkline(
            SharedString::from(format!("trend-{id}")),
            trend,
            false,
            window,
            cx,
        );
        let covered = percent(meta.coverage.scope_completeness, 1);
        let confidence = match meta.coverage.confidence {
            Confidence::High | Confidence::Unknown => None,
            Confidence::Medium => Some((t(cx, "coverage.medium"), colors.warning)),
            Confidence::Low => Some((t(cx, "coverage.low"), colors.negative)),
        };
        let live = Live::of(&meta.live, entry.available);
        let state = (live != Live::RecordOnly).then(|| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .children(live.mark().map(|mark| live_mark(mark, cx)))
                .child(live.label(cx))
        });
        let kind = match meta.roots.first().map(|root| root.source) {
            Some(RootSource::Ssh) => "SSH",
            _ => "Cloud",
        };
        let focus = self.nav.row(index, cx);
        let names = names.to_vec();
        let (clicked, pressed) = (entry.clone(), entry.clone());
        let open = |entry: HistoryEntry| {
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                open_entry(&entry, window, cx);
            }
        };
        let feedback = self.rows.clone();
        let menu_runs = runs.clone();
        let menu = move |cx: &App| location_menu(&menu_runs, &feedback, true, cx);
        let row = control(id.clone(), Some(&focus), cx)
            .accessibility_label(format!("{action}: {name} — {size}"))
            .group("history-row")
            .w_full()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(16.))
            .p(px(10.))
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.row_hover))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let name = |index: usize| names[index].clone();
                let next = this.nav.target(&event.keystroke, index, names.len(), name);
                if let Some(next) = next {
                    this.nav.focus(next, window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_click(open(clicked))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(10.))
                    .child(row_mark(
                        icon(glyph, px(15.), colors.muted),
                        RowMarkSize::LargeTile,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_start_dir(cx)
                            .gap(px(4.))
                            .child(
                                div()
                                    .max_w_full()
                                    .flex_row_dir(cx)
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(FS_BODY)
                                    .when(runs.iter().any(|run| run.meta.pinned), |this| {
                                        this.child(icon("push-pin-bold", px(12.), colors.muted))
                                    })
                                    .child(div().min_w_0().truncate().child(shown)),
                            )
                            .child(
                                div()
                                    .flex_row_dir(cx)
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(FS_META)
                                    .text_color(colors.muted)
                                    .children(remote.then(|| tag(kind, TagTone::Quiet, cx)))
                                    .child(date_of(&meta.created_at, cx))
                                    .child("·")
                                    .child(t_with(
                                        cx,
                                        "home.coverageLabel",
                                        &[("percent", &covered)],
                                    ))
                                    .children(
                                        confidence
                                            .map(|(text, ink)| div().text_color(ink).child(text)),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(118.))
                    .flex_row_dir(cx)
                    .items_center()
                    .when(trend.is_none(), |this| this.justify_end_dir(cx))
                    .gap(px(4.))
                    .text_size(FS_CARD)
                    .child(div().flex_none().child(size))
                    .children(trend),
            )
            .child(
                column(132.)
                    .items_end_dir(cx)
                    .text_size(FS_BODY)
                    .font_weight(FontWeight::MEDIUM)
                    .when_some(super::compare::change_ink(change, &colors), |this, ink| {
                        this.text_color(ink)
                    })
                    .child(signed(change, bytes)),
            )
            .child(
                column(128.)
                    .items_start_dir(cx)
                    .ps(px(12.), cx)
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .children(state),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(110.))
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_end_dir(cx)
                    .gap(px(4.))
                    .child(
                        TextButton::new(SharedString::from(format!("open-{id}")), action)
                            .on_click(open(pressed)),
                    )
                    .child(row_menu(
                        SharedString::from(format!("menu-{id}")),
                        t(cx, "history.rowActions"),
                        true,
                        menu.clone(),
                        cx,
                    )),
            );
        div()
            .child(context_menu(
                div()
                    .id(SharedString::from(format!("context-{id}")))
                    .child(row),
                menu,
            ))
            .children(row_feedback(&self.rows, id, cx))
            .into_any_element()
    }

    fn table(
        &mut self,
        places: Vec<Vec<HistoryEntry>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mounted = store(cx).read(cx).shared.volumes.data.clone();
        let mounted = mounted.as_ref().map_or(&[][..], |list| list.as_slice());
        let names: Vec<_> = places
            .iter()
            .map(|runs| place_names(&runs[0], mounted).0)
            .collect();
        let head = |width: f32, key: &str| column(width).child(t(cx, key));
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(16.))
            .px(px(10.))
            .py(px(8.))
            .text_size(FS_META)
            .text_color(tokens(cx).muted)
            .child(
                div()
                    .flex_1()
                    .ps(px(38.), cx)
                    .child(t(cx, "history.location")),
            )
            .child(head(118., "history.size").items_end_dir(cx))
            .child(head(132., "history.change").items_end_dir(cx))
            .child(
                head(128., "history.state")
                    .items_start_dir(cx)
                    .ps(px(12.), cx),
            )
            .child(div().flex_none().w(px(110.)));
        let rows: Vec<_> = places
            .into_iter()
            .enumerate()
            .map(|(index, runs)| self.row(index, runs, mounted, &names, window, cx))
            .collect();
        div()
            .flex_1()
            .min_h_0()
            .mx(px(-10.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(ScrollBounce::new(
                        "bounce",
                        &self.scroll,
                        div()
                            .id("history-table")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(rows),
                    ))
                    .vertical_scrollbar(&self.scroll),
            )
    }

    fn growth(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = tokens(cx).muted;
        let note = |text: SharedString| {
            div()
                .py(px(16.))
                .text_size(FS_META)
                .text_color(muted)
                .child(text)
                .into_any_element()
        };
        let Some(report) = self.growth.data.clone() else {
            return if self.growth.error.is_some() {
                note(t(cx, "history.growthUnavailable"))
            } else {
                LoadingState::new(t(cx, "common.loading"), LoadingShape::Rows, 4).into_any_element()
            };
        };
        let grown = report.locations.iter().filter(|place| place.delta > 0);
        let mut items: Vec<AnyElement> = grown
            .take(GROWN_PLACES)
            .map(|place| grown_place(place, window, cx).into_any_element())
            .collect();
        items.extend(report.new_baselines.iter().map(|baseline| {
            let key = match baseline.reason {
                BaselineReason::Options => "history.growthBaselineOptions",
                _ => "history.growthBaselineAccess",
            };
            div()
                .child(place_name(&baseline.roots))
                .child(
                    div()
                        .py(px(4.))
                        .text_size(FS_META)
                        .text_color(muted)
                        .child(t_with(cx, key, &[("date", &date_of(&baseline.at, cx))])),
                )
                .into_any_element()
        }));
        if items.is_empty() {
            let days = self.days.to_string();
            return note(t_with(cx, "history.growthEmpty", &[("days", &days)]));
        }
        div()
            .id("history-growth")
            .role(Role::Region)
            .aria_label(t(cx, "history.growthTitle"))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(items)
            .into_any_element()
    }
}

/// A fixed column of the table, so the header lines up with the rows.
fn column(width: f32) -> Div {
    div().flex_none().w(px(width)).flex().flex_col()
}

/// A scanned place in full, and as its row shows it.
fn place_names(entry: &HistoryEntry, mounted: &[VolumeInfo]) -> (String, String) {
    let names = entry.meta.roots.iter().map(|root| {
        let path = root.display_path.as_str();
        let volume = mounted
            .iter()
            .find(|volume| volume.mount == path && !volume.name.is_empty());
        match (root.source, volume) {
            (RootSource::Local, Some(volume)) => (volume.name.clone(), volume.name.clone()),
            (RootSource::Local, None) => (path.to_owned(), ltr(compact_path(path, 64))),
            _ => {
                let path = path.trim_start_matches("ssh://");
                (path.to_owned(), ltr(path))
            }
        }
    });
    let (full, shown): (Vec<_>, Vec<_>) = names.unzip();
    (full.join(", "), shown.join(", "))
}

fn place_name(roots: &[String]) -> gpui::Stateful<Div> {
    let roots = roots.join(", ");
    cut_text(
        SharedString::from(format!("place-{roots}")),
        ltr(compact_path(&roots, 64)),
        ltr(&roots),
    )
    .text_size(FS_BODY)
    .font_weight(FontWeight::SEMIBOLD)
}

fn grown_place(place: &LocationGrowth, window: &mut Window, cx: &mut App) -> Div {
    let colors = tokens(cx).clone();
    let amount = |delta: i64, at_least: bool, cx: &App| -> SharedString {
        if at_least {
            let size = bytes(delta.unsigned_abs());
            t_with(cx, "history.growthAtLeast", &[("size", &size)])
        } else {
            signed(delta, bytes).into()
        }
    };
    let days = (place.span_days.round() as u64).max(1);
    let span = t_with(
        cx,
        if days == 1 {
            "history.growthSpanOne"
        } else {
            "history.growthSpan"
        },
        &[("days", &count(days))],
    );
    let folders: Vec<_> = place
        .folders
        .iter()
        .take(5)
        .map(|folder| {
            let child = folder.top_child.as_ref().map(|child| {
                let size = amount(child.delta, child.at_least, cx);
                t_with(
                    cx,
                    "history.growthIncluding",
                    &[("name", &child.name), ("size", &size)],
                )
            });
            let points = folder.points.iter();
            let points = points.map(|point| (point.allocated, point.at.clone()));
            let id = SharedString::from(format!("growth-{}", folder.path));
            let trend = sparkline(id, points.collect(), true, window, cx)
                .map(IntoElement::into_any_element);
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .ps(px(12.), cx)
                .text_size(FS_META)
                .text_color(colors.text_soft)
                .child(cut_text(
                    SharedString::from(folder.path.clone()),
                    ltr(compact_path(&folder.path, 56)),
                    ltr(&folder.path),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.muted)
                        .children(child),
                )
                .children(trend)
                .child(
                    div()
                        .flex_none()
                        .child(amount(folder.delta, folder.at_least, cx)),
                )
        })
        .collect();
    let none = folders.is_empty().then(|| {
        let key = if place.folders_recorded {
            "history.growthUnknownFolder"
        } else {
            "history.growthNoFolders"
        };
        div()
            .text_size(FS_META)
            .text_color(colors.muted)
            .child(t(cx, key))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex_row_dir(cx)
                .items_baseline()
                .gap(px(10.))
                .child(place_name(&place.roots))
                .child(
                    div()
                        .flex_1()
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(span),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.warning)
                        .child(signed(place.delta, bytes)),
                ),
        )
        .children(folders)
        .children(none)
}

impl Modal for HistoryDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let entries = store(cx).read(cx).shared.history.data.clone();
        let entries = entries.as_ref().map_or(&[][..], |list| list.as_slice());
        let places = by_location(entries).len() as u64;
        DialogFrame {
            aside: Some(t_with(
                cx,
                "history.counts",
                &[
                    ("locations", &count(places)),
                    ("runs", &count(entries.len() as u64)),
                ],
            )),
            width: px(960.),
            height: Some(px(680.)),
            ..DialogFrame::new(t(cx, "history.title"))
        }
    }
}

impl Render for HistoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shared = store(cx).read(cx).shared.clone();
        let body = div().flex_1().min_h_0().flex().flex_col();
        let Some(entries) = shared.history.data else {
            return body.child(match shared.history.error {
                Some(error) => error_state(t(cx, "errors.history"), error.message, cx, |_, cx| {
                    store(cx).update(cx, |store, cx| store.load_history(cx));
                })
                .into_any_element(),
                None => LoadingState::new(t(cx, "common.loading"), LoadingShape::Rows, 8)
                    .into_any_element(),
            });
        };
        let places: Vec<Vec<HistoryEntry>> = by_location(&entries)
            .into_iter()
            .map(|(_, runs)| runs.into_iter().cloned().collect())
            .collect();
        if places.is_empty() {
            return body.justify_center().child(
                EmptyState::new(t(cx, "history.empty"))
                    .illustration(Illustration::History)
                    .large()
                    .body(t(cx, "history.emptyBody"))
                    .action(
                        Button::new("history-choose", t(cx, "common.chooseFolder"))
                            .variant(ButtonVariant::Primary)
                            .disabled(shared.choosing)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                store(cx).update(cx, |store, cx| {
                                    store.choose("common.chooseFolder", cx);
                                });
                            }),
                    ),
            );
        }
        let body = body.child(self.view_bar(cx));
        if self.growth_view {
            body.child(self.growth(window, cx))
        } else {
            body.child(self.table(places, window, cx))
        }
    }
}
