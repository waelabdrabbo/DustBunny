use super::{
    Button, ButtonVariant, Feedback, FeedbackPlace, IconButton, JustifyDir as _, inline_feedback,
};
use crate::chrome::TITLEBAR_HEIGHT;
use crate::i18n::t;
use crate::theme::{FS_BODY, FS_HEADING, FS_META, RADIUS_LG, tokens, ui_font};
use futures_channel::oneshot;
use gpui::{
    App, Div, Entity, FontWeight, Global, IntoElement, Pixels, Render, Role, SharedString,
    Stateful, Styled, Window, anchored, deferred, div, point, prelude::*, px, relative,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _};
use gpui_component::{
    WindowExt as _,
    dialog::{Dialog, DialogEntrance, DialogId},
    scroll::{Scrollable, ScrollableElement as _},
};
use std::{cell::Cell, rc::Rc};

pub const DIALOG_SM: Pixels = px(480.);
pub const DIALOG_MD: Pixels = px(640.);
pub const DIALOG_LG: Pixels = px(760.);
const DIALOG_PAD: Pixels = px(24.);

/// How a dialog's frame looks right now.
pub struct DialogFrame {
    /// Drawn in the shared title band and read out as the dialog's name.
    pub title: SharedString,
    pub description: Option<SharedString>,
    /// Quiet text beside the close button, e.g. counts.
    pub aside: Option<SharedString>,
    /// Leaves the title band to a body that draws its own title.
    pub bare: bool,
    /// Lets the body reach the dialog's edges.
    pub flush: bool,
    pub width: Pixels,
    /// Hangs the dialog this far down instead of centring it.
    pub top: Option<Pixels>,
    /// A fixed height; otherwise the content sets it.
    pub height: Option<Pixels>,
    /// Blocks Escape, outside clicks and the close button while work runs.
    pub busy: bool,
    /// The dialog's own messages, drawn under its title band.
    pub feedback: Option<Entity<Feedback>>,
}

impl DialogFrame {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            aside: None,
            bare: false,
            flush: false,
            width: DIALOG_MD,
            top: None,
            height: None,
            busy: false,
            feedback: None,
        }
    }
}

/// A view shown inside the shared dialog frame. It draws `dialog_body` and
/// `dialog_actions`; the frame around them owns focus, Escape and the title.
pub trait Modal: Render + Sized {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame;
}

fn framed(dialog: Dialog, frame: &DialogFrame, window: &Window, cx: &App) -> Dialog {
    let colors = tokens(cx);
    let limit = (window.viewport_size().height - TITLEBAR_HEIGHT - px(24.)).min(px(820.));
    dialog
        .close_button(false)
        .map(|this| match frame.top {
            Some(top) => this.margin_top(top),
            None => this.centered(),
        })
        .entrance(DialogEntrance::FadeSlide)
        .w(frame.width.min(window.viewport_size().width - px(32.)))
        .max_h(limit)
        .when_some(frame.height, |this, height| this.h(height.min(limit)))
        .p(if frame.flush { px(0.) } else { DIALOG_PAD })
        .border_0()
        .rounded(RADIUS_LG)
        .bg(colors.surface)
        .shadow(colors.shadow_dialog.clone())
        .keyboard(!frame.busy)
        .on_ok(|_, _, _| false)
}

fn stacked_scrim(window: &Window, cx: &App) -> impl IntoElement {
    let pad = gpui_component::window_paddings(window);
    let view = window.viewport_size() - gpui::size(pad.left + pad.right, pad.top + pad.bottom);
    // gpui-component paints its overlay in the non-deferred pass, behind
    // gpui-base's first dialog layer (1010); 2009 sits between layers 1 and 2 (2010).
    deferred(
        anchored()
            .position(point(pad.left, pad.top))
            .snap_to_window()
            .child(div().w(view.width).h(view.height).bg(tokens(cx).scrim)),
    )
    .with_priority(2009)
}

pub fn open_modal<M: Modal>(view: Entity<M>, window: &mut Window, cx: &mut App) -> DialogId {
    let stacked = window.has_active_dialog(cx);
    window.open_dialog(cx, move |dialog, window, cx| {
        let frame = view.read(cx).frame(window, cx);
        let view = view.clone();
        framed(dialog, &frame, window, cx)
            .overlay_closable(!frame.busy)
            .content(move |content, window, cx| {
                content
                    .min_h_0()
                    .rounded_none()
                    .when(stacked, |this| this.child(stacked_scrim(window, cx)))
                    .child(
                        dialog_frame(cx)
                            .id("dialog-frame")
                            .debug_selector(|| "dialog-frame".into())
                            .role(Role::Dialog)
                            .aria_label(frame.title.clone())
                            .when(!frame.bare, |this| this.child(dialog_head(&frame, cx)))
                            .children(frame.feedback.as_ref().and_then(|feedback| {
                                inline_feedback(feedback, None, FeedbackPlace::Dialog, cx)
                            }))
                            .child(view.clone()),
                    )
            })
    })
}

#[derive(Default)]
struct OpenOverlay(Option<DialogId>);

impl Global for OpenOverlay {}

/// Opens one of the app's own dialogs, e.g. Settings, in place of another.
pub fn open_overlay<M: Modal>(view: Entity<M>, window: &mut Window, cx: &mut App) {
    close_overlay(window, cx);
    let id = open_modal(view, window, cx);
    cx.set_global(OpenOverlay(Some(id)));
}

/// Closes the app's own dialog, if one is open.
pub fn close_overlay(window: &mut Window, cx: &mut App) {
    if let Some(open) = cx.default_global::<OpenOverlay>().0.take() {
        window.close_dialog_by_id(open, cx);
    }
}

fn dialog_head(frame: &DialogFrame, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_start()
        .justify_between()
        .gap(px(20.))
        .mb(px(22.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(dialog_title(frame.title.clone()))
                .children(frame.description.clone().map(|text| {
                    div()
                        .mt(px(6.))
                        .me(gpui::auto(), cx)
                        .max_w(px(420.))
                        .text_size(FS_BODY)
                        .text_color(tokens(cx).muted)
                        .child(text)
                })),
        )
        .children(frame.aside.clone().map(|text| {
            div()
                .flex_none()
                .pt(px(5.))
                .text_size(FS_META)
                .text_color(tokens(cx).muted)
                .child(text)
        }))
        .child(dialog_close(frame.busy, cx))
}

/// The frame's column. Dialogs draw outside the shell, so its text style is
/// set again here.
fn dialog_frame(cx: &App) -> Div {
    dialog_content()
        .font(ui_font(cx))
        .text_size(FS_BODY)
        .line_height(relative(1.45))
        .text_color(tokens(cx).text)
        .when(LayoutDirection::global(cx).is_rtl(), |this| {
            this.text_right()
        })
}

/// The column a modal's own view starts from, so its body can scroll.
pub fn dialog_content() -> Div {
    div().flex().flex_col().flex_auto().min_h_0()
}

pub fn dialog_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(FS_HEADING)
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(relative(1.25))
        .child(text.into())
}

/// The round close button of a dialog.
pub fn dialog_close(busy: bool, cx: &App) -> IconButton {
    IconButton::new("dialog-close", "x-bold", t(cx, "common.close"))
        .disabled(busy)
        .on_click(|_, window, cx| window.close_dialog(cx))
}

/// The dialog's scrolling middle.
pub fn dialog_body() -> Scrollable<Stateful<Div>> {
    div()
        .id("dialog-body")
        .flex()
        .flex_col()
        .flex_auto()
        .min_h_0()
        .overflow_y_scrollbar()
}

/// The dialog's closing row of buttons.
pub fn dialog_actions(cx: &App) -> Div {
    div()
        .flex_none()
        .flex_row_dir(cx)
        .flex_wrap()
        .items_center()
        .justify_end_dir(cx)
        .gap(px(8.))
        .mt(px(24.))
        .pt(px(4.))
}

pub struct ConfirmRequest {
    pub title: SharedString,
    pub message: SharedString,
    pub ok_label: SharedString,
    /// False for a reversible action, e.g. restoring a captured baseline.
    pub danger: bool,
}

type Answer = Rc<Cell<Option<oneshot::Sender<bool>>>>;

#[derive(Default)]
struct PendingConfirm(Option<(DialogId, Answer)>);

impl Global for PendingConfirm {}

/// Asks before a destructive action. Resolves false when it is dismissed or
/// when a second request takes its place.
pub fn confirm(
    request: ConfirmRequest,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let (sender, receiver) = oneshot::channel();
    let answer: Answer = Rc::new(Cell::new(Some(sender)));
    if let Some((id, pending)) = cx.default_global::<PendingConfirm>().0.take()
        && settle(&pending, false)
    {
        window.close_dialog_by_id(id, cx);
    }
    let settled = answer.clone();
    let stacked = window.has_active_dialog(cx);
    let id = window.open_dialog(cx, move |dialog, window, cx| {
        let mut frame = DialogFrame::new(request.title.clone());
        frame.width = DIALOG_SM;
        let (closed, cancel, ok) = (settled.clone(), settled.clone(), settled.clone());
        let muted = tokens(cx).muted;
        let (title, message, ok_label, danger) = (
            request.title.clone(),
            request.message.clone(),
            request.ok_label.clone(),
            request.danger,
        );
        framed(dialog, &frame, window, cx)
            .overlay_closable(false)
            .on_close(move |_, _, _| {
                settle(&closed, false);
            })
            .content(move |content, window, cx| {
                let (cancel, ok) = (cancel.clone(), ok.clone());
                content
                    .when(stacked, |this| this.child(stacked_scrim(window, cx)))
                    .child(
                        dialog_frame(cx)
                            .id("confirm-frame")
                            .role(Role::AlertDialog)
                            .aria_label(title.clone())
                            .aria_description(message.clone())
                            .child(dialog_title(title.clone()))
                            .child(
                                div()
                                    .mt(px(6.))
                                    .me(gpui::auto(), cx)
                                    .max_w(px(420.))
                                    .text_size(FS_BODY)
                                    .text_color(muted)
                                    .child(message.clone()),
                            )
                            .child(
                                dialog_actions(cx)
                                    .child(
                                        Button::new("confirm-cancel", t(cx, "common.cancel"))
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(move |_, window, cx| {
                                                if settle(&cancel, false) {
                                                    window.close_dialog(cx);
                                                }
                                            }),
                                    )
                                    .child(
                                        Button::new("confirm-ok", ok_label.clone())
                                            .variant(if danger {
                                                ButtonVariant::Danger
                                            } else {
                                                ButtonVariant::Primary
                                            })
                                            .on_click(move |_, window, cx| {
                                                if settle(&ok, true) {
                                                    window.close_dialog(cx);
                                                }
                                            }),
                                    ),
                            ),
                    )
            })
    });
    cx.set_global(PendingConfirm(Some((id, answer))));
    async move { receiver.await.unwrap_or(false) }
}

fn settle(answer: &Answer, confirmed: bool) -> bool {
    answer
        .take()
        .is_some_and(|sender| sender.send(confirmed).is_ok())
}
