use super::{IconButton, PILL, icon};
use crate::i18n::t;
use crate::theme::{CONTROL_MD, CONTROL_SM, FS_BODY, FS_CARD, FS_META, RADIUS_SM, tokens};
use gpui::{
    AnyElement, App, Div, Entity, Focusable as _, IntoElement, MouseButton, ParentElement,
    RenderOnce, Role, SharedString, Styled, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{Input, InputState};

fn bare_input(state: &Entity<InputState>, label: SharedString) -> Input {
    Input::new(state).appearance(false).aria_label(label).p_0()
}

/// The app's search box: one icon slot, one clear control, one focus ring.
/// The caller owns the text and its placeholder.
#[derive(IntoElement)]
pub struct SearchField {
    state: Entity<InputState>,
    label: SharedString,
    bar: bool,
    trailing: Vec<AnyElement>,
}

impl SearchField {
    pub fn new(state: &Entity<InputState>, label: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            label: label.into(),
            bar: false,
            trailing: Vec::new(),
        }
    }

    /// The borderless band at the top of the search overlay.
    pub fn bar(mut self) -> Self {
        self.bar = true;
        self
    }
}

impl ParentElement for SearchField {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.trailing.extend(elements);
    }
}

impl RenderOnce for SearchField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let focused = self.state.focus_handle(cx).is_focused(window);
        let filled = !self.state.read(cx).value().is_empty();
        let (press, clear) = (self.state.clone(), self.state.clone());
        div()
            .id(("search-field", self.state.entity_id()))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                if !window.default_prevented() {
                    window.prevent_default();
                    press.update(cx, |state, cx| state.focus(window, cx));
                }
            })
            .map(|this| {
                if self.bar {
                    this.flex_1().min_h(CONTROL_SM)
                } else {
                    this.w_full()
                        .h(CONTROL_MD)
                        .px(px(12.))
                        .rounded(PILL)
                        .bg(colors.control_bg)
                        .when(focused, |this| this.shadow(colors.field_ring()))
                }
            })
            .child(icon(
                "magnifying-glass-bold",
                px(if self.bar { 19. } else { 14. }),
                colors.muted,
            ))
            .child(div().flex_1().min_w_0().child(
                bare_input(&self.state, self.label).text_size(if self.bar {
                    FS_CARD
                } else {
                    FS_BODY
                }),
            ))
            .children(self.trailing)
            .when(filled, |this| {
                this.child(
                    IconButton::new("clear", "x-bold", t(cx, "common.clear"))
                        .small()
                        .on_click(move |_, window, cx| {
                            clear.update(cx, |state, cx| {
                                state.set_value("", window, cx);
                                state.focus(window, cx);
                            });
                        }),
                )
            })
    }
}

/// The app's one-line form input. `label` is its accessible name.
#[derive(IntoElement)]
pub struct TextField {
    state: Entity<InputState>,
    label: SharedString,
    disabled: bool,
}

impl TextField {
    pub fn new(state: &Entity<InputState>, label: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let focused = self.state.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(CONTROL_MD)
            .px(px(10.))
            .rounded(RADIUS_SM)
            .bg(colors.control_bg)
            .when(focused, |this| this.shadow(colors.field_ring()))
            .when(self.disabled, |this| this.opacity(0.65))
            .child(
                bare_input(&self.state, self.label)
                    .disabled(self.disabled)
                    .text_size(FS_BODY),
            )
    }
}

pub fn field_label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(FS_META)
        .text_color(tokens(cx).muted)
        .child(text.into())
}

pub fn field_hint(text: impl Into<SharedString>, cx: &App) -> Div {
    field_label(text, cx)
}

/// An error under the field or list it concerns, announced when it appears.
pub fn form_error(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let text = text.into();
    div()
        .id("form-error")
        .role(Role::Alert)
        .aria_label(text.clone())
        .text_size(FS_META)
        .text_color(tokens(cx).negative)
        .child(text)
}

/// The one form row: label, control, then its hint or error.
#[derive(IntoElement)]
pub struct FormField {
    label: SharedString,
    hint: Option<SharedString>,
    error: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl FormField {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            error: None,
            children: Vec::new(),
        }
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn error(mut self, error: Option<SharedString>) -> Self {
        self.error = error;
        self
    }
}

impl ParentElement for FormField {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FormField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(field_label(self.label, cx))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .children(self.children),
            )
            .children(self.hint.map(|hint| field_hint(hint, cx)))
            .children(self.error.map(|error| form_error(error, cx)))
    }
}
