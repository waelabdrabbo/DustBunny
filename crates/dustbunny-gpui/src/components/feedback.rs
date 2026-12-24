use super::{IconButton, PILL, TextButton, ease, icon};
use crate::i18n::t;
use crate::theme::{FS_META, FS_READ, MOTION_BASE, RADIUS_MD, Tokens, tokens, ui_font};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, FontWeight, Global, Hsla, IntoElement,
    ParentElement, Render, RenderOnce, Role, SharedString, Styled, Subscription, Task, Window,
    deferred, div, prelude::*, px, relative,
};
use gpui_base::{LogicalStyledExt as _, Presence};
use std::{collections::HashMap, rc::Rc, time::Duration, time::Instant};

const SUCCESS_MIN: Duration = Duration::from_millis(4000);
const SUCCESS_MAX: Duration = Duration::from_millis(9000);
const PER_CHARACTER: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackTone {
    Success,
    Warning,
    Error,
}

/// A run that did some of its work warns; one that did none failed.
pub fn outcome_tone(done: u64, failed: u64) -> FeedbackTone {
    match (done, failed) {
        (_, 0) => FeedbackTone::Success,
        (0, _) => FeedbackTone::Error,
        _ => FeedbackTone::Warning,
    }
}

type Action = (SharedString, Rc<dyn Fn(&mut Window, &mut App)>);

#[derive(Clone)]
pub struct Message {
    tone: FeedbackTone,
    title: Option<SharedString>,
    text: Option<SharedString>,
    action: Option<Action>,
}

impl Message {
    pub fn new(tone: FeedbackTone) -> Self {
        Self {
            tone,
            title: None,
            text: None,
            action: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(on_click)));
        self
    }

    /// The failure of a command: the shared "something went wrong" and its
    /// cause.
    pub fn failure(error: impl std::fmt::Display, cx: &App) -> Self {
        Self::new(FeedbackTone::Error)
            .title(t(cx, "errors.generic"))
            .text(error.to_string())
    }

    /// Long enough to read, and longest when there is an action to reach.
    fn time_on_screen(&self) -> Duration {
        if self.action.is_some() {
            return SUCCESS_MAX;
        }
        let length = [&self.title, &self.text]
            .into_iter()
            .flatten()
            .map(|text| text.chars().count() as u32)
            .sum::<u32>();
        (SUCCESS_MIN + PER_CHARACTER * length).min(SUCCESS_MAX)
    }
}

/// One surface's messages: a slot for the page or dialog itself, and named
/// slots for its sections and rows. A success goes to the shared pill; a
/// warning or error stays in its slot until it is dismissed.
#[derive(Default)]
pub struct Feedback {
    slots: HashMap<Option<SharedString>, Message>,
}

impl Feedback {
    /// Publishes to the surface itself, or to a named slot inside it.
    pub fn notify(&mut self, slot: Option<SharedString>, message: Message, cx: &mut Context<Self>) {
        if message.tone == FeedbackTone::Success {
            self.slots.remove(&slot);
            Callout::show(message, cx);
        } else {
            self.slots.insert(slot, message);
        }
        cx.notify();
    }

    pub fn dismiss(&mut self, slot: &Option<SharedString>, cx: &mut Context<Self>) {
        if self.slots.remove(slot).is_some() {
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.slots.clear();
        cx.notify();
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum NoticeVariant {
    /// Heads a page.
    Banner,
    /// Sits on the page, between its cards.
    Page,
    /// Sits in a card or a dialog.
    #[default]
    Inline,
    /// A quiet line without chrome.
    Note,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum NoticeTone {
    #[default]
    Neutral,
    Positive,
    Warning,
    Danger,
}

impl NoticeTone {
    fn ink(self, colors: &Tokens) -> Hsla {
        match self {
            Self::Neutral => colors.muted,
            Self::Positive => colors.positive,
            Self::Warning => colors.warning,
            Self::Danger => colors.negative,
        }
    }
}

/// The one notice surface: a mark, an optional title, one line of context and
/// its actions.
#[derive(IntoElement)]
pub struct Notice {
    variant: NoticeVariant,
    tone: NoticeTone,
    icon: Option<&'static str>,
    title: Option<SharedString>,
    hint: Option<SharedString>,
    body: Option<SharedString>,
    role: Option<Role>,
    actions: Vec<AnyElement>,
}

impl Notice {
    pub fn new(variant: NoticeVariant, tone: NoticeTone) -> Self {
        Self {
            variant,
            tone,
            icon: None,
            title: None,
            hint: None,
            body: None,
            role: None,
            actions: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn title(mut self, title: Option<SharedString>) -> Self {
        self.title = title;
        self
    }

    /// Detail shown on hover of the title instead of on a line of its own.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn body(mut self, body: Option<SharedString>) -> Self {
        self.body = body;
        self
    }

    /// Announces the notice when it appears.
    pub fn live(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }
}

/// Children are the trailing controls.
impl ParentElement for Notice {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

impl RenderOnce for Notice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use super::{Hint, Hinted as _};
        let colors = tokens(cx).clone();
        let banner = self.variant == NoticeVariant::Banner;
        let titled = self.title.is_some();
        let spoken: SharedString = [&self.title, &self.body]
            .into_iter()
            .flatten()
            .map(|text| text.as_ref())
            .collect::<Vec<_>>()
            .join(" ")
            .into();
        let hint_focus = self.hint.as_ref().map(|_| {
            window
                .use_keyed_state("notice-title-focus", cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone()
        });
        div()
            .id("notice")
            .role(self.role.unwrap_or(Role::Group))
            .aria_label(spoken)
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .text_size(FS_META)
            .line_height(relative(1.6))
            .text_color(colors.muted)
            .map(|this| match self.variant {
                NoticeVariant::Banner => this
                    .gap(px(14.))
                    .px(px(20.))
                    .py(px(16.))
                    .mb(px(16.))
                    .rounded(RADIUS_MD)
                    .bg(colors.surface)
                    .shadow(colors.shadow_card.clone()),
                NoticeVariant::Page | NoticeVariant::Inline => this
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(RADIUS_MD)
                    .when(titled, |this| this.items_start())
                    .map(|this| match self.variant {
                        NoticeVariant::Page => {
                            this.bg(colors.surface).shadow(colors.shadow_card.clone())
                        }
                        _ => this.bg(colors.surface_sunken),
                    }),
                NoticeVariant::Note => this.gap(px(8.)),
            })
            .children(self.icon.map(|name| {
                let mark = icon(
                    name,
                    px(if banner { 18. } else { 14. }),
                    self.tone.ink(&colors),
                );
                div()
                    .flex_none()
                    .when(titled && !banner, |this| this.mt(px(4.)))
                    .child(mark)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .children(self.title.map(|title| {
                        div()
                            .id("notice-title")
                            .text_size(FS_READ)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .line_height(relative(1.45))
                            .child(title)
                            .when_some(hint_focus.zip(self.hint), |this, (focus, hint)| {
                                let ring = colors.focus_ring();
                                this.self_start()
                                    .track_focus(&focus)
                                    .focus_visible(|style| style.shadow(ring))
                                    .hinted(Hint::sentence(hint), Some(&focus))
                            })
                    }))
                    .children(self.body.map(|body| div().child(body))),
            )
            .when(!self.actions.is_empty(), |this| {
                this.child(
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(8.))
                        .children(self.actions),
                )
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FeedbackPlace {
    Page,
    Section,
    Dialog,
}

fn marks(tone: FeedbackTone) -> (&'static str, NoticeTone, Role) {
    if tone == FeedbackTone::Error {
        ("warning-circle-bold", NoticeTone::Danger, Role::Alert)
    } else {
        ("warning-bold", NoticeTone::Warning, Role::Status)
    }
}

fn dismiss_button(feedback: &Entity<Feedback>, slot: Option<SharedString>, cx: &App) -> IconButton {
    let feedback = feedback.clone();
    IconButton::new("dismiss", "x-bold", t(cx, "common.dismiss"))
        .small()
        .on_click(move |_, _, cx| {
            feedback.update(cx, |feedback, cx| feedback.dismiss(&slot, cx));
        })
}

fn action_button((label, on_click): Action) -> TextButton {
    TextButton::new("feedback-action", label).on_click(move |_, window, cx| on_click(window, cx))
}

/// The warning or error held in a slot, drawn where the action was taken.
pub fn inline_feedback(
    feedback: &Entity<Feedback>,
    slot: Option<SharedString>,
    place: FeedbackPlace,
    cx: &App,
) -> Option<AnyElement> {
    let message = feedback.read(cx).slots.get(&slot)?.clone();
    let (mark, tone, role) = marks(message.tone);
    let notice = Notice::new(NoticeVariant::Inline, tone)
        .icon(mark)
        .title(message.title)
        .body(message.text)
        .live(role)
        .children(message.action.map(action_button))
        .child(dismiss_button(feedback, slot.clone(), cx));
    Some(
        div()
            .id(slot.unwrap_or_else(|| "surface-feedback".into()))
            .flex_none()
            .map(|this| match place {
                FeedbackPlace::Page => this
                    .rounded(RADIUS_MD)
                    .shadow(tokens(cx).shadow_raised.clone()),
                FeedbackPlace::Section | FeedbackPlace::Dialog => this.mb(px(12.)),
            })
            .child(notice)
            .into_any_element(),
    )
}

/// The warning or error of an action on one row, drawn as the row's own
/// second line.
pub fn row_feedback(
    feedback: &Entity<Feedback>,
    row: SharedString,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let slot = Some(row.clone());
    let message = feedback.read(cx).slots.get(&slot)?.clone();
    let (mark, tone, role) = marks(message.tone);
    let ink = tone.ink(tokens(cx));
    Some(
        div()
            .id(row)
            .role(role)
            .aria_label(message.text.clone().unwrap_or_default())
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .text_size(FS_META)
            .text_color(ink)
            .child(icon(mark, px(13.), ink))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .children(
                        message
                            .title
                            .map(|title| div().font_weight(FontWeight::SEMIBOLD).child(title)),
                    )
                    .children(message.text),
            )
            .children(message.action.map(action_button))
            .child(dismiss_button(feedback, slot, cx)),
    )
}

struct GlobalCallout(Entity<Callout>);

impl Global for GlobalCallout {}

/// The bottom-centre pill for confirmations. Only the newest shows; it clears
/// itself, and waits while it is pointed at or focused.
pub struct Callout {
    message: Option<Message>,
    open: bool,
    /// Tells one message's motion from the next.
    shown: usize,
    remaining: Duration,
    running_since: Option<Instant>,
    timer: Option<Task<()>>,
    pointed: bool,
    focus: FocusHandle,
    focused: bool,
    _escape: Subscription,
}

impl Callout {
    /// Creates the app's one callout, drawn by the main window.
    pub fn mount(cx: &mut App) -> Entity<Self> {
        let callout = cx.new(|cx| Self {
            message: None,
            open: false,
            shown: 0,
            remaining: Duration::ZERO,
            running_since: None,
            timer: None,
            pointed: false,
            focus: cx.focus_handle(),
            focused: false,
            _escape: cx.observe_keystrokes(|this: &mut Self, event, _, cx| {
                if event.keystroke.key == "escape" {
                    this.dismiss(cx);
                }
            }),
        });
        cx.set_global(GlobalCallout(callout.clone()));
        callout
    }

    pub fn show(message: Message, cx: &mut App) {
        let Some(callout) = cx.try_global::<GlobalCallout>().map(|it| it.0.clone()) else {
            return;
        };
        callout.update(cx, |this, cx| {
            this.remaining = message.time_on_screen();
            this.message = Some(message);
            this.open = true;
            this.shown += 1;
            this.running_since = None;
            this.timer = None;
            this.pointed = false;
            this.focused = false;
            this.run(cx);
            cx.notify();
        });
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            self.timer = None;
            cx.notify();
        }
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let held = self.pointed || self.focused;
        let now = cx.background_executor().now();
        if held || !self.open {
            self.timer = None;
            if let Some(since) = self.running_since.take() {
                self.remaining = self
                    .remaining
                    .saturating_sub(now.saturating_duration_since(since));
            }
        } else if self.timer.is_none() {
            self.running_since = Some(now);
            let remaining = self.remaining;
            self.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(remaining).await;
                let _ = this.update(cx, |this, cx| {
                    this.open = false;
                    cx.notify();
                });
            }));
        }
    }
}

impl Render for Callout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.open && self.focus.contains_focused(window, cx);
        if focused != self.focused {
            self.focused = focused;
            self.run(cx);
        }
        let presence = Presence::new(gpui::ElementId::from(("callout", self.shown)), self.open)
            .transition(ease(MOTION_BASE))
            .sample(window, cx);
        let Some(message) = self.message.clone().filter(|_| presence.should_render()) else {
            return div().into_any_element();
        };
        let colors = tokens(cx).clone();
        let spoken = [&message.title, &message.text]
            .into_iter()
            .flatten()
            .map(|text| text.as_ref())
            .collect::<Vec<_>>()
            .join(" ");
        let open = self.open;
        deferred(
            div()
                .absolute()
                .bottom(px(20.))
                .w_full()
                .flex()
                .justify_center()
                .font(ui_font(cx))
                .child(
                    div()
                        .id("callout")
                        .debug_selector(|| "callout".into())
                        .role(Role::Status)
                        .aria_label(spoken)
                        .track_focus(&self.focus)
                        .occlude()
                        .relative()
                        .top(px(10. * (1. - presence.progress)))
                        .opacity(presence.progress)
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(10.))
                        .max_w(px(460.))
                        .min_h(px(38.))
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(PILL)
                        .bg(colors.toast_bg)
                        .shadow(colors.toast_shadow.clone())
                        .text_size(FS_META)
                        .line_height(relative(1.45))
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            this.pointed = *over && open;
                            this.run(cx);
                        }))
                        .child({
                            let (glyph, color) = match message.tone {
                                FeedbackTone::Success => ("check-circle-fill", colors.toast_icon),
                                FeedbackTone::Warning => ("warning-bold", colors.warning),
                                FeedbackTone::Error => ("warning-circle-bold", colors.negative),
                            };
                            icon(glyph, px(15.), color)
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_row_dir(cx)
                                .flex_wrap()
                                .gap_x(px(4.))
                                .children(message.title.map(|title| {
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.toast_text)
                                        .child(title)
                                }))
                                .children(message.text.map(|text| {
                                    div().min_w_0().text_color(colors.toast_muted).child(text)
                                })),
                        )
                        .children(
                            message
                                .action
                                .map(|action| action_button(action).on_toast()),
                        ),
                ),
        )
        .with_priority(gpui_base::TOP_PRIORITY)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn a_run_warns_only_when_part_of_it_worked() {
        assert_eq!(outcome_tone(3, 0), FeedbackTone::Success);
        assert_eq!(outcome_tone(3, 1), FeedbackTone::Warning);
        assert_eq!(outcome_tone(0, 1), FeedbackTone::Error);
    }

    #[test]
    fn longer_messages_stay_longer_up_to_a_limit() {
        let time = |text: &str| {
            Message::new(FeedbackTone::Success)
                .text(text.to_owned())
                .time_on_screen()
        };
        assert_eq!(time("0123456789"), Duration::from_millis(4500));
        assert_eq!(time(&"x".repeat(500)), SUCCESS_MAX);
    }

    #[gpui::test]
    fn the_pill_waits_while_it_is_pointed_at(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::i18n::set_locale(Some("en"), cx);
            crate::theme::set_theme(dustbunny_core::settings::Theme::Dark, cx);
        });
        let (callout, cx) = cx.add_window_view(|_, cx| Callout {
            message: None,
            open: false,
            shown: 0,
            remaining: Duration::ZERO,
            running_since: None,
            timer: None,
            pointed: false,
            focus: cx.focus_handle(),
            focused: false,
            _escape: cx.observe_keystrokes(|_, _, _, _| {}),
        });
        cx.update(|_, cx| {
            cx.set_global(GlobalCallout(callout.clone()));
            Callout::show(Message::new(FeedbackTone::Success), cx);
        });
        let point = |held, cx: &mut gpui::VisualTestContext| {
            callout.update(cx, |this, cx| {
                this.pointed = held;
                this.run(cx);
            });
        };
        let open = |cx: &mut gpui::VisualTestContext| callout.read_with(cx, |this, _| this.open);
        cx.executor().advance_clock(Duration::from_secs(3));
        point(true, cx);
        cx.executor().advance_clock(Duration::from_secs(60));
        assert!(open(cx));
        point(false, cx);
        cx.executor().advance_clock(Duration::from_millis(900));
        assert!(open(cx));
        cx.executor().advance_clock(Duration::from_millis(200));
        assert!(!open(cx));
    }
}
