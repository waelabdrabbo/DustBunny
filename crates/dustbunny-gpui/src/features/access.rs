//! The Full Disk Access notice. macOS hides protected folders from an app until
//! the user allows it in System Settings.

use crate::components::{
    Button, ButtonVariant, Feedback, FeedbackPlace, Message, Notice, NoticeTone, NoticeVariant,
    TextButton, inline_feedback,
};
use crate::i18n::t;
use crate::services::access::open_privacy_settings;
use crate::state::UiState;
use crate::store::{Store, call, failed, store};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HIDDEN_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const SLOT: &str = "access";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_secs())
}

pub struct AccessNotice {
    /// Heads the home page and can be put away; elsewhere it is one line.
    banner: bool,
    feedback: Entity<Feedback>,
    hidden_at: Option<u64>,
    saw_denied: bool,
    _store: Subscription,
}

impl AccessNotice {
    pub fn new(banner: bool, cx: &mut Context<Self>) -> Self {
        let _store = cx.observe(&store(cx), |this: &mut Self, store, cx| {
            this.follow(&store, cx);
        });
        let mut this = Self {
            banner,
            feedback: cx.new(|_| Feedback::default()),
            hidden_at: UiState::read(cx).access_hidden_at,
            saw_denied: false,
            _store,
        };
        this.follow(&store(cx), cx);
        this
    }

    fn follow(&mut self, store: &Entity<Store>, cx: &mut Context<Self>) {
        match store.read(cx).full_disk_access() {
            Some(false) => self.saw_denied = true,
            Some(true) if self.hidden_at.is_some() => self.hide(None, cx),
            _ => {}
        }
        cx.notify();
    }

    fn hide(&mut self, at: Option<u64>, cx: &mut Context<Self>) {
        self.hidden_at = at;
        UiState::change(cx, |state| state.access_hidden_at = at);
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        call(
            cx,
            |_| open_privacy_settings(),
            |this, result, cx| {
                if let Err(error) = result {
                    let message: Message = failed(t(cx, "access.openError"), error.message);
                    this.feedback.update(cx, |feedback, cx| {
                        feedback.notify(Some(SLOT.into()), message, cx);
                    });
                }
            },
        );
    }

    fn settings_label(cx: &Context<Self>) -> SharedString {
        t(cx, "access.openSettings")
    }
}

impl Render for AccessNotice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let access = store(cx).read(cx).full_disk_access();
        let hidden = self
            .hidden_at
            .is_some_and(|at| now().saturating_sub(at) < HIDDEN_FOR.as_secs());
        let error = inline_feedback(
            &self.feedback,
            Some(SLOT.into()),
            FeedbackPlace::Section,
            cx,
        );
        let notice = match (access, self.banner) {
            (Some(false), false) => Notice::new(NoticeVariant::Inline, NoticeTone::Warning)
                .icon("shield-warning-bold")
                .body(Some(t(cx, "access.inlineBody")))
                .child(
                    TextButton::new("access-settings", Self::settings_label(cx))
                        .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                ),
            (Some(false), true) if !hidden => {
                Notice::new(NoticeVariant::Banner, NoticeTone::Warning)
                    .icon("shield-warning-bold")
                    .title(Some(t(cx, "access.title")))
                    .hint(t(cx, "access.body"))
                    .child(
                        Button::new("access-settings", Self::settings_label(cx))
                            .variant(ButtonVariant::Primary)
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                    )
                    .child(
                        TextButton::new("access-check", t(cx, "access.checkAgain")).on_click(
                            |_, _, cx| store(cx).update(cx, |store, cx| store.load_access(cx)),
                        ),
                    )
                    .child(
                        TextButton::new("access-later", t(cx, "access.notNow"))
                            .on_click(cx.listener(|this, _, _, cx| this.hide(Some(now()), cx))),
                    )
            }
            (Some(true), true) if self.saw_denied => {
                let home = store(cx).read(cx).shared.home_dir.clone();
                Notice::new(NoticeVariant::Banner, NoticeTone::Positive)
                    .icon("check-circle-bold")
                    .title(Some(t(cx, "access.grantedTitle")))
                    .hint(t(cx, "access.grantedBody"))
                    .children(home.map(|home| {
                        Button::new("access-rescan", t(cx, "access.rescan"))
                            .variant(ButtonVariant::Primary)
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.saw_denied = false;
                                let home = home.clone();
                                store(cx).update(cx, |store, cx| store.scan(vec![home], cx));
                            }))
                    }))
                    .child(
                        TextButton::new("access-dismiss", t(cx, "access.dismiss")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.saw_denied = false;
                                cx.notify();
                            }),
                        ),
                    )
            }
            _ => return div(),
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!self.banner, |this| this.my(px(14.)))
            .child(notice)
            .children(error)
    }
}
