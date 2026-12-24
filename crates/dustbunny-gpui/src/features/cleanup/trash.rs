//! What the Trash holds: putting things back, or deleting them for good.

use super::panel::{ROW_HEIGHT, item_count};
use super::removal::show_result;
use crate::components::{
    Button, ButtonVariant, Checkbox, CleanupFailure, CleanupSummary, ConfirmRequest, EmptyState,
    Feedback, FeedbackPlace, FeedbackTone, IconButton, Illustration, LoadingShape, LoadingState,
    Message, RowMarkSize, SearchField, SectionHeading, SelectionBar, TagTone, bouncing_list,
    confirm, control, icon, inline_feedback, row_feedback, row_mark, selection_mark,
    selection_summary, size_figure, tag, toolbar, toolbar_skeleton,
};
use crate::format::{ago, bytes, compact_path, count, ltr};
use crate::i18n::{t, t_with};
use crate::services::trash::{
    trash_delete, trash_empty_volume, trash_open, trash_overview, trash_restore,
};
use crate::store::{Loaded, call, failed, load_then, remove};
use crate::theme::{FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::settings::DeleteMode;
use dustbunny_core::trash_ops::{TrashEntry, TrashOverview, TrashVolumeSummary};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Entity, EventEmitter,
    IntoElement, ListAlignment, ListState, ParentElement as _, Render, SharedString, Subscription,
    Window, div, list, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;

const SLOT: &str = "trash-pane";
/// Stands for the whole Trash among the volumes being emptied.
const EVERYTHING: &str = "";

/// Files left the Trash or went back to where they were.
pub(super) struct TrashChanged;

impl EventEmitter<TrashChanged> for TrashPane {}

pub(super) struct TrashPane {
    overview: Loaded<TrashOverview>,
    search: Entity<InputState>,
    selected: HashSet<String>,
    /// Indexes into the overview's entries that pass the search.
    visible: Vec<usize>,
    rows: ListState,
    restoring: Option<String>,
    restoring_all: bool,
    deleting: bool,
    /// The mount being emptied.
    emptying: Option<String>,
    feedback: Entity<Feedback>,
    _search: Subscription,
}

fn matches(entry: &TrashEntry, query: &str) -> bool {
    entry.name.to_lowercase().contains(query)
        || entry
            .original_path
            .as_ref()
            .is_some_and(|path| path.to_lowercase().contains(query))
}

fn glyph(entry: &TrashEntry) -> &'static str {
    if entry.is_dir {
        "folder-bold"
    } else {
        "file-bold"
    }
}

fn counted(total: u64, one: &str, many: &str) -> String {
    format!("cleanup.{}", if total == 1 { one } else { many })
}

/// The result dialog of a run that cannot be undone.
fn show_deleted(
    title: &str,
    done: (u64, u64, u64),
    before: u64,
    errors: Vec<CleanupFailure>,
    window: AnyWindowHandle,
    cx: &mut App,
) {
    let (removed, failed, size) = done;
    let mut summary = CleanupSummary::new(DeleteMode::Permanent, removed, failed, size);
    summary.title = Some(t(cx, title));
    summary.before_bytes = before.max(size);
    summary.errors = errors;
    summary.show_trash = Some(false);
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            show_result(summary, None, window, cx);
        });
    });
}

impl TrashPane {
    pub(super) fn new(
        feedback: Entity<Feedback>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t(cx, "cleanup.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        Self {
            _search: cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh(cx);
                }
            }),
            overview: Loaded::default(),
            search,
            selected: HashSet::new(),
            visible: Vec::new(),
            rows: ListState::new(0, ListAlignment::Top, px(300.)),
            restoring: None,
            restoring_all: false,
            deleting: false,
            emptying: None,
            feedback,
        }
    }

    /// Reads the Trash the first time it is looked at.
    pub(super) fn open(&mut self, cx: &mut Context<Self>) {
        if self.overview.is_waiting() && !self.overview.is_loading() {
            self.load(cx);
        }
    }

    /// Reads it again, unless nobody looked yet.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.overview.is_waiting() {
            self.load(cx);
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        load_then(
            self,
            |this| &mut this.overview,
            cx,
            |_| trash_overview(),
            |this, cx| {
                if let Some(overview) = &this.overview.data {
                    let held: HashSet<_> = overview.entries.iter().map(|it| &it.path_b64).collect();
                    this.selected.retain(|path| held.contains(path));
                }
                this.refresh(cx);
            },
        );
    }

    /// The Trash can be browsed here; otherwise the plain list stands in.
    pub(super) fn shown(&self) -> bool {
        match &self.overview.data {
            Some(overview) => overview.supported,
            None => self.overview.error.is_none(),
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.overview.is_waiting()
    }

    pub(super) fn summary(&self, cx: &App) -> Option<SharedString> {
        let overview = self.overview.data.as_ref()?;
        if overview.restricted {
            return Some(t(cx, "cleanup.trashRestricted"));
        }
        let total = item_count(overview.total_items, cx);
        Some(format!("{total} · {}", bytes(overview.total_bytes)).into())
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let entries = self.overview.data.iter().flat_map(|it| &it.entries);
        let entries = entries.enumerate();
        self.visible = entries
            .filter(|(_, entry)| matches(entry, &query))
            .map(|(index, _)| index)
            .collect();
        self.rows.reset(1 + self.visible.len());
        cx.notify();
    }

    fn shown_entries(&self) -> Vec<&TrashEntry> {
        let Some(overview) = &self.overview.data else {
            return Vec::new();
        };
        let entries = self.visible.iter();
        entries
            .filter_map(|index| overview.entries.get(*index))
            .collect()
    }

    fn chosen(&self) -> Vec<&TrashEntry> {
        let entries = self.overview.data.iter().flat_map(|it| &it.entries);
        entries
            .filter(|entry| self.selected.contains(&entry.path_b64))
            .collect()
    }

    fn busy(&self) -> bool {
        self.restoring.is_some() || self.restoring_all || self.deleting
    }

    fn tell(&self, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(SLOT.into()), message, cx);
        });
    }

    fn row_failed(&self, path: String, error: String, cx: &mut Context<Self>) {
        let message = failed(t(cx, "errors.generic"), error);
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(path.into()), message, cx);
        });
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
        cx.emit(TrashChanged);
        cx.notify();
    }

    fn toggle(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.selected.remove(&path) {
            self.selected.insert(path);
        }
        cx.notify();
    }

    /// Puts entries back one by one. Those that cannot go back stay, each with
    /// its reason.
    fn restore(&mut self, paths: Vec<String>, tell: bool, cx: &mut Context<Self>) {
        cx.notify();
        call(
            cx,
            move |app| {
                let done = paths.into_iter().map(|path| {
                    let result = trash_restore(app, path.clone(), None);
                    (path, result.map_err(|error| error.message))
                });
                done.collect::<Vec<_>>()
            },
            move |this, done, cx| {
                this.restoring = None;
                this.restoring_all = false;
                let mut restored = 0;
                for (path, result) in done {
                    match result {
                        Ok(_) => {
                            restored += 1;
                            this.selected.remove(&path);
                            this.feedback.update(cx, |feedback, cx| {
                                feedback.dismiss(&Some(path.into()), cx);
                            });
                        }
                        Err(error) => this.row_failed(path, error, cx),
                    }
                }
                if tell && restored > 0 {
                    let key = counted(restored, "trashRestoredOne", "trashRestoredMany");
                    let title = t_with(cx, &key, &[("count", &count(restored))]);
                    this.tell(Message::new(FeedbackTone::Success).title(title), cx);
                }
                this.changed(cx);
            },
        );
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen();
        if chosen.is_empty() || self.busy() {
            return;
        }
        let total = chosen.len() as u64;
        let size: u64 = chosen.iter().map(|entry| entry.bytes).sum();
        let paths: Vec<_> = chosen.iter().map(|entry| entry.path_b64.clone()).collect();
        let key = counted(
            total,
            "trashDeleteConfirmBodyOne",
            "trashDeleteConfirmBodyMany",
        );
        let answer = confirm(
            ConfirmRequest {
                title: t(cx, "cleanup.trashDeleteConfirmTitle"),
                message: t_with(
                    cx,
                    &key,
                    &[("count", &count(total)), ("size", &bytes(size))],
                ),
                ok_label: t(cx, "cleanup.deletePermanently"),
                danger: true,
            },
            window,
            cx,
        );
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.delete_now(paths, size, window, cx));
            }
        })
        .detach();
    }

    fn delete_now(
        &mut self,
        paths: Vec<String>,
        size: u64,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.deleting = true;
        cx.notify();
        remove(
            cx,
            move |app| trash_delete(app, paths, true),
            move |this, result, cx| {
                this.deleting = false;
                match result {
                    Ok(done) => {
                        let errors = done.errors.iter().map(|error| CleanupFailure {
                            path: error.path.clone(),
                            message: error.message.clone().into(),
                        });
                        show_deleted(
                            "cleanup.trashDeletedTitle",
                            (done.removed as u64, done.failed as u64, done.bytes),
                            size,
                            errors.collect(),
                            window,
                            cx,
                        );
                        this.changed(cx);
                    }
                    Err(error) => {
                        this.tell(failed(t(cx, "errors.generic"), error.message), cx);
                    }
                }
                cx.notify();
            },
        );
    }

    /// Empties one volume's Trash, or all of it without a mount.
    fn empty(
        &mut self,
        mount: Option<String>,
        items: u64,
        size: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = confirm(
            ConfirmRequest {
                title: t(cx, "cleanup.emptyTrashConfirmTitle"),
                message: t_with(
                    cx,
                    "cleanup.emptyTrashConfirmBody",
                    &[("count", &count(items)), ("size", &bytes(size))],
                ),
                ok_label: t(cx, "cleanup.emptyTrash"),
                danger: true,
            },
            window,
            cx,
        );
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.empty_now(mount, size, window, cx));
            }
        })
        .detach();
    }

    fn empty_now(
        &mut self,
        mount: Option<String>,
        size: u64,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.emptying = Some(mount.clone().unwrap_or_else(|| EVERYTHING.to_owned()));
        cx.notify();
        remove(
            cx,
            move |app| trash_empty_volume(app, mount, true),
            move |this, result, cx| {
                this.emptying = None;
                match result {
                    Ok(done) => {
                        show_deleted(
                            "cleanup.trashEmptiedTitle",
                            (done.removed, 0, done.bytes),
                            size,
                            Vec::new(),
                            window,
                            cx,
                        );
                        this.changed(cx);
                    }
                    Err(error) => {
                        this.tell(failed(t(cx, "errors.generic"), error.message), cx);
                    }
                }
                cx.notify();
            },
        );
    }

    pub(super) fn head_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(overview) = &self.overview.data else {
            return Vec::new();
        };
        let entries = self.shown_entries();
        let paths: Vec<_> = entries.iter().map(|it| it.path_b64.clone()).collect();
        let all = paths.iter().all(|path| self.selected.contains(path));
        let any = paths.iter().any(|path| self.selected.contains(path));
        let (items, size) = (overview.total_items, overview.total_bytes);
        let emptying = self.emptying.as_deref() == Some(EVERYTHING);
        let mut buttons = Vec::new();
        if !paths.is_empty() {
            let gone = paths.clone();
            buttons.push(
                IconButton::new(
                    "select-all",
                    "selection-all-bold",
                    t(cx, "cleanup.selectAllItems"),
                )
                .small()
                .disabled(all || self.busy())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected.extend(paths.iter().cloned());
                    cx.notify();
                }))
                .into_any_element(),
            );
            buttons.push(
                IconButton::new(
                    "select-none",
                    "selection-slash-bold",
                    t(cx, "cleanup.clearSelection"),
                )
                .small()
                .disabled(!any || self.busy())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected.retain(|path| !gone.contains(path));
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        buttons.push(
            IconButton::new(
                "open-trash",
                "arrow-square-out-bold",
                t(cx, "cleanup.openTrash"),
            )
            .small()
            .on_click(cx.listener(|_, _, _, cx| {
                call(
                    cx,
                    |_| trash_open(),
                    |this, result, cx| {
                        if let Err(error) = result {
                            this.tell(failed(t(cx, "errors.generic"), error.message), cx);
                        }
                    },
                );
            }))
            .into_any_element(),
        );
        buttons.push(
            Button::new("empty-trash", t(cx, "cleanup.emptyTrash"))
                .variant(ButtonVariant::DangerGhost)
                .small()
                .loading(emptying)
                .disabled(emptying || (!overview.restricted && items == 0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.empty(None, items, size, window, cx);
                }))
                .into_any_element(),
        );
        buttons
    }

    fn volumes(&self, cx: &mut Context<Self>) -> Div {
        let volumes = self.overview.data.iter().flat_map(|it| &it.volumes);
        let volumes: Vec<TrashVolumeSummary> =
            volumes.filter(|it| it.is_external).cloned().collect();
        if volumes.is_empty() || !self.query(cx).is_empty() {
            return div();
        }
        let muted = tokens(cx).muted;
        let rows: Vec<_> = volumes
            .into_iter()
            .map(|volume| {
                let emptying = self.emptying.as_ref() == Some(&volume.mount);
                let (mount, items, size) = (volume.mount.clone(), volume.items, volume.bytes);
                let total = t_with(cx, "cleanup.trashItemCount", &[("count", &count(items))]);
                div()
                    .id(SharedString::from(volume.volume_id))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .min_h(px(ROW_HEIGHT))
                    .mx(px(4.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(RADIUS_SM)
                    .child(row_mark(
                        icon("hard-drives-bold", px(15.), muted),
                        RowMarkSize::Bare,
                        cx,
                    ))
                    .child(copy(
                        volume.volume_name.into(),
                        None,
                        Some(ltr(&volume.mount)),
                        cx,
                    ))
                    .child(size_figure(bytes(size), Some(total), false, cx))
                    .child(
                        Button::new("empty-volume", t(cx, "cleanup.emptyTrash"))
                            .variant(ButtonVariant::DangerGhost)
                            .small()
                            .loading(emptying)
                            .disabled(emptying || items == 0)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.empty(Some(mount.clone()), items, size, window, cx);
                            })),
                    )
            })
            .collect();
        div()
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .px(px(16.))
                    .child(SectionHeading::new(t(cx, "cleanup.externalTrashTitle")).compact()),
            )
            .children(rows)
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.shown_entries();
        let Some(entry) = index.checked_sub(1).and_then(|at| entries.get(at)) else {
            return self.volumes(cx).into_any_element();
        };
        let entry = (*entry).clone();
        let colors = tokens(cx).clone();
        let path = entry.path_b64.clone();
        let checked = self.selected.contains(&path);
        let label = format!("{} {}", t(cx, "cleanup.select"), entry.name);
        let (check, press, restore) = (path.clone(), path.clone(), path.clone());
        let external = entry
            .is_external
            .then(|| tag(entry.volume_name.clone(), TagTone::Quiet, cx).into_any_element());
        let from = entry
            .original_path
            .as_ref()
            .map(|path| ltr(compact_path(path, 72)));
        let deleted = entry.deleted_at.map(|at| ago(at, cx).into());
        div()
            .child(
                div()
                    .id(SharedString::from(path.clone()))
                    .role(gpui::Role::ListItem)
                    .flex_row_dir(cx)
                    .items_center()
                    .min_h(px(ROW_HEIGHT))
                    .mx(px(4.))
                    .pe(px(12.), cx)
                    .rounded(RADIUS_SM)
                    .map(|this| {
                        if checked {
                            this.bg(colors.row_selected)
                        } else {
                            this.hover(|style| style.bg(colors.row_hover))
                        }
                    })
                    .child(div().flex_none().ps(px(12.), cx).child(
                        Checkbox::new("check", label.clone(), checked).on_change(
                            cx.processor(move |this, _, _, cx| this.toggle(check.clone(), cx)),
                        ),
                    ))
                    .child(
                        control("main", None, cx)
                            .accessibility_label(label)
                            .flex_1()
                            .min_w_0()
                            .h(px(ROW_HEIGHT))
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(12.))
                            .ps(px(10.), cx)
                            .pe(px(12.), cx)
                            .rounded(RADIUS_SM)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle(press.clone(), cx);
                            }))
                            .child(row_mark(
                                icon(glyph(&entry), px(15.), colors.muted),
                                RowMarkSize::Bare,
                                cx,
                            ))
                            .child(copy(entry.name.clone().into(), external, from, cx))
                            .child(size_figure(bytes(entry.bytes), deleted, false, cx)),
                    )
                    .child(
                        Button::new("restore", t(cx, "cleanup.trashRestore"))
                            .variant(ButtonVariant::Ghost)
                            .small()
                            .loading(self.restoring.as_ref() == Some(&path))
                            .disabled(self.busy())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.restoring = Some(restore.clone());
                                this.restore(vec![restore.clone()], false, cx);
                            })),
                    ),
            )
            .children(row_feedback(&self.feedback, path.into(), cx))
            .into_any_element()
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> Option<SelectionBar> {
        let overview = self.overview.data.as_ref()?;
        if overview.entries.is_empty() {
            return None;
        }
        let chosen = self.chosen();
        if chosen.is_empty() {
            let hint = div().child(t(cx, "cleanup.trashSelectHint"));
            return Some(SelectionBar::new().hint(hint));
        }
        let muted = tokens(cx).muted;
        let busy = self.busy();
        let size = chosen.iter().map(|entry| entry.bytes).sum();
        let names: Vec<SharedString> = chosen.iter().map(|it| it.name.clone().into()).collect();
        let icons = chosen
            .iter()
            .take(10)
            .map(|entry| selection_mark(icon(glyph(entry), px(12.), muted), cx).into_any_element());
        let hint = div().children(selection_summary(&names, icons.collect(), cx));
        Some(
            SelectionBar::new()
                .value(bytes(size))
                .hint(hint)
                .child(
                    Button::new("clear", t(cx, "common.clear"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected.clear();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("restore-all", t(cx, "cleanup.trashRestore"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .disabled(busy)
                        .loading(self.restoring_all)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let chosen = this.chosen();
                            let paths = chosen.iter().map(|it| it.path_b64.clone()).collect();
                            this.restoring_all = true;
                            this.restore(paths, true, cx);
                        })),
                )
                .child(
                    Button::new("delete", t(cx, "cleanup.deletePermanently"))
                        .variant(ButtonVariant::Danger)
                        .small()
                        .disabled(busy)
                        .loading(self.deleting)
                        .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
                ),
        )
    }
}

/// A name with an optional tag, over a quiet path.
fn copy(name: SharedString, mark: Option<AnyElement>, path: Option<String>, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .text_size(FS_META)
                .child(div().min_w_0().truncate().child(name))
                .children(mark),
        )
        .children(path.map(|path| {
            div()
                .truncate()
                .text_size(FS_MICRO)
                .text_color(tokens(cx).muted)
                .child(path)
        }))
}

impl Render for TrashPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = div().flex_1().min_h_0().w_full().flex().flex_col();
        let band = tokens(cx).surface_sunken.alpha(0.35);
        let Some(overview) = self.overview.data.clone() else {
            return pane.child(toolbar_skeleton(&[], cx).bg(band)).child(
                div().px(px(16.)).py(px(4.)).child(LoadingState::new(
                    t(cx, "cleanup.trashLoading"),
                    LoadingShape::Rows,
                    8,
                )),
            );
        };
        let empty = if !self.visible.is_empty() {
            None
        } else if !overview.entries.is_empty() {
            Some(
                EmptyState::new(t(cx, "cleanup.noMatches")).illustration(Illustration::SearchEmpty),
            )
        } else if overview.restricted {
            None
        } else {
            Some(
                EmptyState::new(t(cx, "cleanup.trashEmptyTitle"))
                    .body(t(cx, "cleanup.trashEmptyBody"))
                    .illustration(Illustration::Clean)
                    .large(),
            )
        };
        let note = inline_feedback(
            &self.feedback,
            Some(SLOT.into()),
            FeedbackPlace::Section,
            cx,
        );
        let rows = list(
            self.rows.clone(),
            cx.processor(|this, index, _, cx| this.row(index, cx)),
        );
        let body = match empty {
            Some(empty) => div()
                .flex_1()
                .child(self.volumes(cx))
                .child(div().p(px(16.)).child(empty)),
            None => div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(bouncing_list(&self.rows, px(ROW_HEIGHT), rows.size_full()))
                .vertical_scrollbar(&self.rows),
        };
        pane.child(
            toolbar(true, cx)
                .bg(band)
                .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                    &self.search,
                    t(cx, "cleanup.searchPlaceholder"),
                ))),
        )
        .children(note.map(|note| div().flex_none().px(px(16.)).py(px(8.)).child(note)))
        .child(body.py(px(4.)))
        .children(self.selection_bar(cx))
    }
}
