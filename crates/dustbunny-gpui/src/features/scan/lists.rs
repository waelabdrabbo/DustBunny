//! The table and the columns a scan can be read as instead of a chart.

use super::explorer::{Explorer, Line, LineKind, Pane, View, line_kind, row_bytes};
use super::inspector::row_glyph;
use super::selection::{Pick, Selection};
use crate::components::{
    DisclosureChevron, LoadingShape, LoadingState, context_menu, control, cut_text, dir_icon, icon,
    row_feedback,
};
use crate::format::{bytes, compact_path, count, ltr, parent_path, percent};
use crate::i18n::t;
use crate::state::{SortField, UiState};
use crate::theme::{FS_META, FS_MICRO, RADIUS_SM, tokens};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement as _, Role, SharedString, UniformListScrollHandle, Window, div,
    prelude::*, px, relative, uniform_list,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _, ScrollBounce};
use gpui_component::scroll::ScrollableElement as _;
use std::rc::Rc;

const COLUMN: f32 = 248.;

#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Name,
    Location,
    Size,
    Share,
    Items,
    Modified,
}

/// A list measures its rows by their content unless they ask for its width.
fn across(row: AnyElement) -> impl IntoElement {
    div().w_full().px(px(4.)).child(row)
}

impl Cell {
    fn sort(self) -> Option<SortField> {
        match self {
            Self::Name => Some(SortField::Name),
            Self::Size => Some(SortField::Size),
            Self::Items => Some(SortField::Items),
            Self::Modified => Some(SortField::Mtime),
            Self::Location | Self::Share => None,
        }
    }

    fn size(self, cell: Div) -> Div {
        match self {
            Self::Name => cell.flex_grow(2.).flex_basis(px(180.)).min_w(px(160.)),
            Self::Location => cell.flex_grow(1.).flex_basis(px(140.)).min_w(px(140.)),
            Self::Size => cell.flex_none().w(px(150.)),
            Self::Share => cell.flex_none().w(px(72.)),
            Self::Items => cell.flex_none().w(px(84.)),
            Self::Modified => cell.flex_none().w(px(116.)),
        }
    }
}

impl Explorer {
    fn cells(&self) -> Vec<Cell> {
        let located = self.pane == Pane::Types || !self.expression.is_empty();
        let mut cells = vec![Cell::Name];
        cells.extend(located.then_some(Cell::Location));
        cells.extend([Cell::Size, Cell::Share, Cell::Items, Cell::Modified]);
        cells
    }

    fn list_waiting(&self) -> bool {
        let read = match (self.pane, self.expression.is_empty()) {
            (Pane::Types, _) => !self.entries.is_waiting(),
            (_, false) => !self.hits.is_waiting(),
            _ => self.focus_id().is_some_and(|focus| self.is_listed(focus)),
        };
        !read
    }

    fn list_state(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.lines.is_empty() || self.prefs.view == View::Columns && !self.columns.is_empty() {
            let first = self.columns.first();
            let has_rows = first.is_none_or(|column| !column.lines.is_empty());
            if has_rows {
                return None;
            }
        }
        if self.list_waiting() {
            let label = t(cx, "inspector.loading");
            return Some(
                div()
                    .p(px(8.))
                    .child(LoadingState::new(label, LoadingShape::CompactRows, 7))
                    .into_any_element(),
            );
        }
        let key = match (self.pane, self.expression.is_empty()) {
            (Pane::Types, _) => "extensions.empty",
            (_, false) => "chart.filterEmpty",
            _ => "chart.empty",
        };
        Some(
            div()
                .py(px(32.))
                .text_center()
                .text_size(FS_META)
                .text_color(tokens(cx).muted)
                .child(t(cx, key))
                .into_any_element(),
        )
    }

    fn table_head(&self, cells: &[Cell], cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let sort = UiState::read(cx).list_sort;
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .text_size(FS_MICRO)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.muted);
        head.children(cells.iter().enumerate().map(|(index, cell)| {
            let key = match cell {
                Cell::Name if self.pane == Pane::Types => "extensions.title",
                Cell::Name => "inspector.name",
                Cell::Location => "chart.location",
                Cell::Size if self.prefs.metric.logical() => "chart.logical",
                Cell::Size => "chart.allocated",
                Cell::Share => "inspector.share",
                Cell::Items => "history.files",
                Cell::Modified => "inspector.modified",
            };
            let name = t(cx, key);
            let start = matches!(cell, Cell::Name | Cell::Location);
            let place = cell
                .size(div())
                .flex_row_dir(cx)
                .map(|this| if start { this } else { this.justify_end() });
            let Some(field) = cell.sort() else {
                return place.child(name);
            };
            let arrow = match (sort.field == field, sort.desc) {
                (false, _) => "",
                (_, true) => " ↓",
                (_, false) => " ↑",
            };
            place.child(
                control(("sort", index), None, cx)
                    .accessibility_label(name.clone())
                    .aria_selected(sort.field == field)
                    .text_size(FS_MICRO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if sort.field == field {
                        colors.text
                    } else {
                        colors.muted
                    })
                    .hover(|style| style.text_color(colors.text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let sort = UiState::read(cx).list_sort.toggled(field);
                        this.set_list_sort(sort, cx);
                    }))
                    .child(format!("{name}{arrow}")),
            )
        }))
    }

    pub(super) fn table(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cells = self.cells();
        let state = self.list_state(cx);
        let body = div().size_full().flex().flex_col();
        let body = body.child(self.table_head(&cells, cx));
        if let Some(state) = state {
            return body.child(state).into_any_element();
        }
        let cells = Rc::new(cells);
        body.child(
            div()
                .id("table")
                .debug_selector(|| "scan-table".into())
                .role(Role::TreeGrid)
                .aria_label(t(cx, "chart.tableView"))
                .relative()
                .flex_1()
                .min_h_0()
                .on_key_down(cx.listener(Self::table_key))
                .on_mouse_down_out(cx.listener(Self::pressed_elsewhere))
                .child(ScrollBounce::new(
                    "bounce",
                    &self.table_scroll,
                    uniform_list(
                        "table-rows",
                        self.lines.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let lines = this.lines.clone();
                            range
                                .filter_map(|index| {
                                    let line = lines.get(index)?;
                                    Some(across(this.table_row(index, line, &cells, cx)))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.table_scroll)
                    .size_full(),
                ))
                .vertical_scrollbar(&self.table_scroll),
        )
        .into_any_element()
    }

    pub(super) fn pressed_elsewhere(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tray.contains(&event.position) {
            self.clear_selection(cx);
        }
    }

    pub(super) fn toggle(&mut self, id: u32, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        self.fetch(cx);
        self.rebuild(cx);
        cx.notify();
    }

    /// The arrows open and close folders; the rest is every list's keys.
    fn table_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let rtl = LayoutDirection::global(cx).is_rtl();
        let forward = match event.keystroke.key.as_str() {
            "right" => !rtl,
            "left" => rtl,
            _ => return self.list_key(event, window, cx),
        };
        let current = self.nav.focused(window);
        let Some((index, line)) =
            current.and_then(|index| Some((index, self.lines.get(index)?.clone())))
        else {
            return;
        };
        let open = self.expanded.contains(&line.row.id);
        if forward != open && line.expandable {
            self.toggle(line.row.id, cx);
        } else if !forward && line.depth > 0 {
            let parent = self.lines[..index]
                .iter()
                .rposition(|above| above.depth < line.depth);
            if let Some(parent) = parent {
                self.table_scroll
                    .scroll_to_item(parent, gpui::ScrollStrategy::Nearest);
                self.nav.focus(parent, window, cx);
            }
        }
        cx.stop_propagation();
    }

    fn table_row(
        &mut self,
        index: usize,
        line: &Line,
        cells: &[Cell],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let row = &line.row;
        let (id, kind) = (row.id, line_kind(row.id));
        let own = row_bytes(row, self.prefs.metric);
        let share = own as f64 / line.total as f64;
        let open = self.expanded.contains(&id);
        let selected = self.selection.ids.contains(&id);
        let queued = self.queued(cx).iter().any(|queued| queued.id == id);
        let ground = if queued {
            colors.surface.blend(colors.negative_soft.alpha(0.4))
        } else {
            self.row_ground(id, &colors)
        };
        let twists = self.expression.is_empty() || self.pane == Pane::Types;
        let end = |text: SharedString| div().truncate().child(text);
        let name: SharedString = match kind {
            LineKind::Hidden => t(cx, "coverage.hiddenTitle"),
            _ => row.name.clone().into(),
        };
        let contents: Vec<_> = cells
            .iter()
            .map(|cell| {
                let place = cell.size(div()).flex_row_dir(cx).items_center();
                match cell {
                    Cell::Name => place
                        .gap(px(8.))
                        .ps(px(18. * line.depth as f32), cx)
                        .children(twists.then(|| self.twist(line, open, cx)))
                        .child(match kind {
                            LineKind::Hidden => icon("warning-circle-bold", px(14.), colors.muted),
                            LineKind::Extension => icon("stack-bold", px(14.), colors.muted),
                            _ => icon(row_glyph(row), px(14.), colors.muted),
                        })
                        .child(cut_text("name", name.clone(), name.clone())),
                    Cell::Location => {
                        place
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(cut_text(
                                "location",
                                ltr(compact_path(parent_path(&row.path), 48)),
                                ltr(parent_path(&row.path)),
                            ))
                    }
                    Cell::Size => place
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_none()
                                .flex_row_dir(cx)
                                .w(px(48.))
                                .h(px(5.))
                                .rounded_full()
                                .bg(colors.track)
                                .when(kind != LineKind::Hidden, |bar| {
                                    bar.child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .w(relative((share as f32).clamp(0.02, 1.)))
                                            .bg(colors.accent),
                                    )
                                }),
                        )
                        .child(end(bytes(own).into())),
                    Cell::Share | Cell::Items | Cell::Modified => {
                        let text: SharedString = match (cell, kind) {
                            (Cell::Share, _) => percent(share, 1).into(),
                            (_, LineKind::Hidden) => SharedString::default(),
                            (Cell::Items, _) if row.is_dir => {
                                count(u64::from(row.file_count)).into()
                            }
                            (Cell::Modified, LineKind::Entry) => {
                                crate::format::ago(row.mtime, cx).into()
                            }
                            _ => "—".into(),
                        };
                        place
                            .justify_end()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(end(text))
                    }
                }
            })
            .collect();
        let focus = self.nav.row(index, cx);
        let ring = colors.focus_ring();
        let message = row_feedback(&self.rows, id.to_string().into(), cx);
        let element = div()
            .id(("table-row", id))
            .debug_selector(move || format!("table-row-{index}"))
            .track_focus(&focus)
            .role(Role::Row)
            .aria_level(line.depth + 1)
            .focus_visible(|style| style.shadow(ring))
            .when(line.expandable, |this| this.aria_expanded(open))
            .relative()
            .h(px(36.))
            .px(px(8.))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .rounded(RADIUS_SM)
            .text_size(FS_META)
            .bg(ground)
            .hover(|style| {
                style.bg(if selected {
                    colors.row_selected
                } else {
                    colors.row_hover
                })
            })
            .when(self.is_carried(id), |this| this.opacity(0.55))
            .children(contents)
            .children(message.map(|message| div().absolute().inset_e(px(8.), cx).child(message)));
        if kind == LineKind::Hidden {
            return element
                .on_click(cx.listener(move |this, _, window, cx| this.open(id, window, cx)))
                .into_any_element();
        }
        self.interactive(element, index, line, cx)
    }

    fn twist(&self, line: &Line, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let place = div().flex_none().size(px(18.));
        if !line.expandable {
            return place.into_any_element();
        }
        let id = line.row.id;
        let label = t(
            cx,
            if open {
                "common.collapse"
            } else {
                "common.expand"
            },
        );
        place
            .child(
                control("twist", None, cx)
                    .tab_stop(false)
                    .accessibility_label(label)
                    .size(px(18.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle(id, cx);
                    }))
                    .child(DisclosureChevron::new(open).size(12.)),
            )
            .into_any_element()
    }

    pub(super) fn columns_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(state) = self.list_state(cx) {
            return state;
        }
        let columns = self.columns.clone();
        self.column_nav.resize_with(columns.len(), Default::default);
        if let Some(wanted) = self.focus_column
            && columns
                .get(wanted)
                .is_some_and(|column| !column.lines.is_empty())
        {
            self.focus_column = None;
            self.choose_in_column(wanted, 0, window, cx);
        }
        let colors = tokens(cx).clone();
        let drawn: Vec<_> = columns
            .iter()
            .enumerate()
            .map(|(place, column)| {
                let total = column.lines.len();
                let waiting = place > 0
                    && self
                        .trail
                        .get(place - 1)
                        .is_some_and(|id| !self.is_listed(*id));
                div()
                    .flex_none()
                    .w(px(COLUMN))
                    .h_full()
                    .flex()
                    .flex_col()
                    .rounded(RADIUS_SM)
                    .bg(colors.surface_sunken)
                    .child(
                        div()
                            .flex_none()
                            .flex_row_dir(cx)
                            .justify_between()
                            .gap(px(8.))
                            .px(px(12.))
                            .py(px(8.))
                            .text_size(FS_MICRO)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(column.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(colors.muted)
                                    .child(count(total as u64)),
                            ),
                    )
                    .child(if total == 0 {
                        let key = if waiting {
                            "inspector.loading"
                        } else {
                            "chart.empty"
                        };
                        div()
                            .p(px(8.))
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(t(cx, key))
                            .into_any_element()
                    } else {
                        let scroll = window
                            .use_keyed_state(("column-scroll", place), cx, |_, _| {
                                UniformListScrollHandle::new()
                            })
                            .read(cx)
                            .clone();
                        let rows = uniform_list(
                            ("column", place),
                            total,
                            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                                let lines = this.columns.get(place).map(|it| it.lines.clone());
                                range
                                    .filter_map(|index| {
                                        let line = lines.as_ref()?.get(index)?;
                                        Some(across(this.column_row(place, index, line, cx)))
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&scroll)
                        .flex_1()
                        .min_h_0();
                        ScrollBounce::new("bounce", &scroll, rows).into_any_element()
                    })
            })
            .collect();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("columns")
                    .debug_selector(|| "scan-columns".into())
                    .role(Role::Group)
                    .aria_label(t(cx, "chart.columnsView"))
                    .size_full()
                    .flex_row_dir(cx)
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .overflow_x_scroll()
                    .track_scroll(&self.columns_scroll)
                    .on_key_down(cx.listener(Self::column_key))
                    .on_mouse_down_out(cx.listener(Self::pressed_elsewhere))
                    .children(drawn),
            )
            .horizontal_scrollbar(&self.columns_scroll)
            .into_any_element()
    }

    /// Chooses a row of one column and opens what it holds in the next.
    fn choose(&mut self, place: usize, id: u32, pick: Pick, cx: &mut Context<Self>) {
        let Some(column) = self.columns.get(place) else {
            return;
        };
        let line = column.lines.iter().find(|line| line.row.id == id);
        let opens = line.is_some_and(|line| line.expandable);
        if self.column != place {
            self.column = place;
            self.selection = Selection::default();
        }
        self.trail.truncate(place);
        if pick == Pick::Replace && opens {
            self.trail.push(id);
        }
        self.rebuild(cx);
        self.pick(id, pick, cx);
        self.fetch(cx);
        self.rebuild(cx);
        self.columns_scroll
            .scroll_to_item(self.columns.len().saturating_sub(1));
        cx.notify();
    }

    fn choose_in_column(
        &mut self,
        place: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self
            .columns
            .get(place)
            .and_then(|column| column.lines.get(index));
        let Some(id) = line.map(|line| line.row.id) else {
            return;
        };
        if line_kind(id) != LineKind::Hidden {
            self.choose(place, id, Pick::Replace, cx);
        }
        if self.column_nav.len() <= place {
            self.column_nav.resize_with(place + 1, Default::default);
        }
        self.column_nav[place].focus(index, window, cx);
    }

    fn column_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .column_nav
            .iter()
            .enumerate()
            .find_map(|(place, nav)| Some((place, nav.focused(window)?)));
        let Some((place, index)) = focused else {
            return;
        };
        let Some(lines) = self.columns.get(place).map(|column| column.lines.clone()) else {
            return;
        };
        let Some(line) = lines.get(index) else {
            return;
        };
        let rtl = LayoutDirection::global(cx).is_rtl();
        let plain = !event.keystroke.modifiers.modified();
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
            "escape" => self.clear_selection(cx),
            key @ ("left" | "right") if plain => {
                if (key == "right") != rtl {
                    if line.expandable {
                        if self.trail.get(place) != Some(&line.row.id) {
                            self.choose(place, line.row.id, Pick::Replace, cx);
                        }
                        self.focus_column = Some(place + 1);
                        cx.notify();
                    }
                } else if place > 0 {
                    let parent = self.trail.get(place - 1).copied();
                    let above = self.columns[place - 1].lines.clone();
                    let index = above
                        .iter()
                        .position(|line| Some(line.row.id) == parent)
                        .unwrap_or_default();
                    self.choose_in_column(place - 1, index, window, cx);
                }
            }
            _ => {
                let name = |index: usize| lines[index].row.name.clone();
                let nav = &mut self.column_nav[place];
                let next = nav.target(&event.keystroke, index, lines.len(), name);
                let Some(next) = next else {
                    return;
                };
                self.choose_in_column(place, next, window, cx);
            }
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn column_row(
        &mut self,
        place: usize,
        index: usize,
        line: &Line,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let row = line.row.clone();
        let (id, kind) = (row.id, line_kind(row.id));
        let own = row_bytes(&row, self.prefs.metric);
        let share = (own as f64 / line.total as f64) as f32;
        let selected = self.trail.get(place) == Some(&id)
            || (self.column == place && self.selection.ids.contains(&id));
        let queued = self.queued(cx).iter().any(|queued| queued.id == id);
        let ground = if queued {
            colors.surface.blend(colors.negative_soft.alpha(0.4))
        } else if selected {
            colors.row_selected
        } else {
            gpui::transparent_black()
        };
        let ring = colors.focus_ring();
        let glyph = match kind {
            LineKind::Hidden => "warning-circle-bold",
            LineKind::Extension => "stack-bold",
            _ => row_glyph(&row),
        };
        let Some(nav) = self.column_nav.get_mut(place) else {
            return div().into_any_element();
        };
        let focus = nav.row(index, cx);
        let message = row_feedback(&self.rows, id.to_string().into(), cx);
        let held = row.clone();
        let name: SharedString = match kind {
            LineKind::Hidden => t(cx, "coverage.hiddenTitle"),
            _ => row.name.clone().into(),
        };
        let element = div()
            .id(("column-row", id))
            .debug_selector(move || format!("column-{place}-row-{index}"))
            .track_focus(&focus)
            .role(Role::ListItem)
            .aria_label(row.name.clone())
            .aria_selected(selected)
            .focus_visible(|style| style.shadow(ring))
            .relative()
            .h(px(28.))
            .px(px(8.))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(6.))
            .rounded(RADIUS_SM)
            .text_size(FS_MICRO)
            .bg(ground)
            .hover(|style| {
                style.bg(if selected {
                    colors.row_selected
                } else {
                    colors.row_hover
                })
            })
            .when(self.is_carried(id), |this| this.opacity(0.55))
            .child(icon(glyph, px(14.), colors.muted))
            .child(cut_text("name", name.clone(), name).flex_1())
            .child(div().flex_none().text_color(colors.muted).child(bytes(own)))
            .children(
                line.expandable
                    .then(|| dir_icon("caret-right-bold", px(12.), colors.muted, cx)),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .inset_s(px(8.), cx)
                    .w(relative(0.9))
                    .flex_row_dir(cx)
                    .child(
                        div()
                            .h(px(2.))
                            .rounded_full()
                            .w(relative(share.clamp(0.02, 1.)))
                            .bg(colors.accent.alpha(0.45)),
                    ),
            )
            .children(message)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    if kind == LineKind::Entry {
                        this.grab(&held, event);
                    }
                }),
            )
            .on_click(cx.listener({
                let row = row.clone();
                move |this, event: &ClickEvent, window, cx| {
                    if event.is_keyboard() || this.just_carried() {
                        return;
                    }
                    if kind == LineKind::Hidden || event.click_count() > 1 {
                        this.enter(&row, window, cx);
                        return;
                    }
                    this.choose(place, id, Pick::of(event.modifiers()), cx);
                    if let Some(nav) = this.column_nav.get_mut(place) {
                        nav.focus(index, window, cx);
                    }
                }
            }));
        if kind != LineKind::Entry {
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
}
