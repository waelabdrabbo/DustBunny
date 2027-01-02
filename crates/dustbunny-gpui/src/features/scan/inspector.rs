//! The list beside the chart: a folder's entries, extensions, the files of
//! one extension, or the space outside the scanned files.

use super::explorer::{Explorer, Line, LineKind, Pane, line_kind, row_bytes};
use super::groups::fit_rows;
use super::selection::{Pick, Selection};
use crate::charts::lenses::type_color;
use crate::components::{
    Button, ButtonVariant, EmptyState, Hint, Hinted as _, Illustration, LoadingShape, LoadingState,
    RowMarkSize, SearchField, TextButton, context_menu, control, cut_text, dir_icon, icon,
    row_feedback, row_mark, size_figure,
};
use crate::format::{bytes, compact_path, count, ltr, percent};
use crate::i18n::{t, t_count, t_with};
use crate::services::scan::NodeRow;
use crate::state::SortField;
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, Tokens, is_light, tokens};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement as _, Role, SharedString, Stateful, Window, div, prelude::*, px,
    relative,
};
use gpui_base::{ElementExt as _, LogicalStyledExt as _, ScrollBounce};
use gpui_component::scroll::ScrollableElement as _;
use std::sync::Arc;

const ROW: f32 = 46.;
const ROW_GAP: f32 = 2.;

/// The glyph of a row: a folder, a link or a file.
pub(super) fn row_glyph(row: &NodeRow) -> &'static str {
    match row.kind {
        _ if row.is_dir => "folder-bold",
        "symlink" => "link-bold",
        _ => "file-bold",
    }
}

impl Explorer {
    /// The list keeps its own row in the tab order and answers to the pointer
    /// and the keyboard the same way in every view.
    pub(super) fn interactive(
        &self,
        element: Stateful<Div>,
        index: usize,
        line: &Line,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = line.row.id;
        let real = line_kind(id) == LineKind::Entry;
        let (row, hover) = (line.row.clone(), id);
        let selected = self.selection.ids.contains(&id);
        let element = element
            .aria_label(line.row.name.clone())
            .aria_selected(selected)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let next = if *over {
                    Some(hover)
                } else {
                    this.hovered.filter(|hovered| *hovered != hover)
                };
                if this.hovered != next && !this.is_carrying() {
                    this.hovered = next;
                    this.draw(cx);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let row = row.clone();
                    move |this, event: &MouseDownEvent, _, _| {
                        if real {
                            this.grab(&row, event);
                        }
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if real && !this.selection.ids.contains(&id) {
                        this.pick(id, Pick::Replace, cx);
                    }
                }),
            )
            .on_click(cx.listener({
                let row = row.clone();
                move |this, event: &ClickEvent, window, cx| {
                    if event.is_keyboard() || this.just_carried() {
                        return;
                    }
                    this.nav.focus(index, window, cx);
                    if event.click_count() > 1 {
                        this.enter(&row, window, cx);
                    } else {
                        this.pick(id, Pick::of(event.modifiers()), cx);
                    }
                }
            }));
        if !real {
            return element.into_any_element();
        }
        let this = cx.weak_entity();
        context_menu(element, move |cx| {
            this.upgrade()
                .map(|explorer| explorer.read(cx).menu(&this, &row, cx))
                .unwrap_or_default()
        })
        .into_any_element()
    }

    pub(super) fn pick(&mut self, id: u32, pick: Pick, cx: &mut Context<Self>) {
        if matches!(line_kind(id), LineKind::Hidden | LineKind::More) {
            return;
        }
        self.awaited = None;
        let order = self.order();
        self.selection.pick(&order, id, pick);
        self.draw(cx);
        cx.notify();
    }

    /// Opens a row: a double click or Enter.
    pub(super) fn enter(
        &mut self,
        row: &Arc<NodeRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let extension = line_kind(row.id) == LineKind::Extension;
        if self.prefs.view == super::explorer::View::Table && extension {
            self.toggle(row.id, cx);
        } else {
            self.activate(row.clone(), window, cx);
        }
    }

    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selection.ids.is_empty() {
            self.selection = Selection::default();
            self.draw(cx);
            cx.notify();
        }
    }

    /// The keys every list answers to. The list views add their own.
    pub(super) fn list_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.nav.focused(window) else {
            return;
        };
        let lines = self.lines.clone();
        let Some(line) = lines.get(current) else {
            return;
        };
        let modifiers = event.keystroke.modifiers;
        let plain = !modifiers.modified();
        match event.keystroke.key.as_str() {
            "enter" if plain => {
                let row = line.row.clone();
                self.enter(&row, window, cx);
            }
            "space" if plain => {
                let rows = self.acted(window);
                self.preview(rows, cx);
            }
            "delete" if plain => {
                let rows = self.acted(window);
                self.queue(rows, cx);
            }
            "escape" if self.is_carrying() => self.drop_carry(None, cx),
            "escape" if !self.selection.ids.is_empty() => self.clear_selection(cx),
            "a" if modifiers.secondary(cx) && self.ext.is_some() => {
                self.selection = Selection::all(&self.order());
                cx.notify();
            }
            _ => {
                let name = |index: usize| lines[index].row.name.clone();
                let next = self
                    .nav
                    .target(&event.keystroke, current, lines.len(), name);
                let Some(next) = next else {
                    return;
                };
                self.table_scroll
                    .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
                self.list_scroll.scroll_to_item(next);
                self.nav.focus(next, window, cx);
                cx.notify();
            }
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    pub(super) fn row_ground(&self, id: u32, colors: &Tokens) -> gpui::Hsla {
        if self.selection.ids.contains(&id) {
            colors.row_selected
        } else {
            gpui::transparent_black()
        }
    }

    pub(super) fn inspector(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.hidden_open {
            return self.hidden_list(cx).into_any_element();
        }
        let colors = tokens(cx).clone();
        let types = self.pane == Pane::Types && self.ext.is_none();
        let title = match &self.ext {
            Some(ext) => Self::ext_label(ext, cx),
            None if types => t(cx, "extensions.title"),
            None => t(cx, "inspector.children"),
        };
        let fields: &[SortField] = if types {
            &[SortField::Size, SortField::Items, SortField::Name]
        } else {
            &[SortField::Size, SortField::Name, SortField::Mtime]
        };
        let sort = match self.sort_field(cx) {
            _ if !self.groups.is_empty() => SortField::Size,
            field if fields.contains(&field) => field,
            _ => SortField::Size,
        };
        let this = cx.entity();
        let sorting = super::results::sort_select(
            sort,
            fields,
            false,
            move |field, window, cx| {
                this.update(cx, |this, cx| this.set_sort(field, window, cx));
            },
            cx,
        );
        let filter = if self.ext.is_some() {
            "extensions.filterFiles"
        } else if types {
            "extensions.filterPlaceholder"
        } else {
            "inspector.filterLabel"
        };
        div()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label(title.clone())
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .min_h(px(48.))
                    .px(px(12.))
                    .py(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(FS_META)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted)
                            .child(title),
                    )
                    .child(sorting),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .pb(px(8.))
                    .child(SearchField::new(&self.filter, t(cx, filter))),
            )
            .child(self.side_list(cx))
            .into_any_element()
    }

    fn is_waiting(&self) -> bool {
        let sliced = self.expression.is_empty();
        match (&self.ext, self.pane) {
            (Some(_), _) => self.files.is_waiting(),
            (_, Pane::Types) => self.entries.is_waiting() || self.layout.is_waiting(),
            _ if sliced && self.groups.is_empty() => self.layout.is_waiting(),
            _ => self.page.is_waiting(),
        }
    }

    fn side_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lines = self.lines.clone();
        let types = self.pane == Pane::Types && self.ext.is_none();
        if lines.is_empty() && (self.is_waiting() || self.is_unfilled()) {
            let label = t(cx, "inspector.loading");
            return div()
                .px(px(4.))
                .child(LoadingState::new(label, LoadingShape::CompactRows, 7))
                .into_any_element();
        }
        let filtered = !self.expression.is_empty();
        if lines.is_empty() && types {
            let filter = self.filter.clone();
            let state = EmptyState::new(t(cx, "extensions.empty"))
                .illustration(Illustration::SearchEmpty)
                .secondary(
                    TextButton::new("clear-filter", t(cx, "common.clear")).on_click(
                        move |_, window, cx| {
                            filter.update(cx, |filter, cx| filter.set_value("", window, cx));
                        },
                    ),
                );
            return state.into_any_element();
        }
        if lines.is_empty() {
            let key = match (&self.ext, filtered) {
                (Some(_), _) => "extensions.emptyFiles",
                (_, true) => "chart.filterEmpty",
                _ => "inspector.noChildren",
            };
            return div()
                .debug_selector(|| "side-empty".into())
                .px(px(8.))
                .py(px(18.))
                .text_size(FS_BODY)
                .text_color(tokens(cx).muted)
                .text_center()
                .child(t(cx, key))
                .into_any_element();
        }
        let sliced = !filtered
            && self.ext.is_none()
            && (!self.groups.is_empty() || self.sort_field(cx) == SortField::Size);
        let rows: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(index, line)| self.side_row(index, line, cx))
            .collect();
        let more = match (&self.ext, self.pane) {
            (Some(_), _) => self.files.data.as_ref().is_some_and(|page| page.has_more),
            (_, Pane::Types) => false,
            _ => !sliced && !filtered && self.page.data.as_ref().is_some_and(|page| page.has_more),
        };
        let cut = types && !sliced && self.entries.data.as_ref().is_some_and(|all| all.truncated);
        let muted = tokens(cx).muted;
        let hover = tokens(cx).row_hover;
        let measured = cx.weak_entity();
        let reserved = usize::from(self.folds_hidden());
        let list = div()
            .id("side-list")
            .debug_selector(|| "side-list".into())
            .role(Role::List)
            .size_full()
            .on_prepaint(move |bounds, window, cx| {
                let fit = fit_rows(f32::from(bounds.size.height) - 8., ROW, ROW_GAP, reserved);
                let changed = measured
                    .upgrade()
                    .is_some_and(|this| fit.is_some() && this.read(cx).fit != fit);
                if changed {
                    let measured = measured.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = measured.update(cx, |this, cx| this.set_fit(fit, cx));
                    });
                }
            })
            .flex()
            .flex_col()
            .gap(px(ROW_GAP))
            .px(px(4.))
            .pb(px(8.))
            .map(|this| {
                if sliced {
                    this.overflow_hidden()
                } else {
                    this.overflow_y_scroll().track_scroll(&self.list_scroll)
                }
            })
            .on_key_down(cx.listener(Self::list_key))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if !this.tray.contains(&event.position)
                    && !this.chart.read(cx).contains(event.position)
                {
                    this.clear_selection(cx);
                }
            }))
            .children(rows)
            .when(more, |list| {
                list.child(
                    control("show-more", None, cx)
                        .accessibility_label(t(cx, "inspector.showMore"))
                        .w_full()
                        .p(px(12.))
                        .rounded(RADIUS_SM)
                        .text_size(FS_META)
                        .text_color(muted)
                        .hover(|style| style.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| this.show_more(cx)))
                        .child(t(cx, "inspector.showMore")),
                )
            })
            .when(cut, |list| {
                list.child(
                    div()
                        .p(px(8.))
                        .text_size(FS_MICRO)
                        .text_color(muted)
                        .child(t(cx, "extensions.truncated")),
                )
            });
        if sliced {
            div().flex_1().min_h_0().child(list).into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(ScrollBounce::new("bounce", &self.list_scroll, list))
                .vertical_scrollbar(&self.list_scroll)
                .into_any_element()
        }
    }

    fn side_row(&mut self, index: usize, line: &Line, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let row = &line.row;
        let (id, kind) = (row.id, line_kind(row.id));
        let own = row_bytes(row, self.prefs.metric);
        let share = own as f64 / line.total as f64;
        let tint = match (&self.ext, kind) {
            (Some(ext), _) => {
                let kind = dustbunny_core::filetypes::classify_extension(ext);
                type_color(kind, is_light(cx))
            }
            _ => self.swatch(id, cx),
        };
        let hovered = self.hovered == Some(id);
        let selected = self.selection.ids.contains(&id);
        let queued = self.queued(cx).iter().any(|queued| queued.id == id);
        let ground = if queued {
            colors.surface.blend(colors.negative_soft.alpha(0.4))
        } else if selected {
            colors.row_selected
        } else if hovered {
            colors.surface_hover.blend(tint.alpha(0.1))
        } else if kind == LineKind::Hidden {
            colors.row_expanded
        } else {
            gpui::transparent_black()
        };
        let over = if queued {
            colors.surface_hover.blend(colors.negative_soft.alpha(0.55))
        } else if selected {
            colors.row_selected
        } else {
            colors.row_hover
        };
        let mark = match kind {
            LineKind::Extension => div()
                .size(px(10.))
                .mx(px(7.))
                .rounded_full()
                .bg(tint)
                .into_any_element(),
            LineKind::Hidden => row_mark(
                icon("warning-circle-bold", px(15.), colors.muted),
                RowMarkSize::Tile,
                cx,
            )
            .into_any_element(),
            LineKind::More => row_mark(icon("stack-bold", px(15.), tint), RowMarkSize::Tile, cx)
                .into_any_element(),
            LineKind::Entry if row.is_dir => div()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .child(icon("folder-bold", px(15.), colors.muted))
                .into_any_element(),
            LineKind::Entry => row_mark(
                icon(row_glyph(row), px(15.), colors.muted),
                RowMarkSize::Tile,
                cx,
            )
            .into_any_element(),
        };
        let name: SharedString = match kind {
            LineKind::Hidden => t(cx, "coverage.hiddenTitle"),
            _ => row.name.clone().into(),
        };
        let note = match (&self.ext, kind) {
            (Some(_), _) => Some((
                ltr(compact_path(&row.path, 48)).into(),
                ltr(&row.path).into(),
            )),
            (_, LineKind::Extension) => self.entry(id).map(|entry| {
                let files = t_count(
                    cx,
                    "extensions.fileCount",
                    entry.files,
                    &[("formatted", &count(entry.files))],
                );
                let kind = t(cx, &format!("types.{}", entry.file_type.as_str()));
                let note = SharedString::from(format!("{kind} · {files}"));
                (note.clone(), note)
            }),
            _ => None,
        };
        let caption = percent(share, 1);
        let hint = t_with(cx, "inspector.shareOfFolder", &[("percent", &caption)]);
        let opens = row.is_dir || kind != LineKind::Entry;
        let focus = self.nav.row(index, cx);
        let ring = colors.focus_ring();
        let element = div()
            .id(("side-row", id))
            .debug_selector(move || format!("side-row-{index}"))
            .track_focus(&focus)
            .role(Role::ListItem)
            .focus_visible(|style| style.shadow(ring))
            .relative()
            .flex_none()
            .h(px(ROW))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(RADIUS_SM)
            .bg(ground)
            .hover(|style| style.bg(over))
            .when(self.is_carried(id), |this| this.opacity(0.55))
            .child(mark)
            .child(
                div()
                    .when(selected, |name| {
                        name.debug_selector(move || format!("side-selected-{index}"))
                    })
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(cut_text("name", name.clone(), name).text_size(FS_META))
                    .children(note.map(|(note, full)| {
                        cut_text("note", note, full)
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                    })),
            )
            .child(div().flex_none().min_w(px(52.)).child(size_figure(
                bytes(own),
                Some(caption.into()),
                false,
                cx,
            )))
            .child(dir_icon(
                if opens {
                    "caret-right-bold"
                } else {
                    "arrow-up-right-bold"
                },
                px(if opens { 14. } else { 13. }),
                colors.muted,
                cx,
            ))
            .child(
                div()
                    .absolute()
                    .bottom(px(3.))
                    .inset_s(px(8.), cx)
                    .w(relative(0.94))
                    .h(px(2.))
                    .flex_row_dir(cx)
                    .child(
                        div()
                            .id("share")
                            .h_full()
                            .w(relative((share as f32).clamp(0.015, 1.)))
                            .rounded_full()
                            .bg(tint.opacity(if hovered || selected { 1. } else { 0.72 }))
                            .when(kind != LineKind::Hidden, |bar| {
                                bar.hinted(Hint::sentence(hint), None)
                            }),
                    ),
            );
        let message = row_feedback(&self.rows, id.to_string().into(), cx);
        let row = match kind {
            LineKind::Hidden | LineKind::More => element
                .when(kind == LineKind::Hidden, |row| {
                    row.hinted(Hint::sentence(t(cx, "coverage.hiddenHint")), None)
                })
                .on_click(cx.listener(move |this, _, window, cx| this.open(id, window, cx)))
                .into_any_element(),
            _ => self.interactive(element, index, line, cx),
        };
        match message {
            Some(message) => div()
                .flex_none()
                .flex()
                .flex_col()
                .child(row)
                .child(message)
                .into_any_element(),
            None => row,
        }
    }

    fn hidden_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let hidden = self.hidden.clone();
        let total = hidden.as_ref().map_or(0, |hidden| hidden.allocated);
        let rows = hidden
            .iter()
            .flat_map(|hidden| &hidden.children)
            .map(|row| {
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .text_size(FS_META)
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded_full()
                            .border_2()
                            .border_color(colors.muted),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                    .child(div().flex_none().child(bytes(row.allocated)))
            });
        let rows: Vec<_> = rows.collect();
        div()
            .id("hidden-inspector")
            .role(Role::Complementary)
            .aria_label(t(cx, "coverage.hiddenTitle"))
            .size_full()
            .flex()
            .flex_col()
            .rounded(RADIUS_MD)
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .min_h(px(48.))
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(t(cx, "coverage.hiddenTitle")),
                    )
                    .child(bytes(total)),
            )
            .child(
                div()
                    .id("hidden-body")
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(12.))
                    .p(px(12.))
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .text_size(FS_META)
                            .text_color(colors.text_soft)
                            .child(t(cx, "coverage.hiddenHint")),
                    )
                    .child(div().w_full().flex().flex_col().gap(px(8.)).children(rows))
                    .child(
                        Button::new("hidden-back", t(cx, "chart.backToParent"))
                            .variant(ButtonVariant::Subtle)
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.step_up(window, cx);
                            })),
                    ),
            )
    }
}
