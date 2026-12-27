use super::{FIGURE_WEIGHT, PILL, field_hint, skeleton};
use crate::theme::{
    FS_BODY, FS_CARD, FS_META, FS_MICRO, FS_READ, FS_SECTION, RADIUS_LG, RADIUS_MD, RADIUS_SM,
    RADIUS_XS, tokens,
};
use gpui::{
    AnyElement, App, CursorStyle, Div, ElementId, FontWeight, IntoElement, KeyDownEvent, List,
    ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    RenderOnce, Role, SharedString, Stateful, Styled, Window, canvas, div, prelude::*, px,
    relative,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _, ScrollBounce};
use std::rc::Rc;

fn micro(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(FS_MICRO)
        .text_color(tokens(cx).muted)
        .child(text.into())
}

/// A list that bounces at its ends. A list forgets the height of rows it has not
/// drawn when its width changes, and the bounce would take that for the end, so
/// every render gives them `row` again.
pub fn bouncing_list(state: &ListState, row: Pixels, rows: List) -> impl IntoElement {
    let state = state.clone().with_uniform_item_height(row);
    ScrollBounce::new("bounce", &state, rows)
}

/// How many columns the last card takes to fill its row.
fn last_span(cards: usize, columns: usize) -> usize {
    columns - cards.saturating_sub(1) % columns
}

/// Equal cards in rows, first card at the edge the text starts from. With
/// `fill` the last card takes the rest of its row.
pub fn card_grid(columns: u16, gap: Pixels, cards: Vec<AnyElement>, fill: bool, cx: &App) -> Div {
    let last = cards.len().saturating_sub(1);
    let span = if fill {
        last_span(cards.len(), columns.into())
    } else {
        1
    };
    let rtl = gpui_base::LayoutDirection::global(cx).is_rtl();
    div()
        .grid()
        .grid_cols(columns)
        .gap(gap)
        .children(cards.into_iter().enumerate().map(|(index, card)| {
            let columns = usize::from(columns);
            let span = if index == last { span } else { 1 };
            div()
                .min_w_0()
                .flex()
                .col_span(span as u16)
                .when(rtl, |this| {
                    this.col_start((columns - index % columns - (span - 1)) as i16)
                        .row_start((index / columns + 1) as i16)
                })
                .child(card)
        }))
}

/// The side column of a rail-and-ledger page: a summary head over a picker.
pub fn rail_panel(label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let colors = tokens(cx);
    let label = label.into();
    div()
        .id(ElementId::Name(label.clone()))
        .role(Role::Complementary)
        .aria_label(label)
        .flex()
        .flex_col()
        .h_full()
        .p(px(10.))
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
}

/// The rail's summary: an eyebrow, the figure it totals, and its caption.
#[derive(IntoElement)]
pub struct RailHead {
    eyebrow: SharedString,
    value: SharedString,
    ink: Option<gpui::Hsla>,
    caption: Option<SharedString>,
    inline: bool,
    actions: Vec<AnyElement>,
    children: Vec<AnyElement>,
}

impl RailHead {
    pub fn new(eyebrow: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            eyebrow: eyebrow.into(),
            value: value.into(),
            ink: None,
            caption: None,
            inline: false,
            actions: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn caption(mut self, caption: impl Into<SharedString>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    /// Colours the figure when what it says is a state.
    pub fn ink(mut self, ink: gpui::Hsla) -> Self {
        self.ink = Some(ink);
        self
    }

    /// Sets the figure on the eyebrow's line, as a gauge reading.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// A control for the whole rail, at the end of the eyebrow's line.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl ParentElement for RailHead {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for RailHead {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let figure = div()
            .text_size(FS_SECTION)
            .font_weight(FIGURE_WEIGHT)
            .when_some(self.ink, |this, ink| this.text_color(ink))
            .child(self.value);
        let top = div()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .when(!self.actions.is_empty(), |this| this.mb(px(4.)))
                    .text_size(FS_META)
                    .text_color(tokens(cx).muted)
                    .child(self.eyebrow),
            )
            .when(!self.actions.is_empty(), |this| {
                this.mt(px(-4.)).mb(px(2.)).child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(2.))
                        .children(self.actions),
                )
            });
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(if self.inline { 6. } else { 2. }))
            .p(px(8.))
            .pb(px(12.))
            .mb(px(6.))
            .map(|this| {
                if self.inline {
                    this.child(top.child(figure))
                } else {
                    this.child(top).child(figure)
                }
            })
            .children(self.caption.map(|caption| micro(caption, cx)))
            .children(self.children)
    }
}

/// A quiet pinned footer at the base of a rail: its scope or freshness, then
/// any controls.
pub fn rail_footer(cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .justify_between()
        .gap(px(8.))
        .mt(px(8.))
        .px(px(10.))
        .py(px(8.))
        .rounded(RADIUS_SM)
        .bg(colors.surface_sunken.alpha(0.45))
        .text_size(FS_MICRO)
        .text_color(colors.muted)
        .line_height(relative(1.35))
}

/// The row of search, filters and actions that narrows a list. A band heads
/// the list with its own padding; otherwise the row sits in a header.
pub fn toolbar(band: bool, cx: &App) -> Div {
    div()
        .flex_none()
        .flex_row_dir(cx)
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .when(band, |this| {
            this.gap_x(px(12.)).gap_y(px(10.)).px(px(16.)).py(px(10.))
        })
}

/// A waiting toolbar: the search box, then the widths of the controls at its
/// end.
pub fn toolbar_skeleton(end: &[f32], cx: &App) -> Div {
    toolbar(true, cx)
        .min_h(px(52.))
        .child(skeleton(px(240.).into(), 32., cx).flex_1())
        .child(
            div()
                .flex_row_dir(cx)
                .ms(gpui::auto(), cx)
                .gap(px(8.))
                .children(end.iter().map(|width| skeleton(px(*width).into(), 28., cx))),
        )
}

/// One titled card of preferences.
#[derive(IntoElement)]
pub struct SettingsGroup {
    title: SharedString,
    footer: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl SettingsGroup {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            footer: None,
            children: Vec::new(),
        }
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
}

impl ParentElement for SettingsGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SettingsGroup {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx);
        div()
            .id(ElementId::Name(self.title.clone()))
            .role(Role::Group)
            .aria_label(self.title.clone())
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(FS_READ)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(RADIUS_MD)
                    .bg(colors.surface)
                    .shadow(colors.shadow_card.clone())
                    .children(self.children),
            )
            .children(self.footer)
    }
}

/// One preference: its name and hint, then the control that sets it.
#[derive(IntoElement)]
pub struct SettingsRow {
    title: SharedString,
    tag: Option<AnyElement>,
    subdued: bool,
    stacked: bool,
    hint: Option<SharedString>,
    note: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl SettingsRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            tag: None,
            subdued: false,
            stacked: false,
            hint: None,
            note: None,
            children: Vec::new(),
        }
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// A status word beside the name.
    pub fn tag(mut self, tag: impl IntoElement) -> Self {
        self.tag = Some(tag.into_any_element());
        self
    }

    /// Quiets the name of a preference another one turns off.
    pub fn subdued(mut self, subdued: bool) -> Self {
        self.subdued = subdued;
        self
    }

    /// Puts the children below the name instead of beside it.
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }

    /// An extra line or alert below the hint.
    pub fn note(mut self, note: impl IntoElement) -> Self {
        self.note = Some(note.into_any_element());
        self
    }
}

impl ParentElement for SettingsRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SettingsRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let title = div()
            .text_size(FS_BODY)
            .font_weight(FontWeight::MEDIUM)
            .when(self.subdued, |this| this.text_color(tokens(cx).muted))
            .child(self.title);
        let copy = div()
            .flex()
            .flex_1()
            .min_w_0()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .child(title)
                    .children(self.tag),
            )
            .children(self.hint.map(|hint| field_hint(hint, cx)))
            .children(self.note);
        div()
            .px(px(16.))
            .py(px(14.))
            .map(|this| {
                if self.stacked {
                    this.flex().flex_col().gap(px(10.))
                } else {
                    this.flex_row_dir(cx)
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                }
            })
            .child(copy)
            .children(self.children)
    }
}

/// A row's quiet actions: shown while the pointer is over the row's `group` or
/// the keyboard is on one of them.
pub fn hover_actions(
    id: impl Into<ElementId>,
    group: &'static str,
    busy: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let focus = window.use_keyed_state(id.into(), cx, |_, cx| cx.focus_handle());
    let focus = focus.read(cx).clone();
    let shown = busy || focus.contains_focused(window, cx);
    div()
        .track_focus(&focus)
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(4.))
        .opacity(if shown { 1. } else { 0. })
        .group_hover(group, |style| style.opacity(1.))
        // The row takes a click of its own.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// The tile a selected item's icon sits on in a selection summary.
pub fn selection_mark(mark: impl IntoElement, cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded(RADIUS_XS)
        .bg(colors.surface_sunken)
        .shadow(colors.shadow_control.clone())
        .child(mark)
}

/// Names what is selected: up to ten icons, the first two names, and how many
/// more there are.
pub fn selection_summary(names: &[SharedString], icons: Vec<AnyElement>, cx: &App) -> Option<Div> {
    let text = match names {
        [] => return None,
        [only] => only.clone(),
        [first, second, ..] => crate::i18n::t_with(
            cx,
            "common.selectionPair",
            &[("first", first), ("second", second)],
        ),
    };
    let extra = names.len().saturating_sub(2) as u64;
    Some(
        div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .when(!icons.is_empty(), |this| {
                this.child(
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(4.))
                        .children(icons.into_iter().take(10)),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(FS_META)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens(cx).text_soft)
                    .child(text),
            )
            .when(extra > 0, |this| {
                let count = crate::format::count(extra);
                this.child(
                    micro(
                        crate::i18n::t_with(cx, "common.selectionMore", &[("count", &count)]),
                        cx,
                    )
                    .flex_none(),
                )
            }),
    )
}

/// The one selection summary and commit row: a live count, an optional figure,
/// and the action that follows from the selection.
#[derive(IntoElement)]
pub struct SelectionBar {
    label: Option<SharedString>,
    value: Option<SharedString>,
    hint: Option<AnyElement>,
    status: Option<AnyElement>,
    sticky: bool,
    comfortable: bool,
    children: Vec<AnyElement>,
}

impl SelectionBar {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            label: None,
            value: None,
            hint: None,
            status: None,
            sticky: false,
            comfortable: false,
            children: Vec::new(),
        }
    }

    /// The quiet count beside the figure, e.g. "3 selected".
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn hint(mut self, hint: impl IntoElement) -> Self {
        self.hint = Some(hint.into_any_element());
        self
    }

    /// Live work shown in place of the figure and actions while it runs.
    pub fn status(mut self, status: Option<AnyElement>) -> Self {
        self.status = status;
        self
    }

    /// Floats over a scrolling page instead of closing a pane.
    pub fn sticky(mut self) -> Self {
        self.sticky = true;
        self
    }

    /// Stacks the count over the figure, with more room around them.
    pub fn comfortable(mut self) -> Self {
        self.comfortable = true;
        self
    }
}

impl ParentElement for SelectionBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SelectionBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let comfortable = self.comfortable;
        let has_figure = self.label.is_some() || self.value.is_some();
        let has_actions = !self.children.is_empty();
        let count = self.label.map(|label| {
            div()
                .id("selection-count")
                .role(Role::Status)
                .aria_label(label.clone())
                .map(|this| {
                    if self.sticky {
                        this.text_size(FS_META).text_color(colors.text_soft)
                    } else {
                        this.text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .when(!comfortable, |this| this.relative().top(px(-1.4)))
                    }
                })
                .child(label)
                .into_any_element()
        });
        let figure = self.value.map(|value| {
            div()
                .text_size(if comfortable { FS_SECTION } else { FS_CARD })
                .font_weight(FIGURE_WEIGHT)
                .text_color(colors.text)
                .child(value)
                .into_any_element()
        });
        let (first, second) = if comfortable {
            (count, figure)
        } else {
            (figure, count)
        };
        let bar = div().flex_none().flex_row_dir(cx).items_center();
        let bar = if comfortable {
            bar.gap(px(16.)).px(px(20.)).pt(px(16.)).pb(px(20.))
        } else {
            bar.gap(px(12.)).min_h(px(52.)).px(px(16.)).py(px(10.))
        };
        let bar = if self.sticky {
            bar.mt(px(8.))
                .py(px(8.))
                .ps(px(14.), cx)
                .pe(px(10.), cx)
                .rounded(RADIUS_LG)
                .bg(colors.surface_raised)
                .shadow(colors.shadow_soft.clone())
        } else {
            bar.rounded_b(RADIUS_MD).bg(colors.surface)
        };
        if let Some(status) = self.status {
            return bar.child(
                div()
                    .flex_row_dir(cx)
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .child(status),
            );
        }
        bar.when(has_figure, |this| {
            this.child(
                div()
                    .flex_none()
                    .map(|this| {
                        if comfortable {
                            this.flex().flex_col().gap(px(1.))
                        } else {
                            this.flex_row_dir(cx).items_baseline().gap(px(8.))
                        }
                    })
                    .children(first)
                    .children(second),
            )
        })
        .children(self.hint.map(|hint| {
            div()
                .min_w_0()
                .truncate()
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .when(comfortable, |this| this.ms(px(12.), cx))
                .when(has_figure && !has_actions, |this| this.ms(gpui::auto(), cx))
                .child(hint)
        }))
        .when(has_actions, |this| {
            this.child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .ms(gpui::auto(), cx)
                    .children(self.children),
            )
        })
    }
}

type ResetHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type ResizeHandler = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// The handle on the start edge of an end-side pane. Dragging, the arrow keys
/// and a double-click reset all set the same clamped width.
#[derive(IntoElement)]
pub struct SplitResizer {
    label: SharedString,
    width: f32,
    range: (f32, f32),
    on_change: ResizeHandler,
    on_reset: ResetHandler,
}

impl SplitResizer {
    pub fn new(
        label: impl Into<SharedString>,
        width: f32,
        on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
        on_reset: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            width,
            range: (280., 380.),
            on_change: Rc::new(on_change),
            on_reset: Rc::new(on_reset),
        }
    }

    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.range = (min, max);
        self
    }
}

/// The width a key asks for, before clamping.
fn resized(width: f32, key: &str, (min, max): (f32, f32), rtl: bool) -> Option<f32> {
    let step = if rtl { -16. } else { 16. };
    let next = match key {
        "left" => width + step,
        "right" => width - step,
        "home" => min,
        "end" => max,
        _ => return None,
    };
    Some(next.clamp(min, max))
}

impl RenderOnce for SplitResizer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let drag = window.use_keyed_state("split-drag", cx, |_, _| None::<(Pixels, f32)>);
        let rtl = LayoutDirection::global(cx).is_rtl();
        let (range, width) = (self.range, self.width);
        let (on_key, on_drag, on_reset) = (self.on_change.clone(), self.on_change, self.on_reset);
        let (press, moving) = (drag.clone(), drag.clone());
        let dragging = drag.read(cx).is_some();
        div()
            .id("split-resizer")
            .debug_selector(|| "split-resizer".into())
            .role(Role::Splitter)
            .aria_label(self.label)
            .aria_orientation(gpui::accesskit::Orientation::Vertical)
            .aria_min_numeric_value(f64::from(range.0))
            .aria_max_numeric_value(f64::from(range.1))
            .aria_numeric_value(f64::from(width.round()))
            .group("split-resizer")
            .focusable()
            .tab_index(0)
            .flex_none()
            .flex()
            .justify_center()
            .w(px(7.))
            .mx(px(10.))
            .h_full()
            .rounded(PILL)
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|style| style.bg(colors.row_hover))
            .focus_visible(|style| style.bg(colors.row_hover))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if let Some(next) = resized(width, &event.keystroke.key, range, rtl) {
                    cx.stop_propagation();
                    on_key(next, window, cx);
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    if event.click_count == 2 {
                        on_reset(window, cx);
                    } else {
                        press.update(cx, |drag, cx| {
                            *drag = Some((event.position.x, width));
                            cx.notify();
                        });
                    }
                },
            )
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .rounded(PILL)
                    .bg(colors.text.alpha(if dragging { 1. } else { 0.14 }))
                    .group_hover("split-resizer", |style| style.bg(colors.text)),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if !dragging {
                            return;
                        }
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            let Some((start, from)) =
                                phase.capture().then(|| *moving.read(cx)).flatten()
                            else {
                                return;
                            };
                            let delta = f32::from(event.position.x - start);
                            let next = from + if rtl { delta } else { -delta };
                            on_drag(next.clamp(range.0, range.1), window, cx);
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase.capture() {
                                drag.update(cx, |drag, cx| {
                                    *drag = None;
                                    cx.notify();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{bouncing_list, last_span, resized};
    use gpui::{
        Context, IntoElement, ListAlignment, ListState, Render, ScrollDelta, ScrollEvent,
        TestAppContext, TouchPhase, Window, div, list, point, prelude::*, px, size,
    };

    #[test]
    fn the_last_card_fills_its_row() {
        for (cards, columns, span) in [(8, 4, 1), (7, 4, 2), (6, 4, 3), (7, 2, 2), (7, 1, 1)] {
            assert_eq!(last_span(cards, columns), span, "{cards} in {columns}");
        }
    }

    struct Rows(ListState);

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows = list(self.0.clone(), |index, _, _| {
                let height = if index % 5 == 0 { 90. } else { 62. };
                div().h(px(height)).w_full().into_any_element()
            });
            let rows = bouncing_list(&self.0, px(62.), rows.size_full());
            div().size_full().child(rows)
        }
    }

    #[gpui::test]
    fn one_swipe_goes_past_the_rows_drawn_so_far(cx: &mut TestAppContext) {
        let rows = ListState::new(500, ListAlignment::Top, px(300.));
        let (_, cx) = cx.add_window_view(|_, _| Rows(rows.clone()));
        let swipe = |delta: f32, touch_phase| ScrollEvent {
            position: point(px(200.), px(200.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            touch_phase,
            ..ScrollEvent::default()
        };
        for (width, packets, least) in [(600., 10, 80), (700., 10, 160), (700., 100, 490)] {
            cx.simulate_resize(size(px(width), px(400.)));
            cx.run_until_parked();
            cx.simulate_event(swipe(0., TouchPhase::Started));
            cx.simulate_event(swipe(-40., TouchPhase::Moved));
            for _ in 0..packets {
                cx.simulate_event(swipe(-600., TouchPhase::Moved));
            }
            cx.simulate_event(swipe(0., TouchPhase::Ended));
            let row = rows.logical_scroll_top().item_ix;
            assert!(row >= least, "stopped at row {row}, before {least}");
        }
    }

    #[test]
    fn the_splitter_moves_by_keys_within_its_range() {
        let range = (280., 380.);
        assert_eq!(resized(300., "left", range, false), Some(316.));
        assert_eq!(resized(300., "left", range, true), Some(284.));
        assert_eq!(resized(375., "left", range, false), Some(380.));
        assert_eq!(resized(300., "home", range, false), Some(280.));
        assert_eq!(resized(300., "a", range, false), None);
    }
}
