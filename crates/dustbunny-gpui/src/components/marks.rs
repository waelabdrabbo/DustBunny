use super::{PILL, ease, icon, spinner};
use crate::theme::{
    FS_BODY, FS_CARD, FS_META, FS_MICRO, FS_READ, FS_SECTION, MOTION_BASE, MOTION_FAST, RADIUS_MD,
    RADIUS_XS, tokens,
};
use gpui::{
    AnyElement, App, BoxShadow, Div, ElementId, FontWeight, Hsla, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, Stateful, Styled, Window, div, point, prelude::*, px, relative,
};
use gpui_base::{LogicalStyledExt as _, motion::Transition};
use std::time::Duration;

/// Between medium and semibold, for the figures a row or panel leads with.
pub(super) const FIGURE_WEIGHT: FontWeight = FontWeight(550.);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TagTone {
    #[default]
    Neutral,
    Quiet,
    Warning,
    Danger,
    Live,
}

/// A short status word; the tone carries meaning only beside its label.
pub fn tag(label: impl Into<SharedString>, tone: TagTone, cx: &App) -> Div {
    let colors = tokens(cx);
    let (ground, ink) = match tone {
        TagTone::Neutral => (colors.control_bg, colors.text_soft),
        TagTone::Quiet => (colors.control_bg, colors.muted),
        TagTone::Warning => (colors.warning_mark.alpha(0.14), colors.warning),
        TagTone::Danger => (colors.negative.alpha(0.13), colors.negative),
        TagTone::Live => (colors.positive.alpha(0.13), colors.positive),
    };
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(4.))
        .h(px(22.))
        .px(px(10.))
        .rounded(PILL)
        .whitespace_nowrap()
        .bg(ground)
        .text_size(FS_MICRO)
        .text_color(ink)
        .child(label.into())
}

/// A pill holding a short fact.
pub fn chip(cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(10.))
        .rounded(PILL)
        .whitespace_nowrap()
        .bg(colors.surface_sunken)
        .text_size(FS_MICRO)
        .text_color(colors.text_soft)
}

/// One key, drawn as a keycap.
pub fn kbd(key: impl Into<SharedString>, cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(20.))
        .min_w(px(19.))
        .px(px(6.))
        .rounded(RADIUS_XS)
        .bg(colors.control_bg)
        .text_size(FS_MICRO)
        .text_color(colors.muted)
        .child(key.into())
}

fn dot(color: Hsla) -> Div {
    div().flex_none().size(px(6.)).rounded(PILL).bg(color)
}

/// The dot a planned path starts with, coloured by its safety class.
pub fn safety_dot(safety: &str, cx: &App) -> Div {
    let colors = tokens(cx);
    dot(match safety {
        "safe" => colors.positive,
        "review" => colors.warning_mark,
        "risky" => colors.negative,
        _ => colors.muted,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LiveState {
    Watching,
    Paused,
    OutOfSync,
}

/// The mark a live state carries; the label beside it names the state.
pub fn live_mark(state: LiveState, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    let halo = |color: Hsla| {
        dot(color)
            .shadow(vec![BoxShadow {
                color: color.alpha(0.12),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(3.),
                inset: false,
            }])
            .into_any_element()
    };
    match state {
        LiveState::Watching => halo(colors.positive),
        LiveState::OutOfSync => halo(colors.warning_mark),
        LiveState::Paused => icon("pause-bold", px(11.), colors.muted).into_any_element(),
    }
}

/// The end-aligned figure a list row closes with: value over caption.
pub fn size_figure(
    value: impl Into<SharedString>,
    caption: Option<SharedString>,
    large: bool,
    cx: &App,
) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_none()
        .flex_col()
        .items_end()
        .when(gpui_base::LayoutDirection::global(cx).is_rtl(), |this| {
            this.items_start()
        })
        .whitespace_nowrap()
        .line_height(relative(1.3))
        .child(
            div()
                .map(|this| {
                    if large {
                        this.text_size(FS_META).font_weight(FontWeight::MEDIUM)
                    } else {
                        this.text_size(FS_MICRO).font_weight(FontWeight(450.))
                    }
                })
                .child(value.into()),
        )
        .children(caption.map(|text| {
            div()
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(text)
        }))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum RowMarkSize {
    /// No tile, for a bare icon or swatch.
    #[default]
    Bare,
    Tile,
    LargeTile,
}

/// The decorative mark a list row starts with.
pub fn row_mark(mark: impl IntoElement, size: RowMarkSize, cx: &App) -> Div {
    let tile = |size: f32| {
        div()
            .size(px(size))
            .rounded(RADIUS_XS)
            .bg(tokens(cx).control_bg)
    };
    match size {
        RowMarkSize::Bare => div(),
        RowMarkSize::Tile => tile(24.),
        RowMarkSize::LargeTile => tile(28.),
    }
    .flex()
    .flex_none()
    .items_center()
    .justify_center()
    .child(mark)
}

fn share(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0., 1.)
    } else {
        0.
    }
}

fn gauge(
    id: impl Into<ElementId>,
    role: Role,
    value: f32,
    label: SharedString,
    height: f32,
    fill: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let share = share(value);
    div()
        .id(id.into())
        .role(role)
        .aria_label(label)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .aria_numeric_value(f64::from((share * 100.).round()))
        .flex_row_dir(cx)
        .w_full()
        .h(px(height))
        .rounded(PILL)
        .overflow_hidden()
        .bg(tokens(cx).track)
        .child(div().h_full().w(relative(share)).rounded(PILL).bg(fill))
}

/// A current level from 0 to 1, as opposed to `progress_bar`, which is work
/// under way.
pub fn meter(
    id: impl Into<ElementId>,
    value: f32,
    label: impl Into<SharedString>,
    warning: bool,
    cx: &App,
) -> Stateful<Div> {
    let colors = tokens(cx);
    let fill = if warning {
        colors.warning_mark
    } else {
        colors.accent
    };
    gauge(id, Role::Meter, value, label.into(), 6., fill, cx)
}

pub fn progress_bar(
    id: impl Into<ElementId>,
    value: f32,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let accent = tokens(cx).accent;
    gauge(
        id,
        Role::ProgressIndicator,
        value,
        label.into(),
        4.,
        accent,
        cx,
    )
}

/// Fades a waiting pane in after 180 ms, so a short wait never flashes one.
pub(super) fn late_fade(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> f32 {
    gpui_base::Presence::new(id.into(), true)
        .transition(ease(MOTION_FAST).delay(Duration::from_secs_f32(MOTION_BASE)))
        .sample(window, cx)
        .progress
}

/// A wait that has no rows to sketch: a spinner and what it is waiting on.
#[derive(IntoElement)]
pub struct InlineLoading {
    label: SharedString,
    row: bool,
}

impl InlineLoading {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            row: false,
        }
    }

    /// Sits under a field or list instead of filling a pane.
    pub fn row(mut self) -> Self {
        self.row = true;
        self
    }
}

impl RenderOnce for InlineLoading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let opacity = late_fade("inline-loading", window, cx);
        let muted = tokens(cx).muted;
        div()
            .id("inline-loading")
            .role(Role::Status)
            .aria_label(self.label.clone())
            .flex_row_dir(cx)
            .items_center()
            .justify_center()
            .gap(px(10.))
            .opacity(opacity)
            .text_color(muted)
            .map(|this| {
                if self.row {
                    this.py(px(22.))
                        .px(px(18.))
                        .text_size(FS_META)
                        .child(spinner(px(16.), muted))
                } else {
                    this.py(px(56.))
                        .px(px(24.))
                        .text_size(FS_BODY)
                        .child(spinner(px(18.), muted))
                }
            })
            .child(self.label)
    }
}

/// The one section title row: heading, an optional count, trailing controls.
#[derive(IntoElement)]
pub struct SectionHeading {
    title: SharedString,
    count: Option<SharedString>,
    nested: bool,
    compact: bool,
    children: Vec<AnyElement>,
}

impl SectionHeading {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            count: None,
            nested: false,
            compact: false,
            children: Vec::new(),
        }
    }

    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }

    /// A section inside a panel, one outline level down.
    pub fn nested(mut self) -> Self {
        self.nested = true;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
}

impl ParentElement for SectionHeading {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SectionHeading {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::Name(self.title.clone());
        div()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(12.))
            .mb(px(if self.compact { 10. } else { 14. }))
            .child(
                div()
                    .id(id)
                    .role(Role::Heading)
                    .aria_level(if self.nested { 3 } else { 2 })
                    .aria_label(self.title.clone())
                    .text_size(if self.nested { FS_READ } else { FS_SECTION })
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.25))
                    .child(self.title),
            )
            .children(self.count.map(|count| {
                div()
                    .text_size(FS_MICRO)
                    .text_color(tokens(cx).muted)
                    .child(count)
            }))
            .children(self.children)
    }
}

#[derive(Clone, Default)]
pub struct Stat {
    pub label: SharedString,
    pub value: SharedString,
    /// Draws a missing or unknown value quietly.
    pub muted: bool,
    /// Colours the value when its direction means something.
    pub ink: Option<Hsla>,
    /// A quiet line under the value, e.g. what it changed from.
    pub caption: Option<SharedString>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatLayout {
    /// Label and value on one line, two to a row.
    Rows,
    /// A large figure under its label.
    Figures,
    /// A few totals side by side in one box.
    Band,
}

/// A labelled set of figures.
pub fn stat_list(items: impl IntoIterator<Item = Stat>, layout: StatLayout, cx: &App) -> Div {
    let colors = tokens(cx);
    let cells: Vec<_> = items
        .into_iter()
        .map(|stat| {
            let caption = stat.caption.map(|text| {
                div()
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(text)
            });
            let label = div().text_color(colors.muted).child(stat.label);
            let value = div()
                .when_some(stat.ink, |this, ink| this.text_color(ink))
                .when(stat.muted, |this| this.text_color(colors.muted))
                .child(stat.value);
            match layout {
                StatLayout::Rows => div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .py(px(6.))
                    .child(label.text_size(FS_META))
                    .child(value.text_size(FS_BODY)),
                StatLayout::Figures => div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(label.text_size(FS_MICRO))
                    .child(if stat.muted {
                        value.text_size(FS_META)
                    } else {
                        value.text_size(FS_SECTION).font_weight(FIGURE_WEIGHT)
                    }),
                StatLayout::Band => div()
                    .flex_1()
                    .min_w_0()
                    .child(label.text_size(FS_META))
                    .child(value.mt(px(2.)).text_size(FS_CARD)),
            }
            .children(caption)
        })
        .collect();
    match layout {
        StatLayout::Rows => div().grid().grid_cols(2).gap_x(px(36.)),
        StatLayout::Figures => div().flex_row_dir(cx).flex_wrap().gap(px(16.)),
        StatLayout::Band => div()
            .flex_row_dir(cx)
            .gap(px(12.))
            .p(px(12.))
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken),
    }
    .children(cells.into_iter().map(|cell| {
        if layout == StatLayout::Figures {
            cell.flex_1().min_w(px(120.))
        } else {
            cell
        }
    }))
}

/// Announces a change that shows nowhere else.
pub fn sr_status(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .id("sr-status")
        .role(Role::Status)
        .aria_label(text)
        .absolute()
        .size(px(1.))
        .overflow_hidden()
}

/// Turns the disclosure mark: 0 when closed, 1 when open.
pub(super) fn turn(id: impl Into<ElementId>, open: bool, window: &mut Window, cx: &mut App) -> f32 {
    let policy: Transition = super::ease_out(crate::theme::MOTION_LAYOUT);
    gpui_base::motion::transition(id.into(), if open { 1f32 } else { 0. }, policy, window, cx)
}
