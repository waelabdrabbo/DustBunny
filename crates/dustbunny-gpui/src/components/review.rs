use super::{
    Button, ButtonVariant, Collapse, ConfirmRequest, DIALOG_LG, DIALOG_SM, DialogFrame,
    DisclosureChevron, FIGURE_WEIGHT, Feedback, IconButton, InlineLoading, JustifyDir as _,
    Message, Modal, PILL, Segment, SegmentedControl, Select, SelectOption, TagTone, TextButton,
    confirm, control, cut_text, dialog_actions, dialog_body, dialog_close, dialog_content,
    dialog_title, field_label, icon, retry_action, safety_dot, sr_status, tag,
};
use crate::chrome::TITLEBAR_HEIGHT;
use crate::format::{bytes, compact_path, count, ltr, parent_path, short_name};
use crate::i18n::{t, t_count, t_with};
use crate::theme::{FS_BODY, FS_FIGURE, FS_META, FS_MICRO, FS_READ, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::cleanup::CleanupActivity;
use dustbunny_core::export::ExportFormat;
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, App, Context, Div, Entity, FontWeight, IntoElement, ListSizingBehavior, Pixels,
    Render, Role, SharedString, Styled, Task, Window, div, prelude::*, px, relative, uniform_list,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _, ScrollBounce};
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::{collections::HashSet, rc::Rc, time::Duration};

pub type Visual = Rc<dyn Fn(&App) -> AnyElement>;

/// The plan's one-line promise: what goes, how much, and where it goes.
pub fn review_ledger(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_none()
        .mt(px(4.))
        .text_size(FS_META)
        .text_color(tokens(cx).muted)
        .child(text.into())
}

/// The trash or permanent-delete badge that leads a review summary.
pub fn review_icon(mode: DeleteMode, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    let (name, ground, ink) = match mode {
        DeleteMode::Permanent => ("warning-bold", colors.negative.alpha(0.12), colors.negative),
        DeleteMode::Trash => ("trash-bold", colors.surface_raised, colors.muted),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(36.))
        .rounded(RADIUS_SM)
        .bg(ground)
        .child(icon(name, px(18.), ink))
        .into_any_element()
}

/// Leading identity and trailing total band above a review list.
pub struct ReviewSummary {
    /// Names the figure at the end.
    pub label: Option<SharedString>,
    pub visual: AnyElement,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub value: Option<SharedString>,
    pub meta: Option<SharedString>,
}

pub fn review_summary(summary: ReviewSummary, cx: &App) -> Div {
    let colors = tokens(cx);
    let small = |text: SharedString| {
        div()
            .truncate()
            .text_size(FS_MICRO)
            .line_height(relative(1.25))
            .text_color(colors.muted)
            .child(text)
    };
    let strong = |text: SharedString| {
        div()
            .truncate()
            .text_size(FS_READ)
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(relative(1.25))
            .child(text)
    };
    let rtl = LayoutDirection::global(cx).is_rtl();
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .justify_between()
        .gap(px(16.))
        .px(px(14.))
        .py(px(12.))
        .rounded(RADIUS_MD)
        .bg(colors.surface_sunken)
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(12.))
                .min_w_0()
                .child(summary.visual)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w_0()
                        .child(strong(summary.title))
                        .children(summary.subtitle.map(small)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .map(|this| {
                    if rtl {
                        this.items_start()
                    } else {
                        this.items_end()
                    }
                })
                .gap(px(2.))
                .children(summary.label.map(small))
                .children(summary.value.map(strong))
                .children(summary.meta.map(small)),
        )
}

#[derive(Clone, Default)]
pub struct ReviewItem {
    pub key: SharedString,
    pub path: String,
    /// Shown in place of the full path, e.g. a compacted form.
    pub display: Option<SharedString>,
    /// The safety class: `safe`, `review` or `risky`.
    pub safety: Option<SharedString>,
    pub tag: Option<SharedString>,
    /// What kind of file it is, in quiet text.
    pub note: Option<SharedString>,
    pub size: SharedString,
}

/// A left-to-right path whose hint carries the full value.
pub fn review_path(item: &ReviewItem) -> impl IntoElement + use<> {
    let shown = item
        .display
        .clone()
        .unwrap_or_else(|| ltr(&item.path).into());
    cut_text("path", shown, ltr(&item.path))
        .flex_1()
        .text_left()
}

type RemoveHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// One planned path: safety dot, path, optional tag, size, optional removal.
pub fn review_row(
    item: &ReviewItem,
    on_remove: Option<RemoveHandler>,
    locked: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let colors = tokens(cx);
    let key = item.key.clone();
    let removable = on_remove.is_some();
    div()
        .id(item.key.clone())
        .role(Role::ListItem)
        .w_full()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(8.))
        .h(px(if removable { 44. } else { 32. }))
        .px(px(10.))
        .rounded(RADIUS_SM)
        .text_size(FS_MICRO)
        .hover(|style| style.bg(colors.row_hover))
        .child(safety_dot(item.safety.as_deref().unwrap_or("review"), cx))
        .child(review_path(item))
        .children(item.tag.clone().map(|text| tag(text, TagTone::Neutral, cx)))
        .children(
            item.note
                .clone()
                .map(|text| div().flex_none().text_color(colors.muted).child(text)),
        )
        .child(
            div()
                .flex_none()
                .text_color(colors.text_soft)
                .child(item.size.clone()),
        )
        .children(on_remove.map(|on_remove| {
            IconButton::new("remove", "x-bold", t(cx, "cleanup.removeFromReview"))
                .small()
                .disabled(locked)
                .on_click(move |_, window, cx| on_remove(&key, window, cx))
        }))
}

#[derive(IntoElement)]
struct ReviewList {
    items: Rc<[ReviewItem]>,
    on_remove: Option<RemoveHandler>,
    locked: bool,
}

impl RenderOnce for ReviewList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window
            .use_keyed_state("review-list-scroll", cx, |_, _| {
                gpui::UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();
        let items = self.items;
        let on_remove = self.on_remove;
        let locked = self.locked;
        div()
            .relative()
            .flex_auto()
            .min_h_0()
            .rounded(RADIUS_SM)
            .overflow_hidden()
            .child(ScrollBounce::new(
                "bounce",
                &scroll,
                uniform_list("review-list", items.len(), move |range, _, cx| {
                    range
                        .map(|index| review_row(&items[index], on_remove.clone(), locked, cx))
                        .collect()
                })
                .track_scroll(&scroll)
                .with_sizing_behavior(ListSizingBehavior::Infer)
                .size_full(),
            ))
            .vertical_scrollbar(&scroll)
    }
}

/// The scrolling list of paths a plan will touch. Only the visible rows are
/// drawn, so a plan of thousands of files stays light.
pub fn review_list(
    items: Rc<[ReviewItem]>,
    on_remove: Option<RemoveHandler>,
    locked: bool,
) -> impl IntoElement {
    ReviewList {
        items,
        on_remove,
        locked,
    }
}

/// One caution the plan raised.
pub fn review_warning(text: impl Into<SharedString>, cx: &App) -> Div {
    let warning = tokens(cx).warning;
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(6.))
        .text_size(FS_MICRO)
        .text_color(warning)
        .child(icon("warning-bold", px(14.), warning))
        .child(div().min_w_0().child(text.into()))
}

/// A plan that could not be built, with its cause and a retry.
pub fn review_error(
    message: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    on_retry: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let colors = tokens(cx);
    let (message, detail) = (message.into(), detail.into());
    div()
        .id("review-error")
        .role(Role::Alert)
        .aria_label(message.clone())
        .aria_description(detail.clone())
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.))
        .p(px(12.))
        .rounded(RADIUS_MD)
        .bg(colors.negative.alpha(0.06))
        .child(
            div()
                .text_size(FS_META)
                .text_color(colors.negative)
                .child(message),
        )
        .child(
            div()
                .w_full()
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(detail),
        )
        .child(
            retry_action("review-retry", false, cx)
                .on_click(move |_, window, cx| on_retry(window, cx)),
        )
}

/// How far a delete has come. It stays on screen until the delete returns,
/// not until the count is reached: the updates that follow are the same wait.
#[derive(Clone, Copy)]
pub struct CleanupProgress {
    pub done: u64,
    pub total: u64,
    /// Counts entries inside folders rather than the planned items.
    pub entries: bool,
}

impl CleanupProgress {
    pub fn label(&self, cx: &App) -> SharedString {
        t_with(
            cx,
            if self.entries {
                "cleanup.deleteProgress"
            } else {
                "cleanup.trashProgress"
            },
            &[("done", &count(self.done)), ("total", &count(self.total))],
        )
    }
}

/// The visible name of a delete mode.
pub fn mode_label(mode: DeleteMode, cx: &App) -> SharedString {
    t(
        cx,
        match mode {
            DeleteMode::Trash => "cleanup.moveToTrash",
            DeleteMode::Permanent => "cleanup.deletePermanently",
        },
    )
}

/// Trash or permanent delete, above one status line that always holds its
/// place: what the method means, the running progress, or the error that
/// stopped it.
pub fn delete_mode_field(
    mode: DeleteMode,
    progress: Option<CleanupProgress>,
    error: Option<SharedString>,
    on_change: impl Fn(DeleteMode, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let colors = tokens(cx).clone();
    let running = progress.filter(|progress| progress.total > 0);
    let failed = error.is_some();
    let danger = failed || (running.is_none() && mode == DeleteMode::Permanent);
    let ink = if danger {
        colors.negative
    } else {
        colors.muted
    };
    let (mark, text) = if let Some(error) = error {
        (icon("warning-bold", px(16.), ink).into_any_element(), error)
    } else if let Some(progress) = running {
        (super::spinner(px(16.), ink), progress.label(cx))
    } else if mode == DeleteMode::Permanent {
        (
            icon("warning-bold", px(16.), ink).into_any_element(),
            t(cx, "cleanup.permanentWarning"),
        )
    } else {
        (
            icon("trash-bold", px(16.), ink).into_any_element(),
            t(cx, "cleanup.trashNote"),
        )
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap(px(12.))
        .mt(px(4.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(field_label(t(cx, "cleanup.mode"), cx))
                .child(
                    SegmentedControl::new(
                        "delete-mode",
                        t(cx, "cleanup.mode"),
                        mode,
                        [
                            Segment::new(DeleteMode::Trash, mode_label(DeleteMode::Trash, cx))
                                .icon("trash-bold"),
                            Segment::new(
                                DeleteMode::Permanent,
                                mode_label(DeleteMode::Permanent, cx),
                            )
                            .danger(),
                        ],
                        on_change,
                    )
                    .wide(),
                ),
        )
        .child(
            div()
                .id("delete-mode-note")
                .role(if failed { Role::Alert } else { Role::Status })
                .aria_label(text.clone())
                .flex_row_dir(cx)
                .items_center()
                .gap(px(10.))
                .p(px(12.))
                .rounded(RADIUS_MD)
                .bg(if danger {
                    colors.negative.alpha(0.06)
                } else {
                    colors.row_expanded
                })
                .text_size(FS_MICRO)
                .line_height(px(16.))
                .text_color(ink)
                .when(danger, |this| this.font_weight(FIGURE_WEIGHT))
                .child(mark)
                .child(div().flex_1().min_w_0().child(text)),
        )
}

#[derive(Clone)]
pub struct ReviewGroup {
    pub key: SharedString,
    pub title: SharedString,
    /// Follows the title in small text, e.g. a version.
    pub aside: Option<SharedString>,
    pub subtitle: Option<SharedString>,
    /// The group's icon at the size it is given; the shared badge without one.
    pub visual: Option<Visual>,
    pub size: SharedString,
    pub items: Vec<ReviewItem>,
}

type ExecuteHandler = Rc<dyn Fn(DeleteMode, &mut Window, &mut App)>;
type ExecuteLabel = Rc<dyn Fn(DeleteMode, &str, &App) -> SharedString>;
type LedgerLine = Rc<dyn Fn(DeleteMode, &App) -> SharedString>;
type RetryHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct OtherAction {
    pub label: SharedString,
    pub loading: bool,
    pub run: RetryHandler,
}

/// The review shown before any delete: a summary, every path, Trash or
/// permanent, and one more question before a permanent delete. Its owner
/// keeps the plan current through `update`.
pub struct DeleteReview {
    pub title: Option<SharedString>,
    pub description: Option<SharedString>,
    pub items: Rc<[ReviewItem]>,
    pub groups: Vec<ReviewGroup>,
    pub total_bytes: u64,
    pub warnings: Vec<SharedString>,
    /// `Some` while the plan is being built, with what it is waiting for.
    pub loading: Option<SharedString>,
    pub error: Option<SharedString>,
    /// Set when the plan can be built again, which replaces the plan's body.
    pub on_retry: Option<RetryHandler>,
    pub executing: bool,
    pub progress: Option<CleanupProgress>,
    pub mode: DeleteMode,
    pub on_remove: Option<RemoveHandler>,
    pub execute_label: Option<ExecuteLabel>,
    /// Replaces the summary band, and stays while the plan is being built.
    pub header: Option<Visual>,
    /// Another way to do the same, offered beside the main action.
    pub other: Option<OtherAction>,
    /// Replaces the line that counts what goes.
    pub ledger: Option<LedgerLine>,
    /// What stands above the cause when the plan cannot be built.
    pub failure: Option<SharedString>,
    pub height: Pixels,
    /// Drawn below the paths, e.g. the ones the plan left out.
    pub notes: Option<Visual>,
    /// The plan is being built again while its rows stay on screen.
    pub refreshing: bool,
    on_execute: ExecuteHandler,
    expanded: HashSet<SharedString>,
    asking: Option<Task<()>>,
}

impl DeleteReview {
    pub fn new(
        mode: DeleteMode,
        on_execute: impl Fn(DeleteMode, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            title: None,
            description: None,
            items: Rc::new([]),
            groups: Vec::new(),
            total_bytes: 0,
            warnings: Vec::new(),
            loading: None,
            error: None,
            on_retry: None,
            executing: false,
            progress: None,
            mode,
            on_remove: None,
            execute_label: None,
            header: None,
            other: None,
            ledger: None,
            failure: None,
            height: px(560.),
            notes: None,
            refreshing: false,
            on_execute: Rc::new(on_execute),
            expanded: HashSet::new(),
            asking: None,
        }
    }

    fn count(&self) -> usize {
        if self.groups.is_empty() {
            self.items.len()
        } else {
            self.groups.iter().map(|group| group.items.len()).sum()
        }
    }

    fn all_items(&self) -> impl Iterator<Item = &ReviewItem> {
        self.groups
            .iter()
            .flat_map(|group| &group.items)
            .chain(self.items.iter().filter(|_| self.groups.is_empty()))
    }

    fn has_size(&self) -> bool {
        self.total_bytes > 0 || self.all_items().any(|item| !item.size.is_empty())
    }

    fn can_execute(&self) -> bool {
        !self.executing
            && !self.refreshing
            && self.loading.is_none()
            && self.count() > 0
            && !(self.error.is_some() && self.on_retry.is_some())
    }

    fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_execute() {
            return;
        }
        let (mode, on_execute) = (self.mode, self.on_execute.clone());
        if mode == DeleteMode::Trash {
            on_execute(mode, window, cx);
            return;
        }
        let request = ConfirmRequest {
            title: t(cx, "cleanup.confirmPermanentTitle"),
            message: t_count(
                cx,
                "cleanup.confirmPermanentBody",
                self.count() as u64,
                &[("size", &bytes(self.total_bytes))],
            ),
            ok_label: t(cx, "cleanup.deletePermanently"),
            danger: true,
        };
        let answer = confirm(request, window, cx);
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            if !answer.await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if this.can_execute() {
                    on_execute(mode, window, cx);
                }
            });
        }));
    }

    fn summary(&self, cx: &App) -> Option<AnyElement> {
        if let Some(header) = &self.header {
            return Some(header(cx));
        }
        let total = self.count();
        if total == 0 {
            return None;
        }
        let mode = self.mode;
        let value = self
            .has_size()
            .then(|| SharedString::from(bytes(self.total_bytes)));
        let items_label = |count_of: usize| {
            t_count(
                cx,
                "cleanup.reviewItemCount",
                count_of as u64,
                &[("formatted", &count(count_of as u64))],
            )
        };
        let summary = match self.groups.as_slice() {
            [group] => ReviewSummary {
                label: None,
                visual: group
                    .visual
                    .as_ref()
                    .map_or_else(|| review_icon(mode, cx), |visual| visual(cx)),
                title: group.title.clone(),
                subtitle: Some(group.subtitle.clone().unwrap_or_else(|| {
                    t_count(cx, "apps.groupCount", group.items.len() as u64, &[])
                })),
                value,
                meta: Some(mode_label(mode, cx)),
            },
            [_, ..] => ReviewSummary {
                label: None,
                visual: review_icon(mode, cx),
                title: t_count(
                    cx,
                    "cleanup.reviewGroupCount",
                    self.groups.len() as u64,
                    &[("formatted", &count(self.groups.len() as u64))],
                ),
                subtitle: Some(items_label(total)),
                value,
                meta: Some(mode_label(mode, cx)),
            },
            [] => {
                let (title, subtitle) = items_summary(&self.items, cx);
                ReviewSummary {
                    label: None,
                    visual: review_icon(mode, cx),
                    title: title.unwrap_or_else(|| items_label(total)),
                    subtitle,
                    value: match &*self.items {
                        [only] if !only.size.is_empty() => Some(only.size.clone()),
                        _ => value,
                    },
                    meta: Some(mode_label(mode, cx)),
                }
            }
        };
        Some(review_summary(summary, cx).into_any_element())
    }

    fn ledger(&self, cx: &App) -> SharedString {
        if let Some(line) = &self.ledger {
            return line(self.mode, cx);
        }
        let total = self.count() as u64;
        let formatted = count(total);
        let mode = mode_label(self.mode, cx);
        if self.has_size() {
            t_with(
                cx,
                if total == 1 {
                    "cleanup.ledgerOne"
                } else {
                    "cleanup.ledgerMany"
                },
                &[
                    ("count", &formatted),
                    ("size", &bytes(self.total_bytes)),
                    ("mode", &mode),
                ],
            )
        } else {
            t_count(
                cx,
                "cleanup.ledgerNoSize",
                total,
                &[("formatted", &formatted), ("mode", &mode)],
            )
        }
    }

    // shortcut: an open group draws every row it holds, switch to one flat
    // virtual list if a group can hold thousands of paths.
    fn group_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.executing || self.loading.is_some();
        div()
            .id("review-groups")
            .role(Role::List)
            .flex()
            .flex_col()
            .flex_auto()
            .min_h_0()
            .overflow_y_scrollbar()
            .gap(px(4.))
            .children(
                self.groups
                    .iter()
                    .map(|group| {
                        let open = self.expanded.contains(&group.key);
                        self.group(group, open, locked, cx)
                    })
                    .collect::<Vec<_>>(),
            )
    }

    fn group(
        &self,
        group: &ReviewGroup,
        open: bool,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let expandable = !group.items.is_empty();
        let key = group.key.clone();
        let count_label = t_count(cx, "apps.groupCount", group.items.len() as u64, &[]);
        let meta = match &group.subtitle {
            Some(subtitle) => format!("{subtitle} · {count_label}").into(),
            None => count_label,
        };
        let toggle = control("toggle", None, cx)
            .accessibility_label(group.title.clone())
            .aria_expanded(open)
            .disabled(!expandable)
            .w_full()
            .flex_row_dir(cx)
            .justify_start_dir(cx)
            .gap(px(12.))
            .px(px(10.))
            .py(px(8.))
            .rounded(RADIUS_MD)
            .hover(|style| style.bg(colors.row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.expanded.remove(&key) {
                    this.expanded.insert(key.clone());
                }
                cx.notify();
            }))
            .children(group.visual.as_ref().map(|visual| visual(cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_baseline()
                            .gap(px(8.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(FS_META)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(relative(1.3))
                                    .child(group.title.clone()),
                            )
                            .children(group.aside.clone().map(|aside| {
                                div()
                                    .flex_none()
                                    .text_size(FS_MICRO)
                                    .text_color(colors.muted)
                                    .child(aside)
                            })),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(FS_MICRO)
                            .line_height(relative(1.25))
                            .text_color(colors.muted)
                            .child(meta),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(FS_META)
                    .font_weight(FontWeight::MEDIUM)
                    .child(group.size.clone()),
            )
            .child(DisclosureChevron::new(open).idle(!expandable).size(14.));
        let rows: Vec<_> = group
            .items
            .iter()
            .map(|item| review_row(item, self.on_remove.clone(), locked, cx).into_any_element())
            .collect();
        div()
            .id(group.key.clone())
            .role(Role::ListItem)
            .flex_none()
            .rounded(RADIUS_MD)
            .when(open, |this| this.bg(colors.row_expanded))
            .child(toggle)
            .child(Collapse::new(
                "items",
                open,
                div().px(px(10.)).pb(px(8.)).children(rows),
            ))
    }
}

/// A single path is named by its file; more are told apart by whether any
/// still needs a look. The title is `None` when the plain count names them.
fn items_summary(items: &[ReviewItem], cx: &App) -> (Option<SharedString>, Option<SharedString>) {
    if let [only] = items {
        let parent = Some(parent_path(&only.path)).filter(|parent| !parent.is_empty());
        let title = (only.display.is_none() && parent.is_some())
            .then(|| SharedString::from(short_name(&only.path).to_owned()));
        return (
            title,
            parent.map(|parent| ltr(compact_path(parent, 44)).into()),
        );
    }
    let unsafe_count = items
        .iter()
        .filter(|item| {
            item.safety
                .as_ref()
                .is_some_and(|safety| !safety.is_empty() && safety != "safe")
        })
        .count() as u64;
    let subtitle = if unsafe_count > 0 {
        t_count(
            cx,
            "cleanup.reviewNeedsReview",
            unsafe_count,
            &[("formatted", &count(unsafe_count))],
        )
    } else {
        t(cx, "cleanup.reviewAllSafe")
    };
    (None, Some(subtitle))
}

impl Modal for DeleteReview {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(
            self.title
                .clone()
                .unwrap_or_else(|| t(cx, "cleanup.review")),
        );
        frame.description = self.description.clone();
        frame.width = DIALOG_LG;
        frame.height =
            Some((window.viewport_size().height - TITLEBAR_HEIGHT - px(48.)).min(self.height));
        frame.busy = self.executing;
        frame
    }
}

impl Render for DeleteReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().flex().flex_col().flex_1().min_h_0().gap(px(12.));
        let header = self.header.as_ref().map(|header| header(cx));
        let body = if let Some(label) = &self.loading {
            body.when(header.is_none(), |body| body.justify_center())
                .children(header)
                .child(InlineLoading::new(label.clone()))
        } else if let Some((error, retry)) = self.error.clone().zip(self.on_retry.clone()) {
            body.children(header).child(review_error(
                self.failure
                    .clone()
                    .unwrap_or_else(|| t(cx, "errors.generic")),
                error,
                move |window, cx| retry(window, cx),
                cx,
            ))
        } else {
            let this = cx.entity();
            let locked = self.executing || self.refreshing;
            let bare = self.count() == 0 && self.notes.is_some();
            body.children(self.summary(cx))
                .when(!bare, |body| body.child(review_ledger(self.ledger(cx), cx)))
                .map(|body| match self.groups.as_slice() {
                    _ if bare => body,
                    [] => body.child(review_list(
                        self.items.clone(),
                        self.on_remove.clone(),
                        locked,
                    )),
                    [group] => body.child(review_list(
                        group.items.clone().into(),
                        self.on_remove.clone(),
                        locked,
                    )),
                    _ => body.child(self.group_list(cx)),
                })
                .children(self.notes.as_ref().map(|notes| notes(cx)))
                .children(
                    self.warnings
                        .iter()
                        .map(|warning| review_warning(warning.clone(), cx)),
                )
                .when(!bare, |body| {
                    body.child(delete_mode_field(
                        self.mode,
                        self.progress,
                        self.error.clone(),
                        move |mode, _, cx| {
                            this.update(cx, |this, cx| {
                                this.mode = mode;
                                cx.notify();
                            });
                        },
                        cx,
                    ))
                })
        };
        let size = bytes(self.total_bytes);
        let label = match (&self.execute_label, self.mode) {
            (Some(label), mode) => label(mode, &size, cx),
            (None, DeleteMode::Permanent) => {
                t_with(cx, "cleanup.executeDelete", &[("size", &size)])
            }
            (None, DeleteMode::Trash) => t_with(cx, "cleanup.executeTrash", &[("size", &size)]),
        };
        dialog_content().child(body).child(
            dialog_actions(cx)
                .child(
                    Button::new("review-cancel", t(cx, "common.cancel"))
                        .variant(ButtonVariant::Ghost)
                        .disabled(self.executing)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .children(self.other.clone().map(|other| {
                    Button::new("review-other", other.label)
                        .variant(ButtonVariant::Ghost)
                        .disabled(self.executing && !other.loading)
                        .loading(other.loading)
                        .on_click(move |_, window, cx| (other.run)(window, cx))
                }))
                .child(
                    Button::new("review-execute", label)
                        .variant(match self.mode {
                            DeleteMode::Permanent => ButtonVariant::Danger,
                            DeleteMode::Trash => ButtonVariant::Primary,
                        })
                        .disabled(!self.can_execute())
                        .loading(
                            self.executing && !self.other.as_ref().is_some_and(|it| it.loading),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))),
                ),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultTone {
    Success,
    Warning,
    Error,
}

pub struct CleanupFailure {
    pub path: String,
    pub message: SharedString,
}

/// What a cleanup did, in the caller's words where the defaults do not fit.
pub struct CleanupSummary {
    pub title: Option<SharedString>,
    pub description: Option<SharedString>,
    /// Replaces the "could not be removed" line when the run removes nothing.
    pub failed_label: Option<SharedString>,
    pub tone: Option<ResultTone>,
    pub removed: u64,
    pub failed: u64,
    pub bytes: u64,
    pub before_bytes: u64,
    pub mode: DeleteMode,
    pub errors: Vec<CleanupFailure>,
    pub show_trash: Option<bool>,
    pub hide_zero_bytes: bool,
}

impl CleanupSummary {
    pub fn new(mode: DeleteMode, removed: u64, failed: u64, bytes: u64) -> Self {
        Self {
            title: None,
            description: None,
            failed_label: None,
            tone: None,
            removed,
            failed,
            bytes,
            before_bytes: 0,
            mode,
            errors: Vec::new(),
            show_trash: None,
            hide_zero_bytes: false,
        }
    }

    fn tone(&self) -> ResultTone {
        self.tone.unwrap_or(match (self.failed, self.removed) {
            (0, _) => ResultTone::Success,
            (_, 0) => ResultTone::Error,
            _ => ResultTone::Warning,
        })
    }

    /// The heading, also used to call the reader back from another app.
    pub fn title(&self, cx: &App) -> SharedString {
        self.title.clone().unwrap_or_else(|| {
            t(
                cx,
                match self.tone() {
                    ResultTone::Success => "cleanup.resultTitle",
                    ResultTone::Warning => "cleanup.resultPartialTitle",
                    ResultTone::Error => "cleanup.resultFailedTitle",
                },
            )
        })
    }

    fn description(&self, cx: &App) -> SharedString {
        self.description.clone().unwrap_or_else(|| {
            let key = match (self.mode, self.removed) {
                (DeleteMode::Permanent, 1) => "cleanup.resultDeletedOne",
                (DeleteMode::Permanent, _) => "cleanup.resultDeletedMany",
                (DeleteMode::Trash, 1) => "cleanup.resultMovedOne",
                (DeleteMode::Trash, _) => "cleanup.resultMovedMany",
            };
            t_with(cx, key, &[("count", &count(self.removed))])
        })
    }

    fn shows_figure(&self) -> bool {
        self.bytes > 0 || !(self.hide_zero_bytes || (self.removed == 0 && self.failed > 0))
    }

    fn shows_trash(&self) -> bool {
        self.show_trash
            .unwrap_or(self.mode == DeleteMode::Trash && self.removed > 0)
    }
}

const ERRORS_SHOWN: usize = 8;

/// The summary shown after any cleanup.
pub struct CleanupResult {
    summary: CleanupSummary,
    pub activity: Option<CleanupActivity>,
    /// What the run changed, for a result that is a set of edits, not bytes.
    pub details: Option<Visual>,
    /// A follow-up the run needs, kept in view above the buttons.
    pub notice: Option<Visual>,
    /// Extra actions before Done.
    pub actions: Option<Visual>,
    pub feedback: Entity<Feedback>,
    pub width: Pixels,
    on_show_trash: RetryHandler,
    show_all_errors: bool,
}

impl CleanupResult {
    pub fn new(
        summary: CleanupSummary,
        on_show_trash: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            summary,
            activity: None,
            details: None,
            notice: None,
            actions: None,
            feedback: cx.new(|_| Feedback::default()),
            width: DIALOG_SM,
            on_show_trash: Rc::new(on_show_trash),
            show_all_errors: false,
        }
    }

    fn meter(&self, cx: &App) -> impl IntoElement + use<> {
        let colors = tokens(cx);
        let (freed, before) = (self.summary.bytes, self.summary.before_bytes);
        let total = before.max(freed).max(1);
        let remaining = before.saturating_sub(freed);
        let share = ((remaining as f64 / total as f64) as f32).max(0.06);
        let arrow = if LayoutDirection::global(cx).is_rtl() {
            "←"
        } else {
            "→"
        };
        div()
            .w_full()
            .mt(px(20.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .gap(px(2.))
                    .h(px(8.))
                    .rounded(PILL)
                    .overflow_hidden()
                    .bg(colors.surface_sunken)
                    .when(remaining > 0, |this| {
                        this.child(
                            div()
                                .flex_none()
                                .h_full()
                                .w(relative(share))
                                .rounded_s(px(4.), cx)
                                .bg(colors.muted.alpha(0.38)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .rounded_e(px(4.), cx)
                            .when(remaining == 0, |this| this.rounded_s(px(4.), cx))
                            .bg(colors.positive),
                    ),
            )
            .child(
                div()
                    .flex_row_dir(cx)
                    .justify_between()
                    .gap(px(12.))
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(bytes(total))
                    .child(format!("{arrow} {}", bytes(remaining))),
            )
    }

    fn failures(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let summary = &self.summary;
        let shown = if self.show_all_errors {
            summary.errors.len()
        } else {
            ERRORS_SHOWN
        };
        let hidden = summary.errors.len().saturating_sub(shown) as u64;
        let label = summary
            .failed_label
            .clone()
            .unwrap_or_else(|| t_count(cx, "cleanup.resultFailed", summary.failed, &[]));
        div()
            .w_full()
            .mt(px(16.))
            .p(px(12.))
            .rounded(RADIUS_SM)
            .bg(colors.negative.alpha(0.06))
            .map(|this| {
                if LayoutDirection::global(cx).is_rtl() {
                    this.text_right()
                } else {
                    this.text_left()
                }
            })
            .child(super::form_error(label, cx))
            .children(summary.errors.iter().take(shown).map(|failure| {
                div()
                    .py(px(4.))
                    .text_size(FS_MICRO)
                    .when(!failure.path.is_empty(), |this| {
                        this.child(cut_text(
                            SharedString::from(failure.path.clone()),
                            ltr(&failure.path),
                            ltr(&failure.path),
                        ))
                    })
                    .child(
                        div()
                            .text_color(colors.muted)
                            .child(failure.message.clone()),
                    )
            }))
            .when(hidden > 0, |this| {
                this.child(
                    div().flex().child(
                        TextButton::new(
                            "show-errors",
                            t_count(cx, "cleanup.resultShowMoreErrors", hidden, &[]),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_all_errors = true;
                            cx.notify();
                        })),
                    ),
                )
            })
    }

    fn all_time(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let activity = self
            .activity
            .as_ref()
            .filter(|activity| activity.session_count > 0)?;
        let [deleted, trashed, unknown] = [
            activity.deleted_bytes,
            activity.trashed_bytes,
            activity.unknown_bytes,
        ]
        .map(bytes);
        let args: &[(&str, &str)] = &[
            ("deleted", &deleted),
            ("trashed", &trashed),
            ("unknown", &unknown),
        ];
        let colors = tokens(cx);
        Some(
            div()
                .w_full()
                .mt(px(16.))
                .px(px(14.))
                .py(px(10.))
                .rounded(RADIUS_SM)
                .bg(colors.surface_sunken)
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(t_with(
                    cx,
                    if activity.unknown_bytes > 0 {
                        "cleanup.activityAllTimeUnknown"
                    } else {
                        "cleanup.activityAllTime"
                    },
                    args,
                )),
        )
    }
}

impl Modal for CleanupResult {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(self.summary.title(cx));
        frame.bare = true;
        frame.width = self.width;
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for CleanupResult {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let counted = gpui_base::Presence::new("freed", true)
            .transition(
                gpui_base::motion::Transition::new(Duration::from_millis(620))
                    .ease(|progress: f32| 1. - (1. - progress).powi(3)),
            )
            .sample(window, cx)
            .progress;
        let colors = tokens(cx).clone();
        let summary = &self.summary;
        let (mark, ground, ink) = match summary.tone() {
            ResultTone::Success => ("check-bold", colors.positive.alpha(0.12), colors.positive),
            ResultTone::Warning => (
                "warning-bold",
                colors.warning_mark.alpha(0.14),
                colors.warning,
            ),
            ResultTone::Error => (
                "warning-circle-bold",
                colors.negative.alpha(0.12),
                colors.negative,
            ),
        };
        let figure = summary.shows_figure().then(|| {
            div()
                .mt(px(6.))
                .text_size(FS_FIGURE)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.1))
                .child(bytes((summary.bytes as f64 * f64::from(counted)) as u64))
        });
        let shows_trash = summary.shows_trash();
        let on_show_trash = self.on_show_trash.clone();
        let body = dialog_body()
            .items_center()
            .text_center()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(44.))
                    .mb(px(12.))
                    .rounded(PILL)
                    .bg(ground)
                    .child(icon(mark, px(22.), ink)),
            )
            .child(dialog_title(summary.title(cx)))
            .children(figure)
            .child(
                div()
                    .mt(px(6.))
                    .text_size(FS_BODY)
                    .text_color(colors.text_soft)
                    .child(summary.description(cx)),
            )
            .when(summary.bytes > 0, |this| this.child(self.meter(cx)))
            .when(shows_trash, |this| {
                this.child(
                    div()
                        .mt(px(14.))
                        .max_w(px(290.))
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(t(cx, "cleanup.resultTrashNote")),
                )
            })
            .children(self.details.as_ref().map(|details| details(cx)))
            .when(summary.failed > 0, |this| this.child(self.failures(cx)))
            .children(self.all_time(cx));
        dialog_content()
            .relative()
            .child(body)
            .children(self.notice.as_ref().map(|notice| notice(cx)))
            .child(
                dialog_actions(cx)
                    .mt(px(20.))
                    .children(self.actions.as_ref().map(|actions| actions(cx)))
                    .when(shows_trash, |this| {
                        this.child(
                            Button::new("show-trash", t(cx, "cleanup.showTrash"))
                                .on_click(move |_, window, cx| on_show_trash(window, cx)),
                        )
                    })
                    .child(
                        Button::new("result-done", t(cx, "cleanup.done"))
                            .variant(ButtonVariant::Primary)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(-8.))
                    .inset_e(px(-8.), cx)
                    .child(dialog_close(false, cx)),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportTarget {
    /// A scan; `true` when a folder is in focus and can be exported alone.
    Scan(bool),
    Cleanup,
    Comparison,
}

#[derive(Clone, Copy)]
pub struct ExportChoice {
    pub format: ExportFormat,
    /// Only the folder in focus, not the whole scan.
    pub focus_only: bool,
    pub max_depth: u32,
}

#[derive(Clone)]
pub struct ExportedReport {
    pub path: String,
    pub rows: u64,
    pub bytes: u64,
}

type RevealHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type ExportHandler =
    Rc<dyn Fn(ExportChoice, &mut Window, &mut App) -> Task<Result<Option<ExportedReport>, String>>>;

/// Picks a report's format and scope. The caller's `on_save` asks where to
/// put it and writes it; `None` means the reader cancelled that.
pub struct ExportDialog {
    target: ExportTarget,
    choice: ExportChoice,
    exported: Option<ExportedReport>,
    saving: Option<Task<()>>,
    pub feedback: Entity<Feedback>,
    on_save: ExportHandler,
    on_reveal: RevealHandler,
}

impl ExportDialog {
    pub fn new(
        target: ExportTarget,
        on_save: impl Fn(
            ExportChoice,
            &mut Window,
            &mut App,
        ) -> Task<Result<Option<ExportedReport>, String>>
        + 'static,
        on_reveal: impl Fn(&str, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            target,
            choice: ExportChoice {
                format: ExportFormat::Csv,
                focus_only: target == ExportTarget::Scan(true),
                max_depth: 4,
            },
            exported: None,
            saving: None,
            feedback: cx.new(|_| Feedback::default()),
            on_save: Rc::new(on_save),
            on_reveal: Rc::new(on_reveal),
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            return;
        }
        let saving = (self.on_save.clone())(self.choice, window, cx);
        self.saving = Some(cx.spawn(async move |this, cx| {
            let saved = saving.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = None;
                match saved {
                    Ok(report) => this.exported = report,
                    Err(error) => {
                        let message = Message::failure(error, cx);
                        this.feedback
                            .update(cx, |feedback, cx| feedback.notify(None, message, cx));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn saved(&self, report: &ExportedReport, cx: &App) -> Div {
        let colors = tokens(cx);
        div()
            .flex_row_dir(cx)
            .items_start()
            .gap(px(10.))
            .text_size(FS_MICRO)
            .text_color(colors.muted)
            .child(sr_status(t(cx, "export.successTitle")))
            .child(icon("folder-open-bold", px(16.), colors.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t(cx, "export.successTitle"))
                    .child(
                        cut_text("saved-path", ltr(&report.path), ltr(&report.path))
                            .text_color(colors.text),
                    )
                    .child(div().text_size(FS_META).child(t_with(
                        cx,
                        "export.successBody",
                        &[
                            ("rows", &count(report.rows)),
                            ("size", &bytes(report.bytes)),
                        ],
                    ))),
            )
    }

    fn options(&self, cx: &mut Context<Self>) -> Div {
        let field = |label: SharedString, control: AnyElement, cx: &App| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(label, cx))
                .child(control)
        };
        let set = |cx: &mut Context<Self>, change: fn(&mut ExportChoice, u32)| {
            let this = cx.entity();
            move |value: u32, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    change(&mut this.choice, value);
                    cx.notify();
                });
            }
        };
        const FORMATS: [(ExportFormat, &str); 3] = [
            (ExportFormat::Csv, "CSV"),
            (ExportFormat::Json, "JSON"),
            (ExportFormat::Markdown, "Markdown"),
        ];
        let format = FORMATS
            .iter()
            .position(|(format, _)| format.extension() == self.choice.format.extension())
            .unwrap_or_default() as u32;
        let formats = SegmentedControl::new(
            "export-format",
            t(cx, "export.format"),
            format,
            (0u32..)
                .zip(FORMATS)
                .map(|(index, (_, label))| Segment::new(index, label)),
            set(cx, |choice, index| {
                choice.format = FORMATS[index as usize].0;
            }),
        )
        .wide();
        let options = div().flex().flex_col().gap(px(14.)).child(field(
            t(cx, "export.format"),
            formats.into_any_element(),
            cx,
        ));
        let ExportTarget::Scan(has_focus) = self.target else {
            return options;
        };
        let scope = SegmentedControl::new(
            "export-scope",
            t(cx, "export.scope"),
            u32::from(self.choice.focus_only),
            [
                Segment::new(1, t(cx, "export.scopeFocus")),
                Segment::new(0, t(cx, "export.scopeFull")),
            ],
            set(cx, |choice, focus| choice.focus_only = focus == 1),
        )
        .wide();
        let depths = [2u32, 4, 8, 64].map(|depth| {
            SelectOption::new(
                depth,
                if depth == 64 {
                    t(cx, "export.depthAll")
                } else {
                    t_count(cx, "export.depthLevels", u64::from(depth), &[])
                },
            )
        });
        options
            .when(has_focus, |this| {
                this.child(field(t(cx, "export.scope"), scope.into_any_element(), cx))
            })
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().child(t(cx, "export.depth")))
                    .child(div().flex_none().w(px(192.)).child(Select::new(
                        "export-depth",
                        t(cx, "export.depth"),
                        self.choice.max_depth,
                        depths,
                        set(cx, |choice, depth| choice.max_depth = depth),
                    ))),
            )
    }
}

/// "Reveal in Finder", or this system's own file manager.
pub fn reveal_label(cx: &App) -> SharedString {
    t(
        cx,
        if cfg!(target_os = "macos") {
            "common.revealFinder"
        } else if cfg!(windows) {
            "common.revealExplorer"
        } else {
            "common.reveal"
        },
    )
}

impl Modal for ExportDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "export.dialogTitle"));
        frame.description = Some(t(
            cx,
            match self.target {
                ExportTarget::Scan(_) => "export.scanSubtitle",
                ExportTarget::Cleanup => "export.cleanupSubtitle",
                ExportTarget::Comparison => "export.comparisonSubtitle",
            },
        ));
        frame.width = px(460.);
        frame.busy = self.saving.is_some();
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for ExportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = dialog_content();
        if let Some(report) = &self.exported {
            let (path, on_reveal) = (report.path.clone(), self.on_reveal.clone());
            return content.child(self.saved(report, cx)).child(
                dialog_actions(cx)
                    .child(
                        Button::new("export-reveal", reveal_label(cx))
                            .variant(ButtonVariant::Ghost)
                            .on_click(move |_, window, cx| on_reveal(&path, window, cx)),
                    )
                    .child(
                        Button::new("export-done", t(cx, "cleanup.done"))
                            .variant(ButtonVariant::Primary)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            );
        }
        let saving = self.saving.is_some();
        content.child(self.options(cx)).child(
            dialog_actions(cx)
                .child(
                    Button::new("export-cancel", t(cx, "common.cancel"))
                        .variant(ButtonVariant::Ghost)
                        .disabled(saving)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("export-save", t(cx, "export.saveAction"))
                        .variant(ButtonVariant::Primary)
                        .loading(saving)
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_tells_a_partial_run_from_a_failed_one() {
        let run =
            |removed, failed, bytes| CleanupSummary::new(DeleteMode::Trash, removed, failed, bytes);
        assert_eq!(run(2, 0, 9).tone(), ResultTone::Success);
        assert_eq!(run(2, 1, 9).tone(), ResultTone::Warning);
        assert_eq!(run(0, 1, 0).tone(), ResultTone::Error);
        assert!(run(1, 0, 0).shows_figure());
        assert!(!run(0, 1, 0).shows_figure());
        assert!(run(1, 0, 0).shows_trash());
        assert!(!run(0, 1, 0).shows_trash());
    }

    #[test]
    fn a_review_runs_only_a_ready_plan() {
        let mut review = DeleteReview::new(DeleteMode::Trash, |_, _, _| {});
        assert!(!review.can_execute());
        review.items = Rc::new([ReviewItem::default()]);
        assert!(review.can_execute());
        review.error = Some("failed".into());
        assert!(review.can_execute());
        review.on_retry = Some(Rc::new(|_, _| {}));
        assert!(!review.can_execute());
        review.error = None;
        review.loading = Some("planning".into());
        assert!(!review.can_execute());
        review.loading = None;
        review.executing = true;
        assert!(!review.can_execute());
    }
}
