use crate::theme::{FS_BODY, FS_META, MOTION_FAST, RADIUS_SM, tokens, ui_font};
use gpui::{
    AnyView, App, Bounds, Entity, FocusHandle, FontWeight, Global, Hsla, MouseButton, Pixels,
    Render, SharedString, WeakEntity, Window, WindowId, div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_base::{
    ElementExt as _, Placement, TooltipDefaults, TooltipOverlay, TooltipRequest,
    animation::EffectTransition,
};
use std::{cell::Cell, collections::HashMap, rc::Rc, time::Duration};

/// What a hint says: a name, the full text of a shortened value, a sentence.
#[derive(Clone, Default)]
pub struct Hint {
    pub label: Option<SharedString>,
    pub value: Option<SharedString>,
    pub hint: Option<SharedString>,
    /// A colour key: swatch, name and figure on each line.
    pub key: Vec<(Hsla, SharedString, SharedString)>,
    /// Named readings, one to a line.
    pub rows: Vec<(SharedString, SharedString)>,
}

impl Hint {
    pub fn label(text: impl Into<SharedString>) -> Self {
        Self {
            label: Some(text.into()),
            ..Self::default()
        }
    }

    pub fn value(text: impl Into<SharedString>) -> Self {
        Self {
            value: Some(text.into()),
            ..Self::default()
        }
    }

    pub fn sentence(text: impl Into<SharedString>) -> Self {
        Self {
            hint: Some(text.into()),
            ..Self::default()
        }
    }
}

impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx);
        div()
            .debug_selector(|| "hint".into())
            .font(ui_font(cx))
            .flex()
            .flex_col()
            .gap(px(2.))
            .max_w(px(420.))
            .px(px(10.))
            .py(px(6.))
            .rounded(RADIUS_SM)
            .bg(colors.surface_raised)
            .shadow(colors.shadow_dialog.clone())
            .line_height(relative(1.45))
            .text_color(colors.text)
            .children(self.label.clone().map(|text| {
                div()
                    .text_size(FS_META)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.text_soft)
                    .child(text)
            }))
            .children(
                self.value
                    .clone()
                    .map(|text| div().text_size(FS_META).child(text)),
            )
            .children(
                self.hint
                    .clone()
                    .map(|text| div().text_size(FS_BODY).child(text)),
            )
            .children(self.key.iter().cloned().map(|(color, name, figure)| {
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .text_size(FS_META)
                    .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
                    .child(div().flex_1().child(name))
                    .child(div().text_color(colors.muted).child(figure))
            }))
            .children(self.rows.iter().cloned().map(|(name, reading)| {
                div()
                    .flex_row_dir(cx)
                    .items_baseline()
                    .justify_between()
                    .gap(px(16.))
                    .min_w(px(220.))
                    .py(px(2.))
                    .text_size(FS_META)
                    .child(div().flex_none().text_color(colors.muted).child(name))
                    .child(div().font_weight(FontWeight::MEDIUM).child(reading))
            }))
    }
}

#[derive(Default)]
struct Layers(HashMap<WindowId, WeakEntity<TooltipLayer>>);

impl Global for Layers {}

/// Draws a window's hints; its root view holds one.
pub struct TooltipLayer {
    overlay: Entity<TooltipOverlay>,
    /// Tells a trigger that left the screen under a resting pointer.
    trigger: Option<std::rc::Weak<Cell<Trigger>>>,
}

#[derive(Clone, Copy, Default)]
struct Trigger {
    bounds: Bounds<Pixels>,
    focused: bool,
}

impl TooltipLayer {
    pub fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        TooltipDefaults::new()
            .with_show_delay(Duration::from_millis(300))
            .install(cx);
        let this = cx.weak_entity();
        cx.default_global::<Layers>()
            .0
            .insert(window.window_handle().window_id(), this);
        let overlay = cx.new(|_| {
            TooltipOverlay::new().render_with(|view, _, _, _| {
                EffectTransition::new(Duration::from_secs_f32(MOTION_FAST))
                    .fade(0., 1.)
                    .apply(div().child(view), "tooltip")
                    .into_any_element()
            })
        });
        Self {
            overlay,
            trigger: None,
        }
    }

    fn update(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Self, &mut Window, &mut App)) {
        let layer = cx
            .try_global::<Layers>()
            .and_then(|layers| layers.0.get(&window.window_handle().window_id()))
            .and_then(WeakEntity::upgrade);
        if let Some(layer) = layer {
            layer.update(cx, |layer, cx| f(layer, window, cx));
        }
    }

    fn show(trigger: &Rc<Cell<Trigger>>, hint: Hint, window: &mut Window, cx: &mut App) {
        Self::update(window, cx, |layer, window, cx| {
            layer.trigger = Some(Rc::downgrade(trigger));
            let request = TooltipRequest::new(trigger.get().bounds, move |_, cx| -> AnyView {
                cx.new(|_| hint.clone()).into()
            })
            .with_placement(Placement::Bottom)
            .with_offset(px(8.));
            layer
                .overlay
                .update(cx, |overlay, cx| overlay.request_show(request, window, cx));
        });
    }

    fn hide(trigger: &Rc<Cell<Trigger>>, at_once: bool, window: &mut Window, cx: &mut App) {
        Self::update(window, cx, |layer, window, cx| {
            if !layer
                .trigger
                .as_ref()
                .is_some_and(|current| current.ptr_eq(&Rc::downgrade(trigger)))
            {
                return;
            }
            layer.overlay.update(cx, |overlay, cx| {
                if at_once {
                    overlay.hide(cx);
                } else {
                    overlay.request_hide(window, cx);
                }
            });
        });
    }
}

impl Render for TooltipLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .trigger
            .take_if(|trigger| trigger.strong_count() == 0)
            .is_some()
        {
            self.overlay.update(cx, |overlay, cx| overlay.hide(cx));
        }
        self.overlay.clone()
    }
}

pub trait Hinted: StatefulInteractiveElement + ParentElement + Sized {
    /// Explains the element on hover, and on keyboard focus of `focus`.
    fn hinted(self, hint: Hint, focus: Option<&FocusHandle>) -> Self {
        let trigger = Rc::new(Cell::new(None::<Rc<Cell<Trigger>>>));
        let current = move |trigger: &Cell<Option<Rc<Cell<Trigger>>>>| {
            let held = trigger.take();
            trigger.set(held.clone());
            held
        };
        let focus = focus.cloned();
        let (painted, hovered, pressed) = (trigger.clone(), trigger.clone(), trigger);
        let focus_hint = hint.clone();
        self.on_prepaint(move |bounds, window, cx| {
            let state = window.with_global_id("hint".into(), |id, window| {
                window.with_element_state(id, |state: Option<Rc<Cell<Trigger>>>, _| {
                    let state = state.unwrap_or_default();
                    (state.clone(), state)
                })
            });
            painted.set(Some(state.clone()));
            let last = state.get();
            let focused = window.last_input_was_keyboard()
                && focus.is_some_and(|focus| focus.is_focused(window));
            state.set(Trigger { bounds, focused });
            if last.focused != focused {
                window.defer(cx, move |window, cx| {
                    if focused {
                        TooltipLayer::show(&state, focus_hint, window, cx);
                    } else {
                        TooltipLayer::hide(&state, true, window, cx);
                    }
                });
            } else if last.bounds != bounds && last.bounds != Bounds::default() {
                window.defer(cx, move |window, cx| {
                    TooltipLayer::hide(&state, true, window, cx);
                });
            }
        })
        .on_hover(move |over, window, cx| {
            let Some(state) = current(&hovered) else {
                return;
            };
            if *over {
                TooltipLayer::show(&state, hint.clone(), window, cx);
            } else {
                TooltipLayer::hide(&state, false, window, cx);
            }
        })
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button == MouseButton::Left
                && let Some(state) = current(&pressed)
            {
                TooltipLayer::hide(&state, true, window, cx);
            }
        })
    }
}

impl<E: StatefulInteractiveElement + ParentElement + Sized> Hinted for E {}

/// Text that explains itself on hover and keyboard focus.
pub fn hinted_text(
    id: impl Into<gpui::ElementId>,
    text: impl IntoElement,
    hint: Hint,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let focus = window
        .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone();
    let ring = tokens(cx).focus_ring();
    div()
        .id(id)
        .track_focus(&focus)
        .focus_visible(|style| style.shadow(ring))
        .hinted(hint, Some(&focus))
        .child(text)
}
