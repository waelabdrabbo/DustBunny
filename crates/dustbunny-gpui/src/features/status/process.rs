//! One app's processes: what they use, and ending them.

use super::processes::{Processes, cell, power, process_icon};
use crate::components::{
    Button, ButtonVariant, ConfirmRequest, DialogFrame, Feedback, FeedbackTone, Message, Modal,
    SectionHeading, Stat, StatLayout, confirm, dialog_actions, dialog_body, dialog_content,
    open_modal, stat_list,
};
use crate::format::{count, ltr, memory, percent, rate};
use crate::i18n::{t, t_count, t_with};
use crate::services::system_status::terminate;
use crate::store::{call, copy_paths};
use crate::theme::{FS_META, FS_SECTION, RADIUS_SM, tokens};
use dustbunny_core::system_status::ProcessEntry;
use gpui::{
    AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _, Render,
    Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::time::Duration;

pub struct ProcessDialog {
    entry: ProcessEntry,
    list: Entity<Processes>,
    page: Entity<Feedback>,
    feedback: Entity<Feedback>,
    copied: bool,
    ending: bool,
    _subscriptions: [Subscription; 2],
}

impl ProcessDialog {
    pub fn open(
        entry: ProcessEntry,
        list: Entity<Processes>,
        page: Entity<Feedback>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let dialog = cx.new(|cx| {
            let feedback = cx.new(|_| Feedback::default());
            Self {
                entry,
                page,
                copied: false,
                ending: false,
                _subscriptions: [
                    cx.observe(&feedback, |_, _, cx| cx.notify()),
                    cx.observe(&list, |this: &mut Self, list, cx| {
                        if let Some(entry) = list.read(cx).find(&this.entry.name) {
                            this.entry = entry.clone();
                            cx.notify();
                        }
                    }),
                ],
                feedback,
                list,
            }
        });
        open_modal(dialog, window, cx);
    }

    fn copy(&mut self, path: String, cx: &mut Context<Self>) {
        copy_paths(&[path], cx);
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_force(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = &self.entry.name;
        let sure = confirm(
            ConfirmRequest {
                title: t_with(cx, "status.forceQuitTitle", &[("name", name)]),
                message: t_with(cx, "status.forceQuitConfirm", &[("name", name)]),
                ok_label: t(cx, "status.forceQuit"),
                danger: true,
            },
            window,
            cx,
        );
        let pids = self.pids();
        cx.spawn_in(window, async move |this, cx| {
            if sure.await {
                let _ = this.update_in(cx, |this, window, cx| this.end(pids, true, window, cx));
            }
        })
        .detach();
    }

    fn pids(&self) -> Vec<u32> {
        if self.entry.children.is_empty() {
            vec![self.entry.pid]
        } else {
            self.entry.children.iter().map(|child| child.pid).collect()
        }
    }

    /// Ends exactly the processes the person was shown.
    fn end(&mut self, pids: Vec<u32>, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| feedback.clear(cx));
        self.ending = true;
        cx.notify();
        let handle = window.window_handle();
        call(
            cx,
            move |_| terminate(&pids, force),
            move |this, result, cx| {
                this.ending = false;
                cx.notify();
                if let Err(error) = result {
                    this.feedback.update(cx, |feedback, cx| {
                        let message = Message::new(FeedbackTone::Error).text(error.message);
                        feedback.notify(None, message, cx);
                    });
                    return;
                }
                let key = if force {
                    "status.forceQuitDone"
                } else {
                    "status.terminateDone"
                };
                let done = t_with(cx, key, &[("name", &this.entry.name)]);
                this.page.update(cx, |feedback, cx| {
                    feedback.notify(None, Message::new(FeedbackTone::Success).text(done), cx);
                });
                let list = this.list.clone();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.close_dialog(cx);
                        list.update(cx, |list, cx| list.refresh(window, cx));
                    });
                });
            },
        );
    }
}

impl Modal for ProcessDialog {
    fn frame(&self, _: &Window, cx: &gpui::App) -> DialogFrame {
        let total = self.entry.process_count as u64;
        let mut frame = DialogFrame::new(&self.entry.name);
        frame.description = Some(t_count(
            cx,
            "status.processDetailSubtitle",
            total,
            &[("pid", &ltr(self.entry.pid)), ("formatted", &count(total))],
        ));
        frame.width = px(560.);
        frame.busy = self.ending;
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for ProcessDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let entry = self.entry.clone();
        let path = entry.app_path.clone().or(entry.exe_path.clone());
        let stat = |key: &str, value: String| Stat {
            label: t(cx, key),
            value: value.into(),
            ..Stat::default()
        };
        let stats = [
            stat("status.columnPid", ltr(entry.pid)),
            stat("status.processor", percent(entry.usage, 1)),
            stat("status.memory", memory(entry.memory_bytes)),
            stat("status.columnPower", power(entry.power_impact)),
            stat("status.diskRead", rate(entry.disk_read_bytes_per_sec)),
            stat("status.diskWrite", rate(entry.disk_write_bytes_per_sec)),
        ];
        let children =
            (!entry.children.is_empty()).then(|| {
                let heads = [
                    "status.columnName",
                    "status.columnPid",
                    "status.processor",
                    "status.memory",
                ];
                let rows = entry.children.iter().map(|child| {
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .rounded(RADIUS_SM)
                        .hover(|style| style.bg(colors.row_hover))
                        .child(
                            cell(true, cx)
                                .font_weight(FontWeight::MEDIUM)
                                .child(div().min_w_0().truncate().child(child.name.clone())),
                        )
                        .children(
                            [
                                ltr(child.pid),
                                percent(child.usage, 1),
                                memory(child.memory_bytes),
                            ]
                            .map(|value| cell(false, cx).text_color(colors.text_soft).child(value)),
                        )
                });
                div()
                    .flex()
                    .flex_col()
                    .child(
                        SectionHeading::new(t(cx, "status.processListHeading"))
                            .nested()
                            .compact()
                            .count(count(entry.process_count as u64)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .max_h(px(220.))
                            .p(px(6.))
                            .rounded(RADIUS_SM)
                            .bg(colors.surface_sunken)
                            .child(
                                div()
                                    .flex_none()
                                    .flex_row_dir(cx)
                                    .text_size(FS_META)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.muted)
                                    .children(heads.into_iter().enumerate().map(|(index, key)| {
                                        cell(index == 0, cx).child(t(cx, key))
                                    })),
                            )
                            .child(
                                div()
                                    .id("process-children")
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .children(rows),
                            ),
                    )
            });
        let hero = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .child(process_icon(&entry, true, cx))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(FS_SECTION)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(entry.name.clone()),
                    )
                    .children(path.as_ref().map(|path| {
                        div()
                            .text_size(FS_META)
                            .text_color(colors.muted)
                            .child(ltr(path))
                    })),
            );
        let copy = path.map(|path| {
            let label = if self.copied {
                "status.copied"
            } else {
                "status.copyPath"
            };
            Button::new("copy-path", t(cx, label))
                .disabled(self.ending)
                .on_click(cx.listener(move |this, _, _, cx| this.copy(path.clone(), cx)))
        });
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(16.))
                    .child(hero)
                    .child(stat_list(stats, StatLayout::Rows, cx).flex_none())
                    .children(children),
            )
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("terminate", t(cx, "status.terminate"))
                            .variant(ButtonVariant::DangerGhost)
                            .disabled(self.ending)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let pids = this.pids();
                                this.end(pids, false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("force-quit", t(cx, "status.forceQuit"))
                            .variant(ButtonVariant::Danger)
                            .disabled(self.ending)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.ask_force(window, cx)),
                            ),
                    )
                    .children(copy)
                    .child(
                        Button::new("close", t(cx, "common.close"))
                            .variant(ButtonVariant::Primary)
                            .disabled(self.ending)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
