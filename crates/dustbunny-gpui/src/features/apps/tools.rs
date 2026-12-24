use crate::chrome::TITLEBAR_HEIGHT;
use crate::components::{
    Button, ButtonVariant, CleanupFailure, CleanupSummary, ConfirmRequest, DialogFrame, Feedback,
    FeedbackPlace, InlineLoading, Modal, Notice, NoticeTone, NoticeVariant, confirm,
    dialog_actions, dialog_body, dialog_content, inline_feedback, open_modal, retry_action,
};
use crate::features::cleanup::{labelled_check, show_result};
use crate::format::{bytes, count};
use crate::i18n::{Locale, t, t_with};
use crate::services::ApiResult;
use crate::services::apps::{
    apps_space_tools_inspect, apps_strip_localizations, apps_thin_binaries,
};
use crate::store::{Loaded, failed, load, remove, settings, store};
use crate::theme::{FS_BODY, FS_META, RADIUS_MD, tokens};
use dustbunny_core::apps::{AppSpaceToolsReport, InstalledAppRecord, SpaceToolResult};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement,
    ParentElement as _, Render, SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_component::WindowExt as _;

const THIN: &str = "apps.spaceTools.thin";
const STRIP: &str = "apps.spaceTools.lproj";

/// Two ways to make one app smaller: drop the processor code it cannot use
/// here, and the languages it is not read in.
pub struct SpaceTools {
    app: InstalledAppRecord,
    report: Loaded<AppSpaceToolsReport>,
    accepted: bool,
    running: Option<&'static str>,
    feedback: Entity<Feedback>,
    _subscription: Subscription,
}

impl SpaceTools {
    pub fn open(app: InstalledAppRecord, window: &mut Window, cx: &mut App) {
        let tools = cx.new(|cx| {
            let feedback = cx.new(|_| Feedback::default());
            let mut this = Self {
                app,
                report: Loaded::default(),
                accepted: false,
                running: None,
                _subscription: cx.observe(&feedback, |_, _, cx| cx.notify()),
                feedback,
            };
            this.inspect(cx);
            this
        });
        open_modal(tools, window, cx);
    }

    fn inspect(&mut self, cx: &mut Context<Self>) {
        let id = self.app.id.clone();
        load(
            self,
            |this| &mut this.report,
            cx,
            move |app| apps_space_tools_inspect(app, id),
        );
    }

    fn thin(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(report) = self.report.data.clone() else {
            return;
        };
        if self.running.is_some() || !self.accepted {
            return;
        }
        let (id, arch) = (self.app.id.clone(), report.host_arch.clone());
        self.run(
            THIN,
            DeleteMode::Permanent,
            window.window_handle(),
            cx,
            move |app| apps_thin_binaries(app, id, arch, true),
        );
    }

    fn strip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = self.report.data.clone() else {
            return;
        };
        if self.running.is_some() {
            return;
        }
        let locale = cx.global::<Locale>().code();
        let request = ConfirmRequest {
            title: t(cx, "apps.lprojConfirmTitle"),
            message: t_with(
                cx,
                "apps.lprojConfirmBody",
                &[
                    ("locale", locale),
                    ("count", &count(removable(&report))),
                    ("size", &bytes(report.localizations_reclaimable_bytes)),
                ],
            ),
            ok_label: t(cx, "apps.lprojAction"),
            danger: true,
        };
        let answer = confirm(request, window, cx);
        let (window, mode) = (window.window_handle(), settings(cx).delete_mode);
        let id = self.app.id.clone();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| {
                    this.run(STRIP, mode, window, cx, move |app| {
                        apps_strip_localizations(app, id, vec![locale.to_owned()], mode, true)
                    });
                });
            }
        })
        .detach();
    }

    fn run(
        &mut self,
        slot: &'static str,
        mode: DeleteMode,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
        work: impl FnOnce(&crate::services::Services) -> ApiResult<SpaceToolResult> + Send + 'static,
    ) {
        if self.running.is_some() {
            return;
        }
        self.running = Some(slot);
        cx.notify();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(cx, work, move |this, result, cx| {
            let _ = &held;
            this.running = None;
            cx.notify();
            let result = match result {
                Ok(result) => result,
                Err(error) => {
                    let message = failed(t(cx, "errors.generic"), error.message);
                    this.feedback.update(cx, |feedback, cx| {
                        feedback.notify(Some(slot.into()), message, cx);
                    });
                    return;
                }
            };
            if slot == THIN {
                this.accepted = false;
            }
            this.inspect(cx);
            store(cx).update(cx, |store, cx| store.load_apps(cx));
            let mut summary = CleanupSummary::new(
                mode,
                result.processed as u64,
                result.failed as u64,
                result.bytes_reclaimed,
            );
            let title = if slot == THIN {
                "apps.universalTitle"
            } else {
                "apps.lprojTitle"
            };
            summary.title = Some(t(cx, title));
            summary.before_bytes = this.app.total_bytes;
            summary.show_trash = (slot == THIN).then_some(false);
            let errors = result.errors.into_iter().map(|message| CleanupFailure {
                path: String::new(),
                message: message.into(),
            });
            summary.errors = errors.collect();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    show_result(summary, None, window, cx);
                });
            });
        });
    }

    fn warning(&self, report: &AppSpaceToolsReport) -> Notice {
        Notice::new(NoticeVariant::Inline, NoticeTone::Warning)
            .icon("warning-bold")
            .body(Some(report.code_signature_warning.clone().into()))
    }

    fn universal(&self, report: &AppSpaceToolsReport, cx: &mut Context<Self>) -> Div {
        let card = section(t(cx, "apps.universalTitle"), cx);
        if report.universal_binaries == 0 {
            return card.child(muted(t(cx, "apps.universalNone"), cx));
        }
        let accept = cx.weak_entity();
        let arch = report.host_arch.as_str();
        card.child(t_with(
            cx,
            "apps.universalStats",
            &[
                ("count", &count(report.universal_binaries as u64)),
                ("size", &bytes(report.universal_reclaimable_bytes)),
                ("arch", arch),
            ],
        ))
        .child(self.warning(report))
        .child(labelled_check(
            "accept-signature",
            t(cx, "apps.universalConfirm"),
            self.accepted,
            move |on, cx| {
                let _ = accept.update(cx, |this, cx| {
                    if this.running.is_none() {
                        this.accepted = on;
                        cx.notify();
                    }
                });
            },
            cx,
        ))
        .child(
            div().child(
                Button::new(
                    "thin",
                    t_with(cx, "apps.universalAction", &[("arch", arch)]),
                )
                .variant(ButtonVariant::Danger)
                .disabled(!self.accepted || self.running.is_some())
                .loading(self.running == Some(THIN))
                .on_click(cx.listener(|this, _, window, cx| this.thin(window, cx))),
            ),
        )
        .children(self.note(THIN, cx))
    }

    fn languages(&self, report: &AppSpaceToolsReport, cx: &mut Context<Self>) -> Div {
        let card = section(t(cx, "apps.lprojTitle"), cx);
        let packs = removable(report);
        if packs == 0 {
            return card.child(muted(t(cx, "apps.lprojNone"), cx));
        }
        card.child(t_with(
            cx,
            "apps.lprojStats",
            &[
                ("count", &count(packs)),
                ("size", &bytes(report.localizations_reclaimable_bytes)),
            ],
        ))
        .child(self.warning(report))
        .child(
            div().child(
                Button::new("strip", t(cx, "apps.lprojAction"))
                    .variant(ButtonVariant::Danger)
                    .disabled(self.running.is_some())
                    .loading(self.running == Some(STRIP))
                    .on_click(cx.listener(|this, _, window, cx| this.strip(window, cx))),
            ),
        )
        .children(self.note(STRIP, cx))
    }

    fn note(&self, slot: &'static str, cx: &App) -> Option<gpui::AnyElement> {
        inline_feedback(
            &self.feedback,
            Some(slot.into()),
            FeedbackPlace::Section,
            cx,
        )
    }
}

fn removable(report: &AppSpaceToolsReport) -> u64 {
    let packs = report.localizations.iter();
    packs.filter(|pack| !pack.protected).count() as u64
}

fn section(title: SharedString, cx: &App) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(12.))
        .rounded(RADIUS_MD)
        .bg(tokens(cx).surface_raised)
        .text_size(FS_META)
        .child(
            div()
                .text_size(FS_BODY)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

fn muted(text: SharedString, cx: &App) -> Div {
    div().text_color(tokens(cx).muted).child(text)
}

impl Modal for SpaceTools {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        let title = t_with(cx, "apps.spaceToolsTitle", &[("name", &self.app.name)]);
        let mut frame = DialogFrame::new(title);
        frame.description = Some(t(cx, "apps.spaceToolsBody"));
        let room = window.viewport_size().height - TITLEBAR_HEIGHT - px(48.);
        frame.height = Some(room.min(px(500.)));
        frame.busy = self.running.is_some();
        frame
    }
}

impl Render for SpaceTools {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = dialog_body().gap(px(16.));
        let body = match (self.report.data.clone(), &self.report.error) {
            (_, Some(error)) => body.child(
                Notice::new(NoticeVariant::Inline, NoticeTone::Warning)
                    .icon("warning-bold")
                    .body(Some(error.message.clone().into()))
                    .child(
                        retry_action("retry", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.inspect(cx))),
                    ),
            ),
            (Some(report), _) => body
                .child(self.universal(&report, cx))
                .child(self.languages(&report, cx)),
            _ => body
                .justify_center()
                .child(InlineLoading::new(t(cx, "apps.measuring"))),
        };
        dialog_content().child(body).child(
            dialog_actions(cx).child(
                Button::new("close-tools", t(cx, "common.close"))
                    .variant(ButtonVariant::Ghost)
                    .disabled(self.running.is_some())
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            ),
        )
    }
}
