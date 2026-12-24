//! What the list pages share: a card that owns its scroll, a disclosure row
//! per owner, and the item rows beneath it.

use super::cleanup::show_result;
use crate::components::{
    Checkbox, CleanupSummary, Collapse, DeleteReview, DisclosureChevron, Feedback, FeedbackPlace,
    Hint, Hinted as _, IconButton, control, hover_actions, icon, inline_feedback, spinner,
};
use crate::format::ltr;
use crate::theme::{CONTROL_SM, FS_BODY, FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use base64::Engine as _;
use gpui::{
    AnyElement, AnyWindowHandle, App, Div, Entity, FontWeight, Image, ImageFormat, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, Stateful, WeakEntity, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::{WindowExt as _, input::InputState};
use std::rc::Rc;
use std::sync::Arc;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The image in a `data:` address.
pub fn picture(data_url: &str) -> Option<Arc<Image>> {
    let (header, encoded) = data_url.split_once(";base64,")?;
    let mime = header.strip_prefix("data:")?;
    let format = ImageFormat::from_mime_type(mime)?;
    let read = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    Some(Arc::new(Image::from_bytes(format, read)))
}

/// What a search box holds, ready to compare.
pub fn query(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_lowercase()
}

/// A card that fills the page and gives its scrollbar to the list inside.
pub fn list_card(id: &'static str, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let colors = tokens(cx);
    div()
        .id(id)
        .role(Role::Region)
        .aria_label(label)
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
        .overflow_hidden()
}

/// A message held in a slot, inset to line up with a card's rows.
pub fn card_feedback(
    feedback: &Entity<Feedback>,
    slot: &'static str,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let note = inline_feedback(feedback, Some(slot.into()), FeedbackPlace::Section, cx)?;
    Some(div().flex_none().px(px(16.)).py(px(8.)).child(note))
}

/// The round reload button, which turns while the read runs.
pub fn refresh_button(
    label: impl Into<SharedString>,
    busy: bool,
    disabled: bool,
    cx: &App,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    if busy {
        return div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .size(CONTROL_SM)
            .child(spinner(px(12.), tokens(cx).muted))
            .into_any_element();
    }
    IconButton::new("refresh", "arrows-clockwise-bold", label)
        .small()
        .disabled(disabled)
        .on_click(on_click)
        .into_any_element()
}

/// A quiet line that says sizes are still being worked out.
pub fn measuring(text: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let muted = tokens(cx).muted;
    div()
        .id("measuring")
        .role(Role::Status)
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .gap(px(6.))
        .text_size(FS_META)
        .text_color(muted)
        .child(spinner(px(12.), muted))
        .child(text.into())
}

/// The sunken tile a group's glyph sits on.
pub fn tile(glyph: impl IntoElement, cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(30.))
        .m(px(3.))
        .rounded(RADIUS_SM)
        .bg(colors.surface_sunken)
        .shadow(colors.shadow_control.clone())
        .child(glyph)
}

/// The tile of a group in a review: `large` when it stands alone in the band.
pub fn review_tile(glyph: &str, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(RADIUS_SM)
        .bg(colors.surface_raised)
        .child(icon(glyph, px(16.), colors.text_soft))
        .into_any_element()
}

/// Up to four marks that overlap, and how many more there are.
pub fn mark_stack(marks: Vec<AnyElement>, total: usize, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    let extra = total.saturating_sub(marks.len());
    let more = (extra > 0).then(|| {
        div()
            .text_size(FS_MICRO)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.text_soft)
            .child(format!("+{}", crate::format::count(extra as u64)))
            .into_any_element()
    });
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .children(
            marks
                .into_iter()
                .chain(more)
                .enumerate()
                .map(|(index, mark)| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .when(index > 0, |this| this.ms(px(-8.), cx))
                        .rounded(RADIUS_SM)
                        .bg(colors.surface_raised)
                        .child(mark)
                }),
        )
        .into_any_element()
}

#[derive(Clone)]
pub struct Check {
    pub label: SharedString,
    pub on: bool,
    pub partial: bool,
    pub disabled: bool,
    pub toggle: Handler,
}

impl Check {
    fn draw(self) -> Checkbox {
        let toggle = self.toggle;
        Checkbox::new("check", self.label, self.on)
            .indeterminate(self.partial)
            .disabled(self.disabled)
            .on_change(move |_, window, cx| toggle(window, cx))
    }
}

/// One owner of items: its mark, name and size over the rows it opens to.
#[derive(IntoElement)]
pub struct GroupRow {
    id: SharedString,
    title: SharedString,
    open: bool,
    idle: bool,
    check: Check,
    mark: AnyElement,
    extras: Vec<AnyElement>,
    subtitle: Option<AnyElement>,
    action: Option<AnyElement>,
    size: AnyElement,
    below: Vec<AnyElement>,
    rows: Vec<AnyElement>,
    on_toggle: Handler,
}

impl GroupRow {
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        open: bool,
        check: Check,
        mark: impl IntoElement,
        size: impl IntoElement,
        on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            open,
            idle: false,
            check,
            mark: mark.into_any_element(),
            extras: Vec::new(),
            subtitle: None,
            action: None,
            size: size.into_any_element(),
            below: Vec::new(),
            rows: Vec::new(),
            on_toggle: Rc::new(on_toggle),
        }
    }

    /// There is nothing to open.
    pub fn idle(mut self, idle: bool) -> Self {
        self.idle = idle;
        self
    }

    /// Follows the title: a tag, or how many are selected.
    pub fn extras(mut self, extras: impl IntoIterator<Item = AnyElement>) -> Self {
        self.extras.extend(extras);
        self
    }

    pub fn subtitle(mut self, subtitle: Option<AnyElement>) -> Self {
        self.subtitle = subtitle;
        self
    }

    /// Shown on hover, before the size.
    pub fn action(mut self, action: Option<AnyElement>) -> Self {
        self.action = action;
        self
    }

    /// Stays under the row whether it is open or not.
    pub fn below(mut self, below: Option<AnyElement>) -> Self {
        self.below.extend(below);
        self
    }

    pub fn rows(mut self, rows: Vec<AnyElement>) -> Self {
        self.rows = rows;
        self
    }
}

pub fn selected_note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .flex_none()
        .text_size(FS_MICRO)
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
        .into_any_element()
}

impl RenderOnce for GroupRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let (toggle, on_row) = (self.on_toggle.clone(), self.on_toggle);
        let main = control("open", None, cx)
            .accessibility_label(self.title.clone())
            .aria_expanded(self.open)
            .disabled(self.idle)
            .flex_1()
            .min_w_0()
            .min_h(px(62.))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .rounded(RADIUS_SM)
            .on_click(move |_, window, cx| toggle(window, cx))
            .child(self.mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(FS_BODY)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.text)
                                    .child(self.title.clone()),
                            )
                            .children(self.extras),
                    )
                    .children(self.subtitle),
            );
        let action = self.action.map(|action| {
            hover_actions("action-slot", "group-row", false, window, cx).child(action)
        });
        let head = div()
            .id("head")
            .group("group-row")
            .flex_row_dir(cx)
            .items_center()
            .min_h(px(62.))
            .gap(px(12.))
            .px(px(12.))
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.row_hover))
            .when(!self.idle, |this| {
                this.on_click(move |_, window, cx| on_row(window, cx))
            })
            .child(self.check.draw())
            .child(main)
            .children(action)
            .child(figure(self.size))
            .child(DisclosureChevron::new(self.open).idle(self.idle));
        div()
            .id(self.id)
            .flex_none()
            .flex()
            .flex_col()
            .mx(px(4.))
            .rounded(RADIUS_SM)
            .when(self.open, |this| this.bg(colors.row_expanded))
            .child(head)
            .children(self.below)
            .when(!self.idle, |this| {
                this.child(Collapse::new(
                    "items",
                    self.open,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .pt(px(4.))
                        .pb(px(12.))
                        .children(self.rows),
                ))
            })
    }
}

fn figure(size: AnyElement) -> Div {
    div()
        .flex_none()
        .text_size(FS_META)
        .font_weight(FontWeight::MEDIUM)
        .child(size)
}

/// One thing that can go: a checkbox over the whole row, its name and facts,
/// and its size.
#[derive(IntoElement)]
pub struct ItemRow {
    id: SharedString,
    check: Check,
    title: AnyElement,
    meta: Vec<AnyElement>,
    action: Option<AnyElement>,
    size: AnyElement,
    below: Option<AnyElement>,
    nested: bool,
}

impl ItemRow {
    pub fn new(
        id: impl Into<SharedString>,
        check: Check,
        title: impl IntoElement,
        size: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            check,
            title: title.into_any_element(),
            meta: Vec::new(),
            action: None,
            size: size.into_any_element(),
            below: None,
            nested: true,
        }
    }

    pub fn meta(mut self, meta: Vec<AnyElement>) -> Self {
        self.meta = meta;
        self
    }

    pub fn action(mut self, action: Option<AnyElement>) -> Self {
        self.action = action;
        self
    }

    pub fn below(mut self, below: Option<AnyElement>) -> Self {
        self.below = below;
        self
    }

    /// A row that stands by itself, not under a group.
    pub fn top_level(mut self) -> Self {
        self.nested = false;
        self
    }
}

impl RenderOnce for ItemRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let toggle = self.check.toggle.clone();
        let selected = self.check.on;
        let action = self.action.map(|action| {
            hover_actions("action-slot", "item-row", false, window, cx).child(action)
        });
        div()
            .id(self.id)
            .role(Role::ListItem)
            .flex_none()
            .mx(px(if self.nested { 38. } else { 4. }))
            .rounded(RADIUS_SM)
            .when(selected, |this| this.bg(colors.row_selected))
            .when(!selected, |this| {
                this.hover(|style| style.bg(colors.row_hover))
            })
            .child(
                div()
                    .id("row")
                    .group("item-row")
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .on_click(move |_, window, cx| toggle(window, cx))
                    .child(self.check.draw())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .when(self.nested, |this| this.ps(px(4.), cx))
                            .child(
                                div()
                                    .flex_row_dir(cx)
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(if self.nested { FS_META } else { FS_BODY })
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(self.title),
                            )
                            .when(!self.meta.is_empty(), |this| {
                                this.child(
                                    div()
                                        .flex_row_dir(cx)
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(8.))
                                        .text_size(FS_MICRO)
                                        .text_color(colors.muted)
                                        .children(self.meta),
                                )
                            }),
                    )
                    .children(action)
                    .child(figure(self.size)),
            )
            .children(self.below)
    }
}

/// A title line of a card, with a control at its end.
pub fn section_head(title: impl Into<SharedString>, end: impl IntoElement, cx: &App) -> Div {
    div()
        .flex_none()
        .flex_row_dir(cx)
        .items_center()
        .justify_between()
        .gap(px(12.))
        .px(px(16.))
        .py(px(10.))
        .child(
            div()
                .text_size(crate::theme::FS_CARD)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(end)
}

/// The checkbox that takes everything under a title.
pub fn all_check(check: Check, cx: &App) -> impl IntoElement + use<> {
    let toggle = check.toggle.clone();
    let disabled = check.disabled;
    div()
        .id("bulk")
        .flex_row_dir(cx)
        .items_center()
        .gap(px(8.))
        .text_size(FS_MICRO)
        .text_color(tokens(cx).muted)
        .when(!disabled, |this| {
            this.on_click(move |_, window, cx| toggle(window, cx))
        })
        .child(check.draw())
        .child(crate::i18n::t(cx, "common.all"))
}

/// A path cut to fit, with the whole of it on hover.
pub fn path_text(path: &str, max: usize) -> Stateful<Div> {
    div()
        .id("path")
        .min_w_0()
        .truncate()
        .child(ltr(crate::format::compact_path(path, max)))
        .hinted(Hint::value(ltr(path)), None)
}

/// Marks an open review as running. Its own click is still being handled when
/// this is called, so the change waits until that is over.
pub fn review_runs(review: &WeakEntity<DeleteReview>, cx: &mut App) {
    let review = review.clone();
    cx.defer(move |cx| {
        let _ = review.update(cx, |review, cx| {
            review.executing = true;
            review.error = None;
            cx.notify();
        });
    });
}

/// Hands a failed run back to its review.
pub fn review_fails(review: &WeakEntity<DeleteReview>, error: String, cx: &mut App) {
    let _ = review.update(cx, |review, cx| {
        review.executing = false;
        review.error = Some(error.into());
        cx.notify();
    });
}

/// Closes the open review and shows what its run did.
pub fn review_ends(window: AnyWindowHandle, summary: CleanupSummary, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            window.close_dialog(cx);
            show_result(summary, None, window, cx);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_keeps_format_from_data_url_mime() {
        let png = picture("data:image/png;base64,iVBORw0KGgo=").expect("png");
        assert_eq!(png.format, ImageFormat::Png);

        let svg = picture("data:image/svg+xml;base64,PHN2Zy8+").expect("svg");
        assert_eq!(svg.format, ImageFormat::Svg);

        assert!(picture("data:application/octet-stream;base64,AA==").is_none());
    }
}
