//! The Results tab's frame: the trail and view controls, the stage with its
//! totals, and the list beside it.

use super::explorer::{ChartPrefs, Explorer, ExplorerEvent, Pane, View, is_list};
use crate::charts::Metric;
use crate::charts::lenses::{Lens, legend};
use crate::components::{
    EmptyState, FeedbackPlace, FeedbackTone, Hint, Hinted as _, IconButton, Illustration, MenuItem,
    Message, PILL, SearchField, Segment, SegmentedControl, Select, SelectOption, SplitResizer,
    control, error_state, field_label, inline_feedback, popover_button, reveal_label, row_menu,
    sr_status,
};
use crate::format::{bytes, count, percent, short_name};
use crate::i18n::{t, t_count, t_with};
use crate::services::open::reveal_path;
use crate::state::{Sort, SortField, UiState};
use crate::store::{call, failed, pick_new, scan_failure_key, store};
use crate::theme::{FS_META, FS_MICRO, FS_READ, MOTION_FAST, RADIUS_MD, is_light, tokens, ui_font};
use dustbunny_core::scan::ScanStatus;
use gpui::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, ParentElement as _, Render, Role,
    SharedString, Window, div, prelude::*, px,
};
use gpui_base::{ElementExt as _, LogicalStyledExt as _};

const CRUMB_GAP: f32 = 2.;
const CRUMB_MAX: f32 = 154.;
const ELLIPSIS: f32 = 26.;

type OnOpen = Box<dyn Fn(&mut Explorer, &mut Window, &mut Context<Explorer>)>;

struct Crumb {
    label: SharedString,
    open: Option<OnOpen>,
}

/// How many crumbs after the first fold away so the trail fits. The first and
/// the last always stay.
fn folded_crumbs(widths: &[f32], available: f32) -> usize {
    let most = widths.len().saturating_sub(2);
    (0..most)
        .find(|hidden| {
            let kept = widths[0] + widths[1 + hidden..].iter().sum::<f32>();
            let items = widths.len() - hidden + usize::from(*hidden > 0);
            let ellipsis = if *hidden > 0 { ELLIPSIS } else { 0. };
            kept + ellipsis + CRUMB_GAP * (items - 1) as f32 <= available + 0.5
        })
        .unwrap_or(most)
}

/// A file name made of letters, digits, `.`, `_` and `-`.
fn picture_stem(name: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-');
    let parts: Vec<_> = name
        .split(|c| !word(c))
        .filter(|part| !part.is_empty())
        .collect();
    let stem = parts.join("-");
    match stem.trim_matches('-') {
        "" => "dustbunny".into(),
        stem => stem.to_owned(),
    }
}

impl Explorer {
    fn crumbs(&self, cx: &App) -> Vec<Crumb> {
        fn to(
            open: impl Fn(&mut Explorer, &mut Window, &mut Context<Explorer>) + 'static,
        ) -> OnOpen {
            Box::new(open)
        }
        let root = |open| Crumb {
            label: self.label.clone(),
            open,
        };
        if self.hidden_open {
            return vec![
                root(Some(to(|this, window, cx| this.step_up(window, cx)))),
                Crumb {
                    label: t(cx, "coverage.hiddenTitle"),
                    open: None,
                },
            ];
        }
        let volumes = store(cx).read(cx).shared.volumes.data.clone();
        let named = |path: &str| {
            let volumes = volumes.as_deref().map(Vec::as_slice);
            crate::store::root_label(path, volumes)
        };
        let mut crumbs = Vec::new();
        let laid = self.layout.data.as_ref();
        for parent in laid.iter().flat_map(|laid| &laid.layout.ancestors) {
            let id = parent.id;
            crumbs.push(Crumb {
                label: named(&parent.path),
                open: Some(to(move |this, window, cx| {
                    this.go_to(Some(id), window, cx);
                })),
            });
        }
        let focus = self.focus;
        crumbs.push(Crumb {
            label: match laid {
                Some(laid) if focus.is_some() => named(&laid.layout.focus.name),
                _ => self.label.clone(),
            },
            open: Some(to(move |this, window, cx| this.go_to(focus, window, cx))),
        });
        if let Some(ext) = &self.ext {
            crumbs.push(Crumb {
                label: Self::ext_label(ext, cx),
                open: Some(to(|this, window, cx| this.leave_groups(0, window, cx))),
            });
        }
        for (index, frame) in self.groups.iter().enumerate() {
            let label = count(u64::from(frame.count));
            crumbs.push(Crumb {
                label: t_with(cx, "chart.otherShort", &[("count", &label)]),
                open: Some(to(move |this, window, cx| {
                    this.leave_groups(index + 1, window, cx);
                })),
            });
        }
        if let Some(last) = crumbs.last_mut() {
            last.open = None;
        }
        crumbs
    }

    fn trail(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let separator = if cfg!(windows) { "\\" } else { "/" };
        let crumbs = self.crumbs(cx);
        let font = ui_font(cx);
        let width = |text: &SharedString, size| {
            let run = gpui::TextRun {
                len: text.len(),
                font: font.clone(),
                color: colors.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(text.clone(), size, &[run], None);
            f32::from(line.width())
        };
        let slash = width(&separator.into(), FS_MICRO) + CRUMB_GAP;
        let widths: Vec<_> = crumbs
            .iter()
            .enumerate()
            .map(|(index, crumb)| {
                let own = (width(&single_line(&crumb.label), FS_META) + 16.).min(CRUMB_MAX);
                own + if index > 0 { slash } else { 0. }
            })
            .collect();
        let hidden = folded_crumbs(&widths, self.trail_width);
        let this = cx.weak_entity();
        let slash = || {
            div()
                .flex_none()
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(separator)
        };
        let mut folded = Vec::new();
        let mut items = Vec::new();
        for (index, crumb) in crumbs.into_iter().enumerate() {
            if index == 1 && hidden > 0 {
                items.push(slash().into_any_element());
                items.push(div().into_any_element());
            }
            if (1..=hidden).contains(&index) {
                if let Some(open) = crumb.open {
                    let (this, open) = (this.clone(), std::rc::Rc::new(open));
                    folded.push(MenuItem::new(crumb.label, move |window, cx| {
                        let _ = this.update(cx, |this, cx| open(this, window, cx));
                    }));
                }
                continue;
            }
            if index > 0 {
                items.push(slash().into_any_element());
            }
            let label = single_line(&crumb.label);
            let face = div()
                .min_w_0()
                .truncate()
                .text_size(FS_META)
                .child(label.clone());
            items.push(match crumb.open {
                Some(open) => control(("crumb", index), None, cx)
                    .accessibility_label(label.clone())
                    .min_w_0()
                    .max_w(px(CRUMB_MAX))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(PILL)
                    .text_color(colors.muted)
                    .hover(|style| style.bg(colors.hover_overlay).text_color(colors.text))
                    .on_click(cx.listener(move |this, _, window, cx| open(this, window, cx)))
                    .child(face)
                    .hinted(Hint::label(label), None)
                    .into_any_element(),
                None => div()
                    .id(("crumb", index))
                    .debug_selector(|| "crumb-current".into())
                    .min_w_0()
                    .max_w(px(CRUMB_MAX))
                    .px(px(8.))
                    .py(px(4.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(face)
                    .hinted(Hint::label(label), None)
                    .into_any_element(),
            });
        }
        if hidden > 0 {
            let menu = row_menu(
                "crumbs-hidden",
                t(cx, "chart.hiddenCrumbs"),
                true,
                move |_| folded.iter().cloned().map(Into::into).collect(),
                cx,
            );
            items[2] = menu.into_any_element();
        }
        let measured = cx.weak_entity();
        div()
            .id("scan-trail")
            .role(Role::Navigation)
            .aria_label(t(cx, "scan.scope"))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                let width = f32::from(bounds.size.width);
                let changed = measured
                    .upgrade()
                    .is_some_and(|this| (this.read(cx).trail_width - width).abs() > 0.5);
                if changed {
                    let measured = measured.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = measured.update(cx, |this, cx| {
                            this.trail_width = width;
                            cx.notify();
                        });
                    });
                }
            })
            .flex_row_dir(cx)
            .items_center()
            .gap(px(CRUMB_GAP))
            .children(items)
    }

    fn toolbar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let has_children = self
            .shown
            .as_ref()
            .is_some_and(|shown| !shown.children.is_empty());
        let views = [
            (View::Sunburst, "chart.sunburst"),
            (View::Treemap, "chart.treemap"),
            (View::Table, "chart.tableView"),
            (View::Columns, "chart.columnsView"),
        ]
        .map(|(view, key)| Segment::new(view, t(cx, key)));
        let panes = [
            (Pane::Items, "extensions.itemsTab"),
            (Pane::Types, "extensions.typesTab"),
        ]
        .map(|(pane, key)| Segment::new(pane, t(cx, key)));
        let (on_view, on_pane) = (this.clone(), this.clone());
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .mb(px(12.))
            .children(self.can_step_up().then(|| {
                IconButton::new("step-up", "arrow-up-bold", t(cx, "chart.backToParent"))
                    .on_click(cx.listener(|this, _, window, cx| this.step_up(window, cx)))
            }))
            .child(self.trail(window, cx))
            .children((self.focus_id().is_some() && !self.hidden_open).then(|| {
                IconButton::new("search-here", "magnifying-glass-bold", t(cx, "search.here"))
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.search_here(cx)))
            }))
            .when(has_children && !self.is_list(), |row| {
                row.child(
                    IconButton::new("export-png", "camera-bold", t(cx, "chart.exportPng"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.export_picture(window, cx);
                        })),
                )
            })
            .child(self.display_options(cx))
            .child(
                SegmentedControl::new(
                    "chart-type",
                    t(cx, "chart.chartType"),
                    self.prefs.view,
                    views,
                    move |view, window, cx| {
                        on_view.update(cx, |this, cx| this.set_view(view, window, cx));
                    },
                )
                .in_toolbar(),
            )
            .child(
                SegmentedControl::new(
                    "list-pane",
                    t(cx, "extensions.paneToggle"),
                    self.pane,
                    panes,
                    move |pane, window, cx| {
                        on_pane.update(cx, |this, cx| this.set_pane(pane, window, cx));
                    },
                )
                .in_toolbar(),
            )
    }

    fn display_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let marked = self.prefs.metric != Metric::Allocated
            || (!self.is_list() && (self.lens(cx) != Lens::Structure || self.prefs.depth != 4));
        let this = cx.weak_entity();
        popover_button(
            "display-options",
            "sliders-horizontal-bold",
            t(cx, "chart.displayOptions"),
            marked,
            (gpui::Anchor::TopRight, 248.),
            move |_, cx| match this.upgrade() {
                Some(this) => option_fields(&this, cx),
                None => div().into_any_element(),
            },
            cx,
        )
    }

    fn export_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .shown
            .as_ref()
            .map_or("", |shown| short_name(&shown.name));
        let kind = if self.prefs.view == View::Treemap {
            "treemap"
        } else {
            "sunburst"
        };
        let name = format!("{}-{kind}.png", picture_stem(name));
        let svg = self.chart.update(cx, |chart, cx| chart.picture(window, cx));
        let ground = gpui::Rgba::from(tokens(cx).surface);
        let picked = pick_new(&name, cx);
        let renderer = cx.svg_renderer();
        let slot: Option<SharedString> = Some("scan.chart-export".into());
        cx.spawn(async move |this, cx| {
            let saved = async {
                let Some(path) = picked.await? else {
                    return Ok(None);
                };
                let to = path.clone();
                let written = cx.background_spawn(async move {
                    let image = renderer
                        .render_single_frame(svg.as_bytes(), 2.)
                        .map_err(|error| error.to_string())?;
                    write_png(&image, ground, &to)
                });
                Ok(Some((path, written.await?)))
            };
            let saved: Result<Option<(std::path::PathBuf, u64)>, String> = saved.await;
            let _ = this.update(cx, |this, cx| {
                let message = match saved {
                    Ok(None) => return,
                    Ok(Some((path, size))) => Message::new(FeedbackTone::Success)
                        .title(t(cx, "chart.exportPngSuccess"))
                        .text(bytes(size))
                        .action(reveal_label(cx), move |_, _| {
                            let _ = reveal_path(&path);
                        }),
                    Err(error) => failed(t(cx, "errors.generic"), error),
                };
                this.feedback
                    .update(cx, |feedback, cx| feedback.notify(slot, message, cx));
            });
        })
        .detach();
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let badge = self.matched.map(|matched| {
            let hits = self.hits.data.as_ref().filter(|_| self.pane == Pane::Items);
            match hits {
                Some(hits) if hits.truncated => t_with(
                    cx,
                    "chart.filterLargest",
                    &[
                        ("shown", &count(hits.hits.len() as u64)),
                        ("total", &count(hits.total_matched as u64)),
                    ],
                ),
                hits => {
                    let total = hits.map_or(matched, |hits| hits.total_matched as u64);
                    t_count(
                        cx,
                        "chart.filterMatches",
                        total,
                        &[("formatted", &count(total))],
                    )
                }
            }
        });
        let this = cx.entity();
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .child(
                div()
                    .flex_1()
                    .max_w(px(380.))
                    .child(SearchField::new(&self.filter, t(cx, "chart.filterLabel"))),
            )
            .children(badge.map(|badge| {
                div()
                    .text_size(FS_MICRO)
                    .text_color(tokens(cx).muted)
                    .child(badge)
            }))
            .child(div().flex_1())
            .child(sort_select(
                UiState::read(cx).list_sort.field,
                &[
                    SortField::Size,
                    SortField::Name,
                    SortField::Items,
                    SortField::Mtime,
                ],
                false,
                move |field, _, cx| {
                    this.update(cx, |this, cx| this.set_list_sort(Sort::by(field), cx));
                },
                cx,
            ))
    }

    /// What the stage says instead of an empty chart.
    fn nothing(&self, cx: &mut Context<Self>) -> EmptyState {
        let filtered = !self.expression.is_empty();
        if filtered {
            return EmptyState::new(t(cx, "chart.filterEmpty"))
                .illustration(Illustration::SearchEmpty);
        }
        let stopped = matches!(
            self.summary.status,
            ScanStatus::Failed | ScanStatus::Canceled
        );
        if !stopped && self.is_unfilled() {
            let title = if self.summary.awaits_permission {
                "scan.awaitingPermission"
            } else {
                "scan.scanning"
            };
            return EmptyState::new(t(cx, title)).busy(true);
        }
        let failed_scan = match self.summary.status {
            ScanStatus::Failed => true,
            ScanStatus::Canceled => false,
            _ => {
                return EmptyState::new(t(cx, "chart.empty")).illustration(Illustration::Clean);
            }
        };
        let this = cx.weak_entity();
        let rescan = move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |_, cx| cx.emit(ExplorerEvent::Rescan));
        };
        let again = t(
            cx,
            if self.remote {
                "connections.reconnectTitle"
            } else {
                "scan.rescan"
            },
        );
        let state = if failed_scan {
            let state = EmptyState::new(t(cx, "scan.failed"))
                .body(t(cx, &scan_failure_key(self.summary.error_code.as_deref())));
            match &self.summary.error {
                Some(error) => state.detail(error.clone()),
                None => state,
            }
        } else {
            EmptyState::new(t(cx, "scan.stoppedTitle")).body(t(cx, "scan.stoppedBody"))
        };
        let state = state.illustration(Illustration::Error);
        let denied = failed_scan
            && cfg!(target_os = "macos")
            && !self.remote
            && self.summary.error_code.as_deref() == Some("permission_denied");
        if !denied {
            return state.action(
                crate::components::Button::new("rescan", again)
                    .variant(crate::components::ButtonVariant::Primary)
                    .on_click(rescan),
            );
        }
        let feedback = self.feedback.clone();
        state
            .action(
                crate::components::Button::new("access", t(cx, "access.openSettings"))
                    .variant(crate::components::ButtonVariant::Primary)
                    .on_click(move |_, _, cx| open_privacy(&feedback, cx)),
            )
            .secondary(
                crate::components::TextButton::new("rescan", t(cx, "scan.rescan")).on_click(rescan),
            )
    }

    fn is_outcome(&self) -> bool {
        matches!(
            self.summary.status,
            ScanStatus::Failed | ScanStatus::Canceled
        ) && self.expression.is_empty()
            && self.is_empty()
    }

    fn is_empty(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| shown.children.is_empty())
    }

    fn canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(shown) = self.shown.clone() else {
            return match &self.layout.error {
                Some(error) => {
                    let this = cx.weak_entity();
                    error_state(
                        t(cx, "errors.layout"),
                        error.message.clone(),
                        cx,
                        move |_, cx| {
                            let _ = this.update(cx, |this, cx| this.refresh(cx));
                        },
                    )
                    .into_any_element()
                }
                None => sr_status(t(cx, "chart.loading")).into_any_element(),
            };
        };
        if shown.children.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.nothing(cx))
                .into_any_element();
        }
        match self.prefs.view {
            _ if self.hidden_open => self.chart.clone().into_any_element(),
            View::Table => self.table(window, cx).into_any_element(),
            View::Columns => self.columns_view(window, cx).into_any_element(),
            _ => self.chart.clone().into_any_element(),
        }
    }

    fn hint(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shows = !self.is_scanning()
            && self.is_at_root()
            && self.layout.data.is_some()
            && !UiState::read(cx).chart_hint_seen;
        let colors = tokens(cx).clone();
        let shown = gpui_base::motion::transition(
            "chart-hint",
            if shows { 1f32 } else { 0. },
            crate::components::ease(MOTION_FAST),
            window,
            cx,
        );
        (shown > 0.).then(|| {
            div()
                .opacity(shown)
                .absolute()
                .bottom(px(14.))
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(4.))
                        .ps(px(12.), cx)
                        .pe(px(4.), cx)
                        .py(px(2.))
                        .rounded(PILL)
                        .bg(colors.surface_raised)
                        .shadow(colors.shadow_raised.clone())
                        .text_size(FS_MICRO)
                        .text_color(colors.text_soft)
                        .child(t(cx, "chart.hint"))
                        .child(
                            IconButton::new("hint-close", "x-bold", t(cx, "chart.hintDismiss"))
                                .small()
                                .on_click(cx.listener(|_, _, _, cx| {
                                    UiState::change(cx, |state| state.chart_hint_seen = true);
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        })
    }

    fn legend(&self, cx: &App) -> Option<AnyElement> {
        let items = legend(self.lens(cx), is_light(cx));
        if items.is_empty() || self.is_list() || self.hidden_open {
            return None;
        }
        let colors = tokens(cx);
        Some(
            div()
                .absolute()
                .bottom(px(10.))
                .w_full()
                .px(px(12.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex_row_dir(cx)
                        .flex_wrap()
                        .justify_center()
                        .gap_x(px(12.))
                        .gap_y(px(4.))
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(PILL)
                        .bg(colors.surface.alpha(0.96))
                        .text_size(FS_MICRO)
                        .text_color(colors.text_soft)
                        .children(items.into_iter().map(|item| {
                            let color = super::explorer::tint(item.color);
                            let swatch = div().size(px(8.)).rounded(px(2.));
                            div()
                                .flex_row_dir(cx)
                                .items_center()
                                .gap(px(6.))
                                .child(if item.hatched {
                                    swatch.bg(gpui::pattern_slash(color, 1.5, 1.5))
                                } else {
                                    swatch.bg(color)
                                })
                                .child(t(cx, item.label_key))
                        })),
                )
                .into_any_element(),
        )
    }

    fn footer(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let metric = self.prefs.metric;
        let totals = &self.summary.totals;
        let whole = if metric.logical() {
            totals.logical
        } else {
            totals.allocated
        };
        let label = match (metric, self.remote) {
            (Metric::Logical, _) => "chart.logical",
            (_, true) => "chart.size",
            _ => "chart.allocated",
        };
        let figures = [
            (label, bytes(whole)),
            ("inspector.files", count(totals.files.into())),
            ("inspector.folders", count(totals.dirs.into())),
        ];
        let share = self
            .shown
            .as_ref()
            .filter(|_| !self.is_at_root() && !self.hidden_open && whole > 0)
            .map(|shown| percent(metric.of(shown) as f64 / whole as f64, 1));
        let tray = if self.is_list() || self.pane == Pane::Items || self.ext.is_some() {
            self.tray(window, cx)
        } else {
            None
        };
        div()
            .flex_none()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .gap_x(px(24.))
            .gap_y(px(8.))
            .px(px(12.))
            .py(px(8.))
            .children(figures.map(|(key, value)| {
                div()
                    .flex_row_dir(cx)
                    .items_baseline()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(t(cx, key)),
                    )
                    .child(
                        div()
                            .text_size(FS_META)
                            .font_weight(FontWeight::MEDIUM)
                            .child(value),
                    )
            }))
            .child(div().flex_1())
            .children(share.map(|share| {
                div()
                    .flex_row_dir(cx)
                    .items_baseline()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(FS_READ)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(share),
                    )
                    .child(
                        div()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(t(cx, "coverage.ofScanned")),
                    )
            }))
            .children(tray)
    }

    /// Leaves the opened remainders past the first `keep`.
    fn leave_groups(&mut self, keep: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.groups.truncate(keep);
        self.moved(window, cx);
    }
}

/// Names read as one line whatever a file system allowed in them.
fn single_line(name: &SharedString) -> SharedString {
    if name.contains(['\n', '\r']) {
        name.replace(['\n', '\r'], " ").into()
    } else {
        name.clone()
    }
}

pub(super) fn open_privacy(feedback: &Entity<crate::components::Feedback>, cx: &mut App) {
    feedback.update(cx, |_, cx| {
        call(
            cx,
            |_| crate::services::access::open_privacy_settings(),
            |feedback, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "access.openError"), error.message);
                    feedback.notify(None, message, cx);
                }
            },
        );
    });
}

pub(super) fn sort_select(
    value: SortField,
    fields: &[SortField],
    disabled: bool,
    on_change: impl Fn(SortField, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Select<SortField> {
    let options: Vec<_> = fields
        .iter()
        .map(|field| {
            let key = match field {
                SortField::Size => "inspector.size",
                SortField::Name => "inspector.sortName",
                SortField::Items => "history.files",
                SortField::Mtime => "inspector.sortMtime",
            };
            SelectOption::new(*field, t(cx, key))
        })
        .collect();
    Select::new(
        "list-sort",
        t(cx, "inspector.sort"),
        value,
        options,
        on_change,
    )
    .icon("sort-ascending-bold")
    .compact()
    .disabled(disabled)
}

/// The fields of the display options panel.
fn option_fields(this: &Entity<Explorer>, cx: &mut App) -> AnyElement {
    let explorer = this.read(cx);
    let ChartPrefs {
        view,
        depth,
        metric,
        ..
    } = explorer.prefs;
    let (lens, remote, locked) = (explorer.lens(cx), explorer.remote, explorer.is_locked());
    let field = |label: SharedString, select: AnyElement, cx: &App| {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(field_label(label, cx))
            .child(select)
    };
    let mut fields = Vec::new();
    if !is_list(view) {
        let lenses = [
            (Lens::Structure, "chart.lensStructure"),
            (Lens::Age, "chart.lensAge"),
            (Lens::Type, "chart.lensType"),
            (Lens::Reclaimable, "chart.lensReclaimable"),
        ];
        let lenses: Vec<_> = lenses
            .into_iter()
            .filter(|(lens, _)| *lens != Lens::Reclaimable || !locked)
            .map(|(lens, key)| SelectOption::new(lens, t(cx, key)))
            .collect();
        let of = this.clone();
        let pick = Select::new(
            "lens",
            t(cx, "chart.lens"),
            lens,
            lenses,
            move |lens, _, cx| {
                UiState::change(cx, |state| state.lens = lens);
                of.update(cx, |this, cx| {
                    this.rebuild(cx);
                    cx.notify();
                });
            },
        );
        fields.push(field(t(cx, "chart.lens"), pick.into_any_element(), cx));
        let label = t(cx, "chart.depth");
        let depths: Vec<_> = (2..=7u32)
            .map(|depth| SelectOption::new(depth, format!("{label} {depth}")))
            .collect();
        let of = this.clone();
        let pick = Select::new(
            "depth",
            label.clone(),
            depth,
            depths,
            move |depth, _, cx| {
                of.update(cx, |this, cx| {
                    this.change_prefs(cx, |prefs| prefs.depth = depth);
                    this.fetch(cx);
                    cx.notify();
                });
            },
        );
        fields.push(field(label, pick.into_any_element(), cx));
    }
    let allocated = if remote {
        "chart.size"
    } else {
        "chart.allocated"
    };
    let metrics = [
        (Metric::Allocated, allocated),
        (Metric::Logical, "chart.logical"),
    ]
    .map(|(metric, key)| SelectOption::new(metric, t(cx, key)));
    let of = this.clone();
    let pick = Select::new(
        "metric",
        t(cx, "chart.metric"),
        metric,
        metrics,
        move |metric, window, cx| {
            of.update(cx, |this, cx| this.set_metric(metric, window, cx));
        },
    );
    fields.push(field(t(cx, "chart.metric"), pick.into_any_element(), cx));
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(fields)
        .into_any_element()
}

/// Lays the picture over the page's own surface and saves it.
fn write_png(
    image: &gpui::RenderImage,
    ground: gpui::Rgba,
    to: &std::path::Path,
) -> Result<u64, String> {
    let size = image.size(0);
    let pixels = image.as_bytes(0).ok_or("empty picture")?;
    let over = |value: u8, alpha: u8, ground: f32| {
        // The renderer hands back premultiplied colours.
        let under = ground * 255. * (1. - f32::from(alpha) / 255.);
        (f32::from(value) + under).round().min(255.) as u8
    };
    let flat: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| {
            [
                over(pixel[2], pixel[3], ground.r),
                over(pixel[1], pixel[3], ground.g),
                over(pixel[0], pixel[3], ground.b),
            ]
        })
        .collect();
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    image::RgbImage::from_raw(width, height, flat)
        .ok_or("empty picture")?
        .save_with_format(to, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    let saved = std::fs::metadata(to).map_err(|error| error.to_string())?;
    Ok(saved.len())
}

impl Render for Explorer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let solo = (self.is_list() && !self.hidden_open) || self.is_outcome();
        let exported = Some("scan.chart-export".into());
        let exported = inline_feedback(&self.feedback, exported, FeedbackPlace::Section, cx);
        let has_bar = self.is_list() && !self.hidden_open && self.layout.data.is_some();
        let this = cx.entity();
        let reset = this.clone();
        let stage = div()
            .id("chart-stage")
            .debug_selector(|| "chart-stage".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
            .when(has_bar, |this| this.child(self.filter_bar(cx)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.canvas(window, cx))
                    .children(self.legend(cx))
                    .children(self.hint(window, cx)),
            )
            .child(self.footer(window, cx));
        div()
            .id("explorer")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.toolbar(window, cx))
            .children(exported.map(|message| div().flex_none().mb(px(8.)).child(message)))
            .child(div().flex_1().min_h_0().flex_row_dir(cx).child(stage).when(
                !solo && self.shown.is_some(),
                |body| {
                    body.child(SplitResizer::new(
                        t(cx, "inspector.resize"),
                        self.width,
                        move |width, _, cx| {
                            this.update(cx, |this, cx| this.set_width(width, cx));
                        },
                        move |_, cx| {
                            reset.update(cx, |this, cx| this.set_width(340., cx));
                        },
                    ))
                    .child(
                        div()
                            .flex_none()
                            .w(px(self.width))
                            .h_full()
                            .child(self.inspector(cx)),
                    )
                },
            ))
            .children(self.carry_layer(cx))
    }
}

impl Explorer {
    fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.width = width;
        UiState::change(cx, |state| state.inspector_width = Some(width));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_folds_its_oldest_middle_first() {
        let widths = [50.; 5];
        assert_eq!(folded_crumbs(&widths, 300.), 0);
        assert_eq!(folded_crumbs(&widths, 240.), 1);
        assert_eq!(folded_crumbs(&widths, 40.), 3);
        assert_eq!(folded_crumbs(&widths[..2], 10.), 0);
    }

    #[test]
    fn a_picture_is_named_after_the_folder() {
        assert_eq!(picture_stem("My Photos (2024)"), "My-Photos-2024");
        assert_eq!(picture_stem("/"), "dustbunny");
    }
}
