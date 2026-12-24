//! Waits for a cloud account to be authorized in the browser.

use super::{open_link, provider_label};
use crate::components::{
    Button, ButtonVariant, DIALOG_SM, DialogFrame, Modal, dialog_actions, dialog_body,
    dialog_content, field_hint, form_error, open_modal, progress_bar,
};
use crate::i18n::{t, t_with};
use crate::services::Event;
use crate::services::remote::{CloudConnect, remote_cloud_connect, remote_cloud_connect_cancel};
use crate::store::{call, services, store};
use crate::theme::{RADIUS_MD, tokens};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Role,
    SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;

type OnFinished = Box<dyn FnOnce(String, &mut Window, &mut App)>;

pub struct ConnectDialog {
    provider: &'static str,
    latest: Option<CloudConnect>,
    error: Option<SharedString>,
    on_finished: Option<OnFinished>,
    window: AnyWindowHandle,
    _subscriptions: [Subscription; 2],
}

impl ConnectDialog {
    pub fn open(
        provider: &'static str,
        on_finished: impl FnOnce(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let events = store(cx);
        let handle = window.window_handle();
        let dialog = cx.new(|cx| {
            let heard = cx.subscribe(&events, |this: &mut Self, _, event: &Event, cx| {
                if let Event::CloudConnect(update) = event
                    && update.provider == this.provider
                {
                    if update.state == "finished" {
                        this.finish(update.remote.clone(), cx);
                    }
                    this.latest = Some(update.clone());
                    cx.notify();
                }
            });
            // Escape, the close button and Cancel all end in a release.
            let released = cx.on_release(|this: &mut Self, cx| {
                if this.on_finished.is_some() {
                    let services = services(cx);
                    cx.background_spawn(async move {
                        if let Err(error) = remote_cloud_connect_cancel(&services) {
                            tracing::warn!(message = error.message, "cloud connect cancel failed");
                        }
                    })
                    .detach();
                }
            });
            call(
                cx,
                move |app| remote_cloud_connect(app, provider.to_owned()),
                |this: &mut Self, result, cx| {
                    match result {
                        Ok(start) if !start.started => this.finish(start.remote, cx),
                        Ok(_) => {}
                        Err(error) => this.error = Some(error.message.into()),
                    }
                    cx.notify();
                },
            );
            Self {
                provider,
                latest: None,
                error: None,
                on_finished: Some(Box::new(on_finished)),
                window: handle,
                _subscriptions: [heard, released],
            }
        });
        open_modal(dialog, window, cx);
    }

    fn finish(&mut self, remote: String, cx: &mut Context<Self>) {
        let Some(on_finished) = self.on_finished.take() else {
            return;
        };
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                window.close_dialog(cx);
                on_finished(remote, window, cx);
            });
        });
    }
}

impl Modal for ConnectDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t_with(
            cx,
            "connections.connectProvider",
            &[("provider", provider_label(self.provider))],
        ));
        frame.description = Some(t(cx, "connections.browserHint"));
        frame.width = DIALOG_SM;
        frame
    }
}

impl Render for ConnectDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let latest = self.latest.as_ref();
        let state = latest.map_or("starting", |it| it.state.as_str());
        let share = match state {
            "starting" => 1. / 3.,
            "authorizing" => 2. / 3.,
            "finished" => 1.,
            _ => 0.,
        };
        let label = t(cx, &format!("connections.connectState.{state}"));
        let status = div()
            .id("connect-status")
            .role(Role::Status)
            .aria_label(self.error.clone().unwrap_or(label.clone()))
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken);
        let status = match self.error.clone() {
            Some(error) => status.child(form_error(error, cx)),
            None => status
                .child(div().text_color(colors.text_soft).child(label.clone()))
                .child(progress_bar("connect-progress", share, label, cx))
                .children(latest.and_then(|it| it.url.clone()).map(|url| {
                    div().flex_row_dir(cx).child(
                        Button::new("open-authorization", t(cx, "connections.openAuthorization"))
                            .small()
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                open_link(url.clone(), cx, |this, error, _| {
                                    this.error = Some(error.into());
                                });
                            })),
                    )
                }))
                .children(
                    latest
                        .and_then(|it| it.message.clone())
                        .map(|message| field_hint(message, cx)),
                ),
        };
        dialog_content().child(dialog_body().child(status)).child(
            dialog_actions(cx).child(
                Button::new("cancel", t(cx, "common.cancel"))
                    .variant(ButtonVariant::Ghost)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            ),
        )
    }
}
