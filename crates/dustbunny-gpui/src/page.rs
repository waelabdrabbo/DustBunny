use crate::chrome::{
    CAPTION_AREA, MACOS, RAIL_TOGGLE_START, TITLEBAR_HEIGHT, TRAFFIC_LIGHTS_CLEARANCE, drag_strip,
};
use crate::components::{Feedback, FeedbackPlace, Hint, Hinted as _, inline_feedback};
use crate::theme::{CONTROL_SM, FS_HEADING, FS_META, PAGE_PAD, tokens};
use gpui::{
    AnyElement, App, Entity, FontWeight, Global, IntoElement, ParentElement, Pixels, RenderOnce,
    Role, ScrollHandle, SharedString, Styled, Window, div, prelude::*, px, relative,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _, ScrollBounce};
use gpui_component::scroll::ScrollableElement as _;

use crate::shell::RAIL_COLLAPSED;

/// The room the shell leaves a page. `rail` runs from 0 (rail open) to 1, so
/// the title clears the rail toggle as the rail folds.
#[derive(Clone, Default)]
pub struct PageFrame {
    pub rail: f32,
    pub width: Pixels,
    /// The app's own messages, drawn above the page's.
    pub feedback: Option<Entity<Feedback>>,
}

impl Global for PageFrame {}

/// The width between a page's own margins.
pub fn content_width(cx: &App) -> Pixels {
    cx.try_global::<PageFrame>()
        .map_or(px(0.), |frame| frame.width - PAGE_PAD * 2.)
}

/// A fixed header over the page body, which owns the scrollbar.
#[derive(IntoElement)]
pub struct Page {
    title: SharedString,
    scroll: ScrollHandle,
    eyebrow: Option<SharedString>,
    lead: Option<AnyElement>,
    title_hint: Option<SharedString>,
    status: Option<AnyElement>,
    meta: Option<AnyElement>,
    actions: Vec<AnyElement>,
    feedback: Vec<Entity<Feedback>>,
    fill: bool,
    children: Vec<AnyElement>,
}

impl Page {
    pub fn new(title: SharedString, scroll: &ScrollHandle) -> Self {
        Self {
            title,
            scroll: scroll.clone(),
            eyebrow: None,
            lead: None,
            title_hint: None,
            status: None,
            meta: None,
            actions: Vec::new(),
            feedback: Vec::new(),
            fill: false,
            children: Vec::new(),
        }
    }

    pub fn eyebrow(mut self, eyebrow: impl Into<SharedString>) -> Self {
        self.eyebrow = Some(eyebrow.into());
        self
    }

    /// What stands before the title, e.g. the way back.
    pub fn lead(mut self, lead: impl IntoElement) -> Self {
        self.lead = Some(lead.into_any_element());
        self
    }

    /// What the title stands for, read on hover.
    pub fn title_hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.title_hint = Some(hint.into());
        self
    }

    /// A line that follows the title and gives way to it.
    pub fn status(mut self, status: impl IntoElement) -> Self {
        self.status = Some(status.into_any_element());
        self
    }

    /// Read-only text beside the actions, e.g. a save state or counts.
    pub fn meta(mut self, meta: impl IntoElement) -> Self {
        self.meta = Some(meta.into_any_element());
        self
    }

    /// A trailing control in the header.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    /// Messages drawn over the top of the body: the app's, then the page's.
    pub fn feedback(mut self, feedback: &Entity<Feedback>) -> Self {
        self.feedback.push(feedback.clone());
        self
    }

    /// Gives the scrollbars to the page's own panes.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

impl ParentElement for Page {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn head_padding(rail_collapse: f32, rtl: bool) -> (Pixels, Pixels) {
    let collapsed = PAGE_PAD.max(RAIL_TOGGLE_START + CONTROL_SM + px(12.) - RAIL_COLLAPSED);
    let start = PAGE_PAD + (collapsed - PAGE_PAD) * rail_collapse;
    let end = if MACOS {
        if rtl {
            TRAFFIC_LIGHTS_CLEARANCE
        } else {
            PAGE_PAD
        }
    } else {
        CAPTION_AREA + px(12.)
    };
    (start, end)
}

/// The header's shadow, clipped to the body so it falls over the content
/// without darkening the header.
fn head_shadow(cx: &App) -> impl IntoElement {
    div()
        .absolute()
        .top(TITLEBAR_HEIGHT)
        .w_full()
        .h(px(40.))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top(-TITLEBAR_HEIGHT)
                .w_full()
                .h(TITLEBAR_HEIGHT)
                .shadow(tokens(cx).shadow_head.clone()),
        )
}

impl RenderOnce for Page {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let frame = cx.try_global::<PageFrame>().cloned().unwrap_or_default();
        self.feedback.splice(0..0, frame.feedback);
        let (start, end) = head_padding(frame.rail, LayoutDirection::global(cx).is_rtl());
        let scrolled = !self.fill && self.scroll.offset().y < px(0.);
        let muted = tokens(cx).muted;
        let messages: Vec<_> = self
            .feedback
            .iter()
            .filter_map(|feedback| inline_feedback(feedback, None, FeedbackPlace::Page, cx))
            .collect();
        let has_status = self.status.is_some();
        let has_side = self.meta.is_some() || !self.actions.is_empty();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("page-head")
                    .flex_none()
                    .h(TITLEBAR_HEIGHT)
                    .child(drag_strip(
                        div()
                            .size_full()
                            .flex_row_dir(cx)
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
                            .ps(start, cx)
                            .pe(end, cx)
                            .children(self.lead.map(|lead| div().me(px(-8.), cx).child(lead)))
                            .child(
                                div()
                                    .map(|this| {
                                        if has_status {
                                            this.flex_initial()
                                        } else {
                                            this.flex_1()
                                        }
                                    })
                                    .min_w_0()
                                    .children(self.eyebrow.map(|text| {
                                        div().text_size(FS_META).text_color(muted).child(text)
                                    }))
                                    .child(
                                        div()
                                            .id("page-title")
                                            .truncate()
                                            .role(Role::Heading)
                                            .aria_level(1)
                                            .text_size(FS_HEADING)
                                            .line_height(relative(1.1))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(self.title)
                                            .when_some(self.title_hint, |this, hint| {
                                                this.hinted(Hint::sentence(hint), None)
                                            }),
                                    ),
                            )
                            .children(self.status.map(|status| {
                                div()
                                    .ms(px(-2.), cx)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .child(status)
                            }))
                            .when(has_side, |this| {
                                this.child(
                                    div()
                                        .flex_none()
                                        .flex_row_dir(cx)
                                        .items_center()
                                        .gap(px(16.))
                                        .children(self.meta.map(|meta| {
                                            div().text_size(FS_META).text_color(muted).child(meta)
                                        }))
                                        .child(
                                            div()
                                                .flex_row_dir(cx)
                                                .items_center()
                                                .gap(px(8.))
                                                .children(self.actions),
                                        ),
                                )
                            }),
                    )),
            )
            .child(if self.fill {
                div()
                    .id("page-scroll")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .px(PAGE_PAD)
                    .pt(px(8.))
                    .pb(PAGE_PAD)
                    .children(self.children)
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(ScrollBounce::new(
                        "bounce",
                        &self.scroll,
                        div()
                            .id("page-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(PAGE_PAD)
                            .pt(px(8.))
                            .pb(PAGE_PAD)
                            .children(self.children),
                    ))
                    .vertical_scrollbar(&self.scroll)
                    .into_any_element()
            })
            .when(scrolled, |this| this.child(head_shadow(cx)))
            .when(!messages.is_empty(), |this| {
                this.child(
                    div()
                        .absolute()
                        .top(TITLEBAR_HEIGHT + px(4.))
                        .w_full()
                        .px(PAGE_PAD)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .children(messages),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_clears_the_rail_toggle_and_the_window_buttons() {
        let (open, _) = head_padding(0., false);
        let (collapsed, _) = head_padding(1., false);
        assert_eq!(open, PAGE_PAD);
        assert!(RAIL_COLLAPSED + collapsed >= RAIL_TOGGLE_START + CONTROL_SM);
        let (_, end) = head_padding(0., true);
        assert!(
            end >= if MACOS {
                TRAFFIC_LIGHTS_CLEARANCE
            } else {
                CAPTION_AREA
            }
        );
    }
}
