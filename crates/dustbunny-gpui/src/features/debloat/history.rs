//! Every run that changed the system, and putting its changes back.

use super::row::risk_name;
use super::{
    DebloatPage, Restoring, Undo, logic, relaunch_label, relaunch_shell, relaunches, restart_name,
    shift, state_name, tweak_text,
};
use crate::components::{
    Button, ButtonVariant, DIALOG_LG, DialogFrame, DisclosureItem, EmptyState, Feedback,
    FeedbackTone, IconButton, Illustration, Message, Modal, TagTone, dialog_body, dialog_close,
    dialog_content, dialog_title, open_modal, row_feedback, tag,
};
use crate::format::{ago_of, count};
use crate::i18n::{t, t_count, t_with};
use crate::store::store;
use crate::theme::{FS_META, FS_MICRO, tokens};
use dustbunny_core::debloat::{
    HistoryItem, HistoryKind, HistoryRecord, ItemStatus, RecordStatus, Restart,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement,
    ParentElement as _, Render, Role, SharedString, Subscription, WeakEntity, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;

const SHOWN: usize = 25;

pub struct HistoryDialog {
    page: Entity<DebloatPage>,
    expanded: HashSet<String>,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

impl HistoryDialog {
    pub fn open(page: Entity<DebloatPage>, window: &mut Window, cx: &mut App) -> WeakEntity<Self> {
        let shared = store(cx);
        let dialog = cx.new(|cx| {
            let feedback = cx.new(|_| Feedback::default());
            Self {
                expanded: HashSet::new(),
                _subscriptions: [
                    cx.observe(&page, |_, _, cx| cx.notify()),
                    cx.observe(&shared, |_, _, cx| cx.notify()),
                    cx.observe(&feedback, |_, _, cx| cx.notify()),
                ],
                page,
                feedback,
            }
        });
        let weak = dialog.downgrade();
        // The page that opens this is being updated, and the frame reads it.
        window.defer(cx, move |window, cx| {
            open_modal(dialog, window, cx);
        });
        weak
    }

    pub fn tell(&self, slot: Option<SharedString>, message: Message, cx: &mut Context<Self>) {
        self.feedback
            .update(cx, |feedback, cx| feedback.notify(slot, message, cx));
    }

    pub fn forget(&self, row: SharedString, cx: &mut Context<Self>) {
        self.feedback
            .update(cx, |feedback, cx| feedback.dismiss(&Some(row), cx));
    }

    pub fn item_restored(&self, row: SharedString, record: &HistoryRecord, cx: &mut Context<Self>) {
        let item = record.items.first();
        let message = match item.filter(|item| item.status == ItemStatus::Changed) {
            None => {
                let message =
                    Message::new(FeedbackTone::Error).title(t(cx, "debloat.restoreFailed"));
                match item.filter(|item| !item.message.is_empty()) {
                    Some(item) => message.text(item.message.clone()),
                    None => message,
                }
            }
            Some(item) => {
                let state = state_name(&item.after_label, cx);
                let mut text =
                    t_with(cx, "debloat.restoreItemDone", &[("state", &state)]).to_string();
                if record.requires_restart != Restart::None {
                    text = format!("{text} · {}", restart_name(record.requires_restart, cx));
                }
                let message = Message::new(FeedbackTone::Success).text(text);
                if relaunches(record) {
                    let (feedback, slot) = (self.feedback.clone(), row.clone());
                    message.action(relaunch_label(record.platform, cx), move |_, cx| {
                        relaunch_shell(&feedback, Some(slot.clone()), cx);
                    })
                } else {
                    message
                }
            }
        };
        self.tell(Some(row), message, cx);
    }

    fn restore(&self, what: Restoring, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.page
            .update(cx, |page, cx| page.ask_restore(what, name, window, cx));
    }

    fn head(&self, saved: u64, cx: &mut Context<Self>) -> Div {
        let page = self.page.read(cx);
        let busy = page.is_busy();
        let whole_run = page.run.as_ref().filter(|(_, row)| row.is_none());
        let progress = whole_run.and_then(|(run, _)| run.draw(true, cx));
        let action = match progress {
            Some(progress) => Some(div().w(px(160.)).child(progress).into_any_element()),
            None if saved > 0 => Some(
                Button::new(
                    "restore-everything",
                    t_with(cx, "debloat.restoreAllCount", &[("count", &count(saved))]),
                )
                .small()
                .variant(ButtonVariant::Subtle)
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restore(Restoring::All, "", window, cx);
                }))
                .into_any_element(),
            ),
            None => None,
        };
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .mb(px(22.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(dialog_title(t(cx, "debloat.historyTitle"))),
            )
            .children(action)
            .child(dialog_close(busy, cx))
    }

    fn record(
        &self,
        record: &HistoryRecord,
        undo: &[Undo],
        cx: &mut Context<Self>,
    ) -> DisclosureItem {
        let colors = tokens(cx).clone();
        let busy = self.page.read(cx).is_busy();
        let open = self.expanded.contains(&record.id);
        let kind = t(
            cx,
            match record.kind {
                HistoryKind::Apply => "debloat.historyKind.apply",
                HistoryKind::Restore => "debloat.historyKind.restore",
                HistoryKind::RestoreAll => "debloat.historyKind.restoreAll",
            },
        );
        let (status, tone) = match record.status {
            RecordStatus::Completed => ("completed", TagTone::Live),
            RecordStatus::Partial => ("partial", TagTone::Warning),
            RecordStatus::Failed => ("failed", TagTone::Danger),
            RecordStatus::Preview => ("preview", TagTone::Quiet),
        };
        let changed = super::counted(record, ItemStatus::Changed);
        let failures = super::counted(record, ItemStatus::Failed);
        let counted = |key, total: u64| {
            (total > 0).then(|| t_count(cx, key, total, &[("formatted", &count(total))]))
        };
        let meta: Vec<_> = [
            counted("debloat.historyChanged", changed),
            counted("debloat.historyFailed", failures),
        ]
        .into_iter()
        .flatten()
        .map(String::from)
        .collect();
        let restored = undo.iter().filter(|it| **it == Undo::Restored).count() as u64;
        let all_restored = changed > 0 && restored == changed;
        let summary = div()
            .flex_1()
            .min_w_0()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::MEDIUM).child(kind.clone()))
            .child(
                div()
                    .text_color(colors.muted)
                    .child(ago_of(&record.finished_at, cx)),
            )
            .child(tag(
                t(cx, &format!("debloat.historyStatus.{status}")),
                tone,
                cx,
            ))
            .when(all_restored, |this| {
                this.child(tag(t(cx, "debloat.restoredTag"), TagTone::Quiet, cx))
            })
            .child(
                div()
                    .ms(gpui::auto(), cx)
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(meta.join(" · ")),
            );
        let pairs = record.items.iter().zip(undo);
        let restorable: Vec<_> = pairs
            .clone()
            .filter(|(_, undo)| **undo == Undo::Restorable)
            .map(|(item, _)| item.tweak_id.clone())
            .collect();
        let items: Vec<_> = pairs
            .map(|(item, undo)| self.item(record, item, *undo, busy, cx))
            .collect();
        let run = record.id.clone();
        let detail = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .pb(px(12.))
            .ps(px(38.), cx)
            .pe(px(14.), cx)
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(record.os_name.clone())
                    .when(record.requires_restart != Restart::None, |this| {
                        this.child(tag(t(cx, "debloat.restartNeeded"), TagTone::Warning, cx))
                    })
                    .when(
                        record.dry_run && record.status != RecordStatus::Preview,
                        |this| this.child(tag(t(cx, "debloat.dryRun"), TagTone::Quiet, cx)),
                    )
                    .when(!restorable.is_empty(), |this| {
                        this.child(
                            IconButton::new(
                                "restore-run",
                                "arrow-counter-clockwise-bold",
                                t(cx, "debloat.restoreThisRun"),
                            )
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let what = Restoring::Run {
                                        record: run.clone(),
                                        tweaks: restorable.clone(),
                                    };
                                    this.restore(what, "", window, cx);
                                },
                            )),
                        )
                    }),
            )
            .children(items)
            .children(record.warnings.iter().map(|warning| {
                div()
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(format!("• {warning}"))
            }));
        let (this, id) = (cx.weak_entity(), record.id.clone());
        DisclosureItem::new(
            record.id.clone(),
            kind,
            open,
            summary,
            move |open, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    if open {
                        this.expanded.insert(id.clone());
                    } else {
                        this.expanded.remove(&id);
                    }
                    cx.notify();
                });
            },
        )
        .content(detail)
    }

    fn item(
        &self,
        record: &HistoryRecord,
        item: &HistoryItem,
        undo: Undo,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let what = Restoring::One {
            record: record.id.clone(),
            tweak: item.tweak_id.clone(),
        };
        let row = what.row().unwrap_or_default();
        let restoring = self
            .page
            .read(cx)
            .run
            .as_ref()
            .is_some_and(|(_, at)| at.as_ref() == Some(&row));
        let name = tweak_text(&item.tweak_id, "name", &item.name, cx);
        let (status, tone) = match item.status {
            ItemStatus::Changed => ("changed", TagTone::Live),
            ItemStatus::Already => ("already", TagTone::Quiet),
            ItemStatus::Failed => ("failed", TagTone::Danger),
            ItemStatus::Skipped => ("skipped", TagTone::Quiet),
            ItemStatus::Preview => ("preview", TagTone::Quiet),
        };
        let side = match undo {
            Undo::Restorable => {
                let named = name.clone();
                Some(
                    Button::new("restore-item", t(cx, "debloat.restore"))
                        .small()
                        .variant(ButtonVariant::Ghost)
                        .disabled(busy)
                        .loading(restoring)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.restore(what.clone(), &named, window, cx);
                        }))
                        .into_any_element(),
                )
            }
            Undo::Restored => {
                let label = t(cx, "debloat.restoredTag");
                Some(tag(label, TagTone::Quiet, cx).into_any_element())
            }
            Undo::None => None,
        };
        div()
            .id(SharedString::from(item.tweak_id.clone()))
            .role(Role::ListItem)
            .py(px(8.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(FS_META)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .child(
                                shift(&item.before_label, &item.after_label, cx)
                                    .mt(px(2.))
                                    .text_color(colors.muted),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(6.))
                            .child(tag(
                                t(cx, &format!("debloat.itemStatus.{status}")),
                                tone,
                                cx,
                            ))
                            .child(tag(risk_name(item.risk, cx), TagTone::Quiet, cx))
                            .children(side),
                    ),
            )
            .when(!item.message.is_empty(), |this| {
                this.child(
                    div()
                        .mt(px(4.))
                        .text_size(FS_MICRO)
                        .text_color(colors.warning)
                        .child(item.message.clone()),
                )
            })
            .children(row_feedback(&self.feedback, row, cx))
            .into_any_element()
    }
}

impl Modal for HistoryDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "debloat.historyTitle"));
        frame.bare = true;
        frame.width = DIALOG_LG;
        frame.busy = self.page.read(cx).is_busy();
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for HistoryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = store(cx).read(cx).shared.debloat.data.clone();
        let saved = data.as_ref().map_or(0, |data| data.baseline.len()) as u64;
        let head = self.head(saved, cx);
        let rows: Vec<_> = data.map_or_else(Vec::new, |data| {
            let undo = logic::undo_states(&data.history, &data.baseline);
            let shown = data.history.iter().take(SHOWN);
            shown
                .map(|record| self.record(record, &undo[&record.id], cx))
                .collect()
        });
        let body = if rows.is_empty() {
            EmptyState::new(t(cx, "debloat.historyEmpty"))
                .illustration(Illustration::History)
                .into_any_element()
        } else {
            div()
                .id("debloat-runs")
                .role(Role::List)
                .flex_auto()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .overflow_y_scrollbar()
                .children(rows.into_iter().map(|row| div().flex_none().child(row)))
                .into_any_element()
        };
        dialog_content()
            .child(head)
            .child(dialog_body().child(body))
    }
}
