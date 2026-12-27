use super::{HoverUnless as _, JustifyDir as _, PILL, control, ease, icon, turn};
use crate::theme::{
    FS_BODY, FS_META, FS_MICRO, MOTION_FAST, MOTION_LAYOUT, RADIUS_MD, RADIUS_XS, inset_ring,
    tokens,
};
use gpui::{
    AnyElement, App, Axis, ElementId, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    RenderOnce, Role, SharedString, Styled, Transformation, Window, div, prelude::*, px,
};
use gpui_base::{CheckboxState, LayoutDirection, LogicalStyledExt as _, MotionReveal};
use std::rc::Rc;

pub(super) type ChangeHandler<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: SharedString,
    state: CheckboxState,
    warning: bool,
    disabled: bool,
    on_change: Option<ChangeHandler<bool>>,
}

impl Checkbox {
    /// `label` is the accessible name; the visible words sit beside the box.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state: if checked {
                CheckboxState::Checked
            } else {
                CheckboxState::Unchecked
            },
            warning: false,
            disabled: false,
            on_change: None,
        }
    }

    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        if indeterminate {
            self.state = CheckboxState::Indeterminate;
        }
        self
    }

    pub fn warning(mut self) -> Self {
        self.warning = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let ring = colors.focus_ring();
        let fill = if self.warning {
            colors.warning_mark
        } else {
            colors.primary_fill
        };
        let mark = match self.state {
            CheckboxState::Unchecked => None,
            CheckboxState::Checked => Some("check-bold"),
            CheckboxState::Indeterminate => Some("minus-bold"),
        };
        gpui_base::Checkbox::new(self.id)
            .state(self.state)
            .accessibility_label(self.label)
            .disabled(self.disabled)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .rounded(RADIUS_XS)
            .map(|this| match mark {
                Some(mark) => this
                    .bg(fill)
                    .when(!self.disabled, |this| {
                        this.hover(|style| style.bg(fill.blend(colors.bg.alpha(0.12))))
                    })
                    .child(icon(mark, px(11.), gpui::white())),
                None => this
                    .shadow(inset_ring(colors.muted))
                    .when(!self.disabled, |this| {
                        this.hover(|style| style.shadow(inset_ring(colors.text)))
                    }),
            })
            .focus_visible(|style| style.shadow(ring))
            .when(self.disabled, |this| this.opacity(0.45))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .when_some(self.on_change, |this, handler| {
                this.on_change(move |state, _, window, cx| {
                    handler(state == CheckboxState::Checked, window, cx)
                })
            })
    }
}

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    on_change: Option<ChangeHandler<bool>>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slide = gpui_base::motion::transition(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "thumb".into()),
            if self.checked { 1f32 } else { 0. },
            ease(MOTION_FAST),
            window,
            cx,
        );
        let colors = tokens(cx).clone();
        let ring = colors.focus_ring();
        let (ground, hover, thumb) = if self.checked {
            (
                colors.primary_fill,
                colors.primary_fill_hover,
                colors.primary_ink,
            )
        } else {
            (colors.control_bg, colors.control_bg_hover, colors.muted)
        };
        gpui_base::Switch::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .accessibility_label(self.label)
            .group("switch")
            .flex_none()
            .relative()
            .w(px(36.))
            .h(px(20.))
            .rounded(PILL)
            .bg(ground)
            .when(!self.disabled, |this| this.hover(|style| style.bg(hover)))
            .when(self.disabled, |this| this.opacity(0.55))
            .focus_visible(|style| style.shadow(ring))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .when_some(self.on_change, |this, handler| {
                this.on_change(move |checked, _, window, cx| handler(checked, window, cx))
            })
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .inset_s(px(2. + 16. * slide), cx)
                    .size(px(16.))
                    .rounded(PILL)
                    .bg(thumb)
                    .when(!self.checked && !self.disabled, |this| {
                        this.group_hover("switch", |style| style.bg(colors.text_soft))
                    }),
            )
    }
}

pub struct Segment<T> {
    pub value: T,
    pub label: SharedString,
    pub icon: Option<&'static str>,
    /// Colours the chosen segment when picking it is destructive.
    pub danger: bool,
    pub disabled: bool,
    /// A dot after the label: what it stands for is there to use.
    pub ready: bool,
}

impl<T> Segment<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            danger: false,
            disabled: false,
            ready: false,
        }
    }

    pub fn ready(mut self, ready: bool) -> Self {
        self.ready = ready;
        self
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The one exclusive choice between a few short options.
#[derive(IntoElement)]
pub struct SegmentedControl<T: Copy + PartialEq + 'static> {
    id: ElementId,
    label: SharedString,
    value: T,
    options: Vec<Segment<T>>,
    wide: bool,
    toolbar: bool,
    on_change: ChangeHandler<T>,
}

impl<T: Copy + PartialEq + 'static> SegmentedControl<T> {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: T,
        options: impl IntoIterator<Item = Segment<T>>,
        on_change: impl Fn(T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value,
            options: options.into_iter().collect(),
            wide: false,
            toolbar: false,
            on_change: Rc::new(on_change),
        }
    }

    /// Stretches the group and its segments across the row.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// The tighter padding a toolbar gives its segments.
    pub fn in_toolbar(mut self) -> Self {
        self.toolbar = true;
        self
    }
}

impl<T: Copy + PartialEq + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let ring = colors.focus_ring();
        let id = self.id.clone();
        div()
            .id(self.id)
            .role(Role::Group)
            .aria_label(self.label)
            .flex_none()
            .flex_row_dir(cx)
            .p(px(3.))
            .gap(px(2.))
            .rounded(PILL)
            .bg(colors.control_bg)
            .map(|this| {
                if self.wide {
                    this.w_full()
                } else {
                    this.self_start()
                }
            })
            .children(self.options.into_iter().enumerate().map(|(index, option)| {
                let active = option.value == self.value;
                let on_change = self.on_change.clone();
                let ink = match (active, option.danger) {
                    (true, true) => colors.negative,
                    (true, false) => colors.text,
                    _ => colors.muted,
                };
                let selector = format!("{id}-{index}");
                gpui_base::Toggle::new(index)
                    .debug_selector(move || selector)
                    .pressed(active)
                    .disabled(option.disabled)
                    .accessibility_label(option.label.clone())
                    .flex_row_dir(cx)
                    .gap(px(6.))
                    .h(px(if self.toolbar { 25. } else { 29. }))
                    .px(px(if self.toolbar { 10. } else { 12. }))
                    .rounded(PILL)
                    .whitespace_nowrap()
                    .text_size(FS_META)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .when(self.wide, |this| this.flex_1())
                    .when(active, |this| this.bg(colors.track_active))
                    .hover_unless(active || option.disabled, |style| {
                        style.bg(colors.row_hover).text_color(colors.text)
                    })
                    .when(option.disabled, |this| this.opacity(0.7))
                    .focus_visible(|style| style.shadow(ring.clone()))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_change(move |_, _, window, cx| on_change(option.value, window, cx))
                    .children(option.icon.map(|name| icon(name, px(13.), ink)))
                    .child(option.label)
                    .when(option.ready, |this| {
                        this.child(div().size(px(5.)).rounded(PILL).bg(colors.positive))
                    })
            }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TabDot {
    Warning,
    Accent,
}

pub struct TabItem<T> {
    pub value: T,
    pub label: SharedString,
    pub icon: Option<&'static str>,
    /// A count beside the label, e.g. the number of coverage issues.
    pub badge: u64,
    /// A small status dot, e.g. a denied permission or an update.
    pub dot: Option<TabDot>,
    pub disabled: bool,
}

impl<T> TabItem<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            badge: 0,
            dot: None,
            disabled: false,
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn badge(mut self, badge: u64) -> Self {
        self.badge = badge;
        self
    }

    pub fn dot(mut self, dot: Option<TabDot>) -> Self {
        self.dot = dot;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The app's tab strip: one tab stop, and arrow keys that choose as they move.
#[derive(IntoElement)]
pub struct Tabs<T: Copy + PartialEq + 'static> {
    id: ElementId,
    label: SharedString,
    items: Vec<TabItem<T>>,
    value: T,
    vertical: bool,
    on_change: ChangeHandler<T>,
}

impl<T: Copy + PartialEq + 'static> Tabs<T> {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: T,
        items: impl IntoIterator<Item = TabItem<T>>,
        on_change: impl Fn(T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: items.into_iter().collect(),
            value,
            vertical: false,
            on_change: Rc::new(on_change),
        }
    }

    /// A dialog's side navigation.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
}

/// The tab an arrow, Home or End key chooses, skipping disabled ones.
fn next_tab<T: Copy + PartialEq>(
    tabs: &[(T, bool)],
    current: T,
    key: &str,
    vertical: bool,
    rtl: bool,
) -> Option<T> {
    let enabled: Vec<T> = tabs.iter().filter(|tab| !tab.1).map(|tab| tab.0).collect();
    let at = enabled.iter().position(|value| *value == current)?;
    let len = enabled.len();
    let index = match (vertical, key) {
        (true, "down") => at + 1,
        (true, "up") => at + len - 1,
        (false, "right") if rtl => at + len - 1,
        (false, "left") if rtl => at + 1,
        (false, "right") => at + 1,
        (false, "left") => at + len - 1,
        (_, "home") => 0,
        (_, "end") => len - 1,
        _ => return None,
    };
    Some(enabled[index % len])
}

impl<T: Copy + PartialEq + 'static> RenderOnce for Tabs<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let ring = colors.focus_ring();
        let order: Vec<_> = self
            .items
            .iter()
            .map(|item| (item.value, item.disabled))
            .collect();
        let (value, vertical, choose) = (self.value, self.vertical, self.on_change.clone());
        let on_key = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let rtl = LayoutDirection::global(cx).is_rtl();
            if !event.keystroke.modifiers.modified()
                && let Some(next) = next_tab(&order, value, &event.keystroke.key, vertical, rtl)
            {
                choose(next, window, cx);
                cx.stop_propagation();
            }
        };
        let id = self.id.clone();
        let strip = gpui_base::Tabs::new(self.id)
            .axis(if vertical {
                Axis::Vertical
            } else {
                Axis::Horizontal
            })
            .map(|this| {
                if vertical {
                    this.flex().flex_col().gap(px(2.))
                } else {
                    this.flex_row_dir(cx).gap(px(4.))
                }
            })
            .children(self.items.into_iter().enumerate().map(|(index, item)| {
                let active = item.value == value;
                let on_change = self.on_change.clone();
                let ink = if active { colors.text } else { colors.muted };
                let selector = format!("{id}-{index}");
                gpui_base::Tab::new(index)
                    .debug_selector(move || selector)
                    .selected(active)
                    .disabled(item.disabled)
                    .accessibility_label(item.label.clone())
                    .flex_none()
                    .flex_row_dir(cx)
                    .when(vertical, |this| this.justify_start_dir(cx).w_full())
                    .gap(px(6.))
                    .h(px(35.))
                    .px(px(12.))
                    .rounded(PILL)
                    .whitespace_nowrap()
                    .text_size(FS_BODY)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .when(active, |this| {
                        this.bg(if vertical {
                            colors.active
                        } else {
                            colors.control_bg
                        })
                    })
                    .hover_unless(active || item.disabled, |style| {
                        style.bg(colors.row_hover).text_color(colors.text_soft)
                    })
                    .when(item.disabled, |this| this.opacity(0.45))
                    .focus_visible(|style| style.shadow(ring.clone()))
                    .on_click(move |_, window, cx| on_change(item.value, window, cx))
                    .children(item.icon.map(|name| icon(name, px(16.), ink)))
                    .child(item.label)
                    .when(item.badge > 0, |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(17.))
                                .min_w(px(17.))
                                .px(px(4.))
                                .rounded(PILL)
                                .bg(colors.warning_mark.alpha(0.16))
                                .text_size(FS_MICRO)
                                .text_color(colors.warning)
                                .child(item.badge.to_string()),
                        )
                    })
                    .children(item.dot.map(|dot| {
                        div()
                            .flex_none()
                            .size(px(6.))
                            .when(vertical, |this| this.ms(gpui::auto(), cx))
                            .rounded(PILL)
                            .bg(match dot {
                                TabDot::Warning => colors.warning_mark,
                                TabDot::Accent => colors.accent,
                            })
                    }))
            }));
        div()
            .flex_none()
            .id("tabs")
            .aria_label(self.label)
            .when(!vertical, |this| this.mb(px(16.)).overflow_x_scroll())
            .capture_key_down(on_key)
            .child(strip)
    }
}

/// The one open/closed mark beside an expandable row. A leading mark points at
/// the row and turns down; a trailing one flips over.
#[derive(IntoElement)]
pub struct DisclosureChevron {
    open: bool,
    leading: bool,
    idle: bool,
    size: f32,
}

impl DisclosureChevron {
    pub fn new(open: bool) -> Self {
        Self {
            open,
            leading: false,
            idle: false,
            size: 15.,
        }
    }

    pub fn leading(mut self) -> Self {
        self.leading = true;
        self
    }

    /// Keeps the slot but hides the mark when there is nothing to open.
    pub fn idle(mut self, idle: bool) -> Self {
        self.idle = idle;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for DisclosureChevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let turned = turn("disclosure-chevron", self.open, window, cx);
        let rtl = LayoutDirection::global(cx).is_rtl();
        let degrees = match (self.leading, rtl) {
            (true, false) => 90. * turned,
            (true, true) => 180. - 90. * turned,
            (false, _) => 180. * turned,
        };
        let name = if self.leading {
            "caret-right-bold"
        } else {
            "caret-down-bold"
        };
        icon(name, px(self.size), tokens(cx).muted)
            .with_transformation(Transformation::rotate(gpui::radians(degrees.to_radians())))
            .when(self.idle, |this| this.invisible())
    }
}

/// A region that opens and closes in place, and stays mounted while it moves.
#[derive(IntoElement)]
pub struct Collapse {
    id: ElementId,
    open: bool,
    content: AnyElement,
}

impl Collapse {
    pub fn new(id: impl Into<ElementId>, open: bool, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            open,
            content: content.into_any_element(),
        }
    }
}

impl RenderOnce for Collapse {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = gpui_base::motion::transition(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "open".into()),
            if self.open { 1f32 } else { 0. },
            ease(MOTION_LAYOUT),
            window,
            cx,
        );
        div().w_full().when(self.open || shown > 0., |this| {
            this.child(MotionReveal::new(
                self.id,
                shown.max(f32::MIN_POSITIVE),
                div().w_full().child(self.content).into_any_element(),
            ))
        })
    }
}

/// One entry of a disclosure list: a toggle row over its detail.
#[derive(IntoElement)]
pub struct DisclosureItem {
    id: SharedString,
    open: bool,
    label: SharedString,
    summary: AnyElement,
    content: Option<AnyElement>,
    on_toggle: ChangeHandler<bool>,
}

impl DisclosureItem {
    /// `label` names the toggle for assistive technology; `summary` is what it
    /// shows after the mark.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        open: bool,
        summary: impl IntoElement,
        on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open,
            label: label.into(),
            summary: summary.into_any_element(),
            content: None,
            on_toggle: Rc::new(on_toggle),
        }
    }

    /// The detail revealed under the summary; a row without one cannot open.
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl RenderOnce for DisclosureItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let expandable = self.content.is_some();
        let (open, on_toggle) = (self.open, self.on_toggle);
        div()
            .id(self.id)
            .role(Role::ListItem)
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .child(
                control("summary", None, cx)
                    .accessibility_label(self.label)
                    .w_full()
                    .flex_row_dir(cx)
                    .justify_start_dir(cx)
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .min_h(px(35.))
                    .rounded(RADIUS_MD)
                    .text_size(FS_META)
                    .line_height(gpui::relative(1.45))
                    .when(expandable, |this| this.aria_expanded(open))
                    .hover(|style| style.bg(colors.row_hover))
                    .disabled(!expandable)
                    .on_click(move |_, window, cx| on_toggle(!open, window, cx))
                    .child(
                        DisclosureChevron::new(open)
                            .leading()
                            .idle(!expandable)
                            .size(14.),
                    )
                    .child(self.summary),
            )
            .children(
                self.content
                    .map(|content| Collapse::new("detail", open, content)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Segment, SegmentedControl, TabItem, Tabs, next_tab};
    use crate::theme::{set_theme, tokens};
    use dustbunny_core::settings::Theme;
    use gpui::{
        App, Context, Hsla, IntoElement, Modifiers, Render, TestAppContext, VisualTestContext,
        Window, div, prelude::*,
    };

    struct Choices {
        tabs: bool,
        value: usize,
    }

    impl Render for Choices {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let this = cx.weak_entity();
            let choose = move |value, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.value = value;
                    cx.notify();
                });
            };
            // An underline without a colour paints in the colour of its text.
            div().size_full().underline().child(if self.tabs {
                let items = [TabItem::new(0, "First"), TabItem::new(1, "Second")];
                Tabs::new("choice", "Choice", self.value, items, choose).into_any_element()
            } else {
                let options = [Segment::new(0, "First"), Segment::new(1, "Second")];
                SegmentedControl::new("choice", "Choice", self.value, options, choose)
                    .into_any_element()
            })
        }
    }

    fn label_colors(cx: &mut VisualTestContext) -> Vec<Hsla> {
        let mut lines = cx.update(|window, _| window.painted_underlines());
        lines.sort_by(|a, b| a.bounds.origin.x.partial_cmp(&b.bounds.origin.x).unwrap());
        lines.into_iter().map(|line| line.color).collect()
    }

    fn a_choice_left_behind_mutes(tabs: bool, cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::i18n::set_locale(Some("en"), cx);
            set_theme(Theme::Dark, cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| Choices { tabs, value: 0 });
        cx.run_until_parked();
        let (text, muted) = cx.update(|_, cx| (tokens(cx).text, tokens(cx).muted));
        assert_eq!(label_colors(cx), [text, muted]);
        for (selector, expected) in [
            ("choice-1", [muted, text]),
            ("choice-0", [text, muted]),
            ("choice-1", [muted, text]),
        ] {
            let at = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.run_until_parked();
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(label_colors(cx), expected, "{selector}");
        }
    }

    #[gpui::test]
    fn a_segment_left_behind_mutes_before_the_pointer_moves(cx: &mut TestAppContext) {
        a_choice_left_behind_mutes(false, cx);
    }

    #[gpui::test]
    fn a_tab_left_behind_mutes_before_the_pointer_moves(cx: &mut TestAppContext) {
        a_choice_left_behind_mutes(true, cx);
    }

    #[test]
    fn arrow_keys_wrap_skip_disabled_tabs_and_mirror() {
        let tabs = [('a', false), ('b', true), ('c', false), ('d', false)];
        let next = |from, key, rtl| next_tab(&tabs, from, key, false, rtl);
        assert_eq!(next('a', "right", false), Some('c'));
        assert_eq!(next('a', "left", false), Some('d'));
        assert_eq!(next('a', "left", true), Some('c'));
        assert_eq!(next('d', "home", false), Some('a'));
        assert_eq!(next('a', "end", false), Some('d'));
        assert_eq!(next('a', "down", false), None);
        assert_eq!(next_tab(&tabs, 'd', "down", true, false), Some('a'));
    }
}
