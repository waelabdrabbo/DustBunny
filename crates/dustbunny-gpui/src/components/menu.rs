use super::{Hint, Hinted as _, PILL, icon, icon_face};
use crate::theme::{CONTROL_MD, CONTROL_SM, FS_BODY, FS_META, RADIUS_SM, tokens};
use gpui::{
    Anchor, App, Bounds, Context, ElementId, Interactivity, IntoElement, Pixels, RenderOnce, Role,
    SharedString, StyleRefinement, Styled, Window, div, prelude::*, px, relative,
};
use gpui_base::{ElementExt as _, LogicalStyledExt as _, Selectable};
use gpui_component::menu::{
    ContextMenu, ContextMenuExt as _, DropdownMenu, PopupMenu, PopupMenuItem,
};
use std::rc::Rc;

type SelectHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub enum MenuEntry {
    Separator,
    Item(MenuItem),
}

#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
    icon: Option<&'static str>,
    disabled: bool,
    danger: bool,
    on_select: SelectHandler,
}

impl MenuItem {
    pub fn new(
        label: impl Into<SharedString>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            icon: None,
            disabled: false,
            danger: false,
            on_select: Rc::new(on_select),
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        Self::Item(item)
    }
}

/// The shared rows of a row menu and a context menu.
fn fill(menu: PopupMenu, entries: &[MenuEntry]) -> PopupMenu {
    entries
        .iter()
        .fold(menu.min_w(px(200.)), |menu, entry| match entry {
            MenuEntry::Separator => menu.separator(),
            MenuEntry::Item(entry) => {
                let on_select = entry.on_select.clone();
                let MenuItem {
                    label,
                    icon: mark,
                    disabled,
                    danger,
                    ..
                } = entry.clone();
                menu.item(
                    PopupMenuItem::element(move |_, cx| {
                        let colors = tokens(cx);
                        let ink = match (disabled, danger) {
                            (true, _) => colors.muted,
                            (_, true) => colors.negative,
                            _ => colors.text,
                        };
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .h(px(35.))
                            .text_size(FS_BODY)
                            .text_color(ink)
                            .children(mark.map(|mark| icon(mark, px(15.), ink)))
                            .child(label.clone())
                    })
                    .accessibility_label(entry.label.clone())
                    .disabled(disabled)
                    .on_click(move |_, window, cx| on_select(window, cx)),
                )
            }
        })
}

/// Opens the app menu at the pointer when the row or card is right-clicked.
pub fn context_menu<E: InteractiveElement + ParentElement + Styled>(
    element: E,
    entries: impl Fn(&App) -> Vec<MenuEntry> + 'static,
) -> ContextMenu<E> {
    element.context_menu(move |menu, _, cx| fill(menu, &entries(cx)))
}

/// A menu opener. It leaves the press to the popover around it, which
/// `control` would swallow.
#[derive(IntoElement)]
struct MenuTrigger(gpui_base::Button);

impl MenuTrigger {
    fn new(id: impl Into<ElementId>, cx: &App) -> Self {
        let ring = tokens(cx).focus_ring();
        Self(
            gpui_base::Button::new(id)
                .flex_none()
                .focus_visible(|style| style.shadow(ring)),
        )
    }
}

impl Styled for MenuTrigger {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}

impl InteractiveElement for MenuTrigger {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl Selectable for MenuTrigger {
    fn selected(self, selected: bool) -> Self {
        Self(self.0.selected(selected).aria_expanded(selected))
    }

    fn is_selected(&self) -> bool {
        self.0.is_selected()
    }
}

impl DropdownMenu for MenuTrigger {}

impl RenderOnce for MenuTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

/// A row's "more actions" button: the same entries as its context menu.
pub fn row_menu(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    small: bool,
    entries: impl Fn(&App) -> Vec<MenuEntry> + 'static,
    cx: &App,
) -> impl IntoElement {
    let label = label.into();
    let MenuTrigger(button) = MenuTrigger::new(id, cx);
    let button = icon_face(button, "dots-three-bold", small, false, cx)
        .accessibility_label(label.clone())
        .hinted(Hint::label(label), None);
    MenuTrigger(button).dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
        fill(menu, &entries(cx))
    })
}

/// An icon button that opens a small panel. The dot marks choices that differ
/// from the defaults.
pub fn popover_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
    marked: bool,
    (anchor, width): (Anchor, f32),
    content: impl Fn(&mut Window, &mut App) -> gpui::AnyElement + 'static,
    cx: &App,
) -> gpui::AnyElement {
    let (id, label) = (id.into(), label.into());
    let colors = tokens(cx).clone();
    let MenuTrigger(button) = MenuTrigger::new((id.clone(), "trigger"), cx);
    let button = icon_face(button, glyph, false, false, cx)
        .relative()
        .accessibility_label(label.clone())
        .when(marked, |this| {
            this.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .right(px(6.))
                    .size(px(5.))
                    .rounded(PILL)
                    .bg(colors.accent),
            )
        })
        .hinted(Hint::label(label), None);
    gpui_component::popover::Popover::new(id)
        .anchor(anchor)
        .appearance(false)
        .trigger(MenuTrigger(button))
        .content(move |_, window, cx| {
            let colors = tokens(cx).clone();
            div()
                .w(px(width))
                .p(px(12.))
                .rounded(crate::theme::RADIUS_MD)
                .bg(colors.surface_raised)
                .shadow(colors.shadow_raised.clone())
                .text_size(FS_BODY)
                .text_color(colors.text)
                .font(crate::theme::ui_font(cx))
                .child(content(window, cx))
        })
        .into_any_element()
}

#[derive(Clone)]
pub struct SelectOption<T> {
    pub value: T,
    pub label: SharedString,
}

impl<T> SelectOption<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
        }
    }
}

/// A closed choice from a list, under the same skin as the text inputs.
#[derive(IntoElement)]
pub struct Select<T: Clone + PartialEq + 'static> {
    id: ElementId,
    label: SharedString,
    value: T,
    options: Rc<[SelectOption<T>]>,
    icon: Option<&'static str>,
    compact: bool,
    disabled: bool,
    on_change: super::toggles::ChangeHandler<T>,
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: T,
        options: impl IntoIterator<Item = SelectOption<T>>,
        on_change: impl Fn(T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value,
            options: options.into_iter().collect(),
            icon: None,
            compact: false,
            disabled: false,
            on_change: Rc::new(on_change),
        }
    }

    /// A glyph before the value that stands in for a visible field label.
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The pill a toolbar uses.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for Select<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let trigger_width = window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "width".into()),
            cx,
            |_, _| px(0.),
        );
        let current = self
            .options
            .iter()
            .find(|option| option.value == self.value)
            .map(|option| option.label.clone())
            .unwrap_or_default();
        let measured = trigger_width.clone();
        let selector = self.id.clone();
        let MenuTrigger(button) = MenuTrigger::new(self.id, cx);
        let trigger = button
            .debug_selector(move || selector.to_string())
            .role(Role::ComboBox)
            .accessibility_label(self.label)
            .aria_value(current.clone())
            .disabled(self.disabled)
            .group("select")
            .flex_row_dir(cx)
            .justify_between()
            .gap(px(8.))
            .bg(colors.control_bg)
            .text_color(colors.text)
            .hover(|style| style.bg(colors.control_bg_hover))
            .styles(|styles| {
                styles
                    .selected(|style| {
                        style
                            .bg(colors.control_bg_hover)
                            .shadow(colors.field_ring())
                    })
                    .disabled(|style| style.text_color(colors.muted).opacity(0.65))
            })
            .map(|this| {
                if self.compact {
                    this.h(CONTROL_SM)
                        .ps(px(12.), cx)
                        .pe(px(10.), cx)
                        .rounded(PILL)
                        .text_size(FS_META)
                } else {
                    this.w_full()
                        .h(CONTROL_MD)
                        .px(px(10.))
                        .rounded(RADIUS_SM)
                        .text_size(FS_BODY)
                }
            })
            .on_prepaint(move |bounds: Bounds<Pixels>, _, cx| {
                measured.update(cx, |width, _| *width = bounds.size.width);
            })
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .line_height(relative(1.45))
                    .children(self.icon.map(|name| icon(name, px(14.), colors.muted)))
                    .child(div().min_w_0().truncate().child(current)),
            )
            .child(
                icon("caret-down-bold", px(14.), colors.muted)
                    .group_hover("select", |style| style.text_color(colors.text)),
            );
        let (options, value, on_change) = (self.options, self.value, self.on_change);
        let disabled = self.disabled;
        let trigger = MenuTrigger(trigger);
        if disabled {
            return trigger.into_any_element();
        }
        trigger
            .dropdown_menu(move |menu, _, cx: &mut Context<PopupMenu>| {
                let menu = menu
                    .min_w((*trigger_width.read(cx)).max(px(132.)))
                    .max_h(px(320.))
                    .check_side(gpui_component::Side::Right);
                options.iter().fold(menu, |menu, option| {
                    let (value_of, on_change) = (option.value.clone(), on_change.clone());
                    let label = option.label.clone();
                    menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .flex_row_dir(cx)
                                .items_center()
                                .flex_1()
                                .h(px(35.))
                                .text_size(FS_BODY)
                                .child(label.clone())
                        })
                        .accessibility_label(option.label.clone())
                        .checked(option.value == value)
                        .on_click(move |_, window, cx| on_change(value_of.clone(), window, cx)),
                    )
                })
            })
            .into_any_element()
    }
}
