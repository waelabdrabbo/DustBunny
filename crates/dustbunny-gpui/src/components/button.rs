use super::{ClickHandler, Hint, Hinted as _, PILL, control, icon};
use crate::i18n::t;
use crate::theme::{CONTROL_MD, CONTROL_SM, FS_BODY, FS_META, Tokens, tokens};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, ElementId, FocusHandle, FontWeight,
    Hsla, IntoElement, Pixels, RenderOnce, SharedString, StyleRefinement, Styled, Task,
    Transformation, Window, percentage, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const BUSY_SHOW_DELAY: Duration = Duration::from_millis(300);
pub const BUSY_MIN_VISIBLE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct DelayedBusy {
    shown: bool,
    shown_at: Option<Instant>,
    pending: Option<Task<()>>,
}

/// Whether a wait is long enough to show: false for work that ends within
/// 300 ms, and once true it stays true for at least 500 ms so it never blinks.
pub fn delayed_busy(
    id: impl Into<ElementId>,
    active: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let state = window.use_keyed_state(
        ElementId::NamedChild(std::sync::Arc::new(id.into()), "busy".into()),
        cx,
        |_, _| DelayedBusy::default(),
    );
    state.update(cx, |state, cx| {
        if state.shown == active {
            state.pending = None;
        } else if state.pending.is_none() {
            let wait = match state.shown_at {
                Some(at) if state.shown => {
                    let now = cx.background_executor().now();
                    BUSY_MIN_VISIBLE.saturating_sub(now.saturating_duration_since(at))
                }
                _ => BUSY_SHOW_DELAY,
            };
            state.pending = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |state, cx| {
                    state.shown = !state.shown;
                    state.shown_at = Some(cx.background_executor().now());
                    state.pending = None;
                    cx.notify();
                });
            }));
        }
        state.shown
    })
}

/// The one busy mark. It is decorative, so the text beside it names the wait.
pub fn spinner(size: impl Into<Pixels>, color: Hsla) -> AnyElement {
    icon("circle-notch-bold", size, color)
        .with_animation(
            "spin",
            Animation::new(Duration::from_millis(900)).repeat(),
            |mark, turn| mark.with_transformation(Transformation::rotate(percentage(turn))),
        )
        .into_any_element()
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Default,
    Primary,
    Ghost,
    Subtle,
    Danger,
    DangerGhost,
}

/// The action control for anything that keeps its words on screen. An action
/// its icon already explains is an `IconButton`.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    name: Option<SharedString>,
    variant: ButtonVariant,
    small: bool,
    disabled: bool,
    loading: bool,
    focus: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            name: None,
            variant: ButtonVariant::Default,
            small: false,
            disabled: false,
            loading: false,
            focus: None,
            on_click: None,
        }
    }

    /// A fuller accessible name than the words on the button.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Blocks the action at once; the spinner and dimmed state wait until the
    /// work is long enough to notice.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// Resting ground and ink, then the same under the pointer.
fn button_colors(variant: ButtonVariant, colors: &Tokens) -> [Hsla; 4] {
    let clear = gpui::transparent_black();
    match variant {
        ButtonVariant::Default => [
            colors.control_bg,
            colors.text,
            colors.control_bg_hover,
            colors.text,
        ],
        ButtonVariant::Primary => [
            colors.primary_fill,
            colors.primary_ink,
            colors.primary_fill_hover,
            colors.primary_ink,
        ],
        ButtonVariant::Ghost => [clear, colors.text_soft, colors.hover_overlay, colors.text],
        ButtonVariant::Subtle => [clear, colors.muted, colors.hover_overlay, colors.text],
        ButtonVariant::Danger => [
            colors.negative,
            colors.negative_ink,
            colors.negative_strong,
            colors.negative_ink,
        ],
        ButtonVariant::DangerGhost => [
            clear,
            colors.negative,
            colors.negative_soft,
            colors.negative,
        ],
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let busy = delayed_busy(self.id.clone(), self.loading, window, cx);
        let disabled = self.disabled || busy;
        let colors = tokens(cx).clone();
        let [ground, ink, hover_ground, hover_ink] = button_colors(self.variant, &colors);
        let filled = matches!(
            self.variant,
            ButtonVariant::Primary | ButtonVariant::Danger | ButtonVariant::Default
        );
        let loading = self.loading;
        let selector = self.id.clone();
        control(self.id, self.focus.as_ref(), cx)
            .debug_selector(move || selector.to_string())
            .accessibility_label(self.name.unwrap_or_else(|| self.label.clone()))
            .flex_row_dir(cx)
            .gap(px(6.))
            .rounded(PILL)
            .whitespace_nowrap()
            .font_weight(FontWeight::MEDIUM)
            .map(|this| {
                if self.small {
                    this.h(CONTROL_SM).px(px(12.)).text_size(FS_META)
                } else {
                    this.h(CONTROL_MD).px(px(14.)).text_size(FS_BODY)
                }
            })
            .bg(ground)
            .text_color(ink)
            .when(
                self.variant == ButtonVariant::Primary && !disabled,
                |this| this.shadow(colors.shadow_control.clone()),
            )
            .hover(|style| style.bg(hover_ground).text_color(hover_ink))
            .active(|style| style.opacity(0.88))
            .styles(|styles| {
                styles.disabled(|style| {
                    style
                        .text_color(colors.muted)
                        .opacity(0.6)
                        .when(filled, |style| style.bg(colors.control_bg))
                })
            })
            .disabled(disabled)
            .when_some(self.on_click, |this, handler| {
                this.on_click(move |event, window, cx| {
                    if !loading {
                        handler(event, window, cx);
                    }
                })
            })
            .when(busy, |this| {
                this.child(spinner(
                    if self.small { px(13.) } else { px(14.) },
                    colors.muted,
                ))
            })
            .child(self.label)
    }
}

/// The one "try again" control: the page-level rank is primary, an in-pane
/// retry stays quiet.
pub fn retry_action(id: impl Into<ElementId>, primary: bool, cx: &App) -> Button {
    let button = Button::new(id, t(cx, "common.retry"));
    if primary {
        button.variant(ButtonVariant::Primary)
    } else {
        button.variant(ButtonVariant::Subtle).small()
    }
}

/// A round control for a single icon. Its label is the accessible name and the
/// hint shown on hover and keyboard focus.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: &'static str,
    label: SharedString,
    small: bool,
    danger: bool,
    disabled: bool,
    hinted: bool,
    selected: bool,
    focus: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            small: false,
            danger: false,
            disabled: false,
            hinted: true,
            selected: false,
            focus: None,
            on_click: None,
        }
    }

    pub fn small(mut self) -> Self {
        self.small = true;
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

    /// Set to false when a surrounding hint already explains the control.
    pub fn tooltip(mut self, hinted: bool) -> Self {
        self.hinted = hinted;
        self
    }

    /// Draws the control as holding something open.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.selected = expanded;
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// The round face an icon button and a menu trigger share.
pub(super) fn icon_face(
    button: gpui_base::Button,
    glyph: &'static str,
    small: bool,
    danger: bool,
    cx: &App,
) -> gpui_base::Button {
    let colors = tokens(cx).clone();
    let (size, mark) = if small {
        (CONTROL_SM, px(14.))
    } else {
        (CONTROL_MD, px(16.))
    };
    let (ground, ink) = if danger {
        (colors.negative_soft, colors.negative)
    } else {
        (colors.hover_overlay, colors.text)
    };
    button
        .group("icon-button")
        .size(size)
        .rounded(PILL)
        .hover(|style| style.bg(ground))
        .active(|style| style.bg(colors.press_overlay))
        .styles(|styles| {
            styles
                .selected(|style| style.bg(colors.control_bg_hover))
                .disabled(|style| style.opacity(0.7))
        })
        .child(
            if glyph.starts_with("arrow") || glyph.starts_with("caret") {
                super::dir_icon(glyph, mark, colors.muted, cx)
            } else {
                icon(glyph, mark, colors.muted)
            }
            .group_hover("icon-button", |style| style.text_color(ink)),
        )
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let selector = self.id.clone();
        icon_face(
            control(self.id, Some(&focus), cx).debug_selector(move || selector.to_string()),
            self.icon,
            self.small,
            self.danger,
            cx,
        )
        .accessibility_label(self.label.clone())
        .selected(self.selected)
        .disabled(self.disabled)
        .when_some(self.on_click, |this, handler| {
            this.on_click(move |event, window, cx| handler(event, window, cx))
        })
        .when(self.hinted, |this| {
            this.hinted(Hint::label(self.label), Some(&focus))
        })
    }
}

/// A quiet action inside running text or beside a stronger one.
#[derive(IntoElement)]
pub struct TextButton {
    id: ElementId,
    label: SharedString,
    disabled: bool,
    toast: bool,
    style: StyleRefinement,
    on_click: Option<ClickHandler>,
}

impl TextButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            disabled: false,
            toast: false,
            style: StyleRefinement::default(),
            on_click: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The colours the button takes on the dark success pill.
    pub(super) fn on_toast(mut self) -> Self {
        self.toast = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for TextButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for TextButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let (ink, hover_ground, hover_ink) = if self.toast {
            (colors.toast_action, colors.toast_hover, colors.toast_text)
        } else {
            (colors.text_soft, colors.hover_overlay, colors.text)
        };
        let mut button = control(self.id, None, cx)
            .accessibility_label(self.label.clone())
            .h(px(26.))
            .px(px(10.))
            .rounded(PILL)
            .whitespace_nowrap()
            .text_size(FS_META)
            .text_color(ink)
            .hover(|style| style.bg(hover_ground).text_color(hover_ink))
            .active(|style| style.bg(colors.press_overlay))
            .styles(|styles| styles.disabled(|style| style.text_color(colors.muted).opacity(0.7)))
            .disabled(self.disabled)
            .when_some(self.on_click, |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(self.label);
        gpui::Refineable::refine(button.style(), &self.style);
        button
    }
}

/// A pill that runs a quick action, e.g. a suggested search.
pub fn chip_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let colors = tokens(cx).clone();
    let label = label.into();
    control(id, None, cx)
        .accessibility_label(label.clone())
        .h(px(24.))
        .px(px(10.))
        .rounded(PILL)
        .bg(colors.control_bg)
        .text_size(crate::theme::FS_MICRO)
        .text_color(colors.text_soft)
        .hover(|style| style.bg(colors.control_bg_hover).text_color(colors.text))
        .on_click(on_click)
        .child(label)
}
