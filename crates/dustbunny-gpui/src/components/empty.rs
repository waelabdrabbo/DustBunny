use super::JustifyDir as _;
use super::{Button, ButtonVariant, TextButton, icon, late_fade, spinner};
use crate::i18n::t;
use crate::theme::{FS_BODY, FS_CARD, FS_META, FS_TITLE, MOTION_BASE, RADIUS_MD, Tokens, tokens};
use gpui::{
    App, Div, ElementId, FontWeight, Hsla, Image, ImageFormat, IntoElement, Pixels, RenderOnce,
    Rgba, Role, SharedString, Size, Styled, Window, div, img, prelude::*, px, relative, size,
};
use gpui_base::LogicalStyledExt as _;
use std::sync::Arc;

macro_rules! illustrations {
    ($($name:ident: $file:literal,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Illustration { $($name,)+ }

        impl Illustration {
            pub const ALL: &[Self] = &[$(Self::$name,)+];

            fn source(self) -> &'static str {
                match self {
                    $(Self::$name => include_str!(concat!("../../assets/illustrations/", $file, ".svg")),)+
                }
            }
        }
    };
}

illustrations! {
    Drop: "drop",
    Sweep: "sweep",
    Clean: "clean",
    History: "history",
    Duplicates: "duplicates",
    SearchEmpty: "search-empty",
    DevRuntimes: "dev-runtimes",
    Rules: "rules",
    Compare: "compare",
    NoChanges: "no-changes",
    Error: "error",
    DesktopOnly: "desktop-only",
    CloudMissing: "cloud-missing",
}

fn hex(color: Hsla) -> String {
    let Rgba { r, g, b, .. } = color.into();
    let [r, g, b] = [r, g, b].map(|channel| (channel * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Illustration {
    fn size(self) -> Size<Pixels> {
        match self {
            Self::Drop => size(px(162.), px(134.)),
            Self::Sweep => size(px(220.), px(152.)),
            _ => size(px(136.), px(112.)),
        }
    }

    /// The drawing at its painted size, with the theme's own colours.
    fn svg(self, size: Size<Pixels>, colors: &Tokens) -> String {
        self.source()
            .replacen(
                "<svg",
                &format!(
                    "<svg width=\"{}\" height=\"{}\"",
                    f32::from(size.width),
                    f32::from(size.height)
                ),
                1,
            )
            .replace("var(--accent)", &hex(colors.accent))
            .replace("var(--border-strong)", &hex(colors.border_strong))
            .replace("var(--surface)", &hex(colors.surface))
            .replace("var(--font-ui)", "Inter")
            .replace("var(--font-mono)", "Menlo, monospace")
    }

    fn draw(self, size: Size<Pixels>, cx: &App) -> impl IntoElement {
        let svg = self.svg(size, tokens(cx));
        img(Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            svg.into_bytes(),
        )))
        .flex_none()
        .w(size.width)
        .h(size.height)
    }
}

/// A brand drawing. It is decorative; the words beside it carry the meaning.
pub fn illustration(kind: Illustration, cx: &App) -> impl IntoElement {
    illustration_at(kind, kind.size(), cx)
}

pub fn illustration_at(kind: Illustration, size: Size<Pixels>, cx: &App) -> impl IntoElement {
    kind.draw(size, cx)
}

/// A quiet placeholder for a pane with nothing to show, or a phase that
/// replaces it: one mark, one line of context, one way forward.
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    body: Option<SharedString>,
    detail: Option<SharedString>,
    icon: Option<&'static str>,
    illustration: Option<Illustration>,
    busy: bool,
    large: bool,
    card: bool,
    alert: bool,
    bare: bool,
    action: Option<Button>,
    secondary: Option<TextButton>,
}

impl EmptyState {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            body: None,
            detail: None,
            icon: None,
            illustration: None,
            busy: false,
            large: false,
            card: false,
            alert: false,
            bare: false,
            action: None,
            secondary: None,
        }
    }

    pub fn body(mut self, body: impl Into<SharedString>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// The technical message under a human body, e.g. a command error.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn illustration(mut self, illustration: Illustration) -> Self {
        self.illustration = Some(illustration);
        self
    }

    /// Work in progress: a spinner in place of the mark, announced as status.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    /// Stands in for a page's content instead of marking an empty slot.
    pub fn card(mut self) -> Self {
        self.card = true;
        self
    }

    /// Leaves the fill to the box it sits in.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn alert(mut self) -> Self {
        self.alert = true;
        self
    }

    pub fn action(mut self, action: Button) -> Self {
        self.action = Some(action);
        self
    }

    /// A quieter way out beside the main action.
    pub fn secondary(mut self, action: TextButton) -> Self {
        self.secondary = Some(action);
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let (mark_size, gap) = if self.large { (42., 10.) } else { (36., 8.) };
        let mark = |mark: gpui::AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(mark_size))
                .rounded_full()
                .bg(colors.surface_sunken)
                .child(mark)
                .into_any_element()
        };
        let ink = if self.alert {
            colors.negative
        } else {
            colors.muted
        };
        let lead = if self.busy {
            Some(mark(spinner(px(19.), colors.muted)))
        } else if let Some(kind) = self.illustration {
            let size = if self.large {
                size(px(156.), px(128.))
            } else {
                kind.size()
            };
            Some(
                div()
                    .mb(px(4.))
                    .child(kind.draw(size, cx))
                    .into_any_element(),
            )
        } else {
            self.icon
                .map(|name| mark(icon(name, px(19.), ink).into_any_element()))
        };
        let line = |text: SharedString| div().text_center().child(text);
        div()
            .id("empty-state")
            .when(self.busy || self.alert, |this| {
                this.role(if self.alert {
                    Role::Alert
                } else {
                    Role::Status
                })
                .aria_label(self.title.clone())
            })
            .flex()
            .flex_col()
            .items_center()
            .gap(px(gap))
            .px(px(24.))
            .py(px(if self.large { 56. } else { 24. }))
            .rounded(RADIUS_MD)
            .map(|this| {
                if self.bare {
                    this
                } else if self.card {
                    this.bg(colors.surface).shadow(colors.shadow_card.clone())
                } else {
                    this.bg(colors.surface.alpha(0.7))
                }
            })
            .children(lead)
            .child(
                line(self.title.clone())
                    .id("title")
                    .role(Role::Heading)
                    .aria_level(if self.large { 2 } else { 3 })
                    .aria_label(self.title)
                    .text_size(if self.large { FS_TITLE } else { FS_CARD })
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.25)),
            )
            .children(self.body.map(|body| {
                line(body)
                    .max_w(px(if self.large { 394. } else { 459. }))
                    .text_size(FS_BODY)
                    .text_color(colors.muted)
                    .line_height(relative(1.5))
            }))
            .children(self.detail.map(|detail| {
                line(detail)
                    .max_w(px(424.))
                    .text_size(FS_META)
                    .text_color(colors.muted)
            }))
            .when(self.action.is_some() || self.secondary.is_some(), |this| {
                this.child(
                    div()
                        .flex_row_dir(cx)
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .mt(px(4.))
                        .children(self.action)
                        .children(self.secondary),
                )
            })
    }
}

/// The page or pane retry an error state offers.
pub fn error_state(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &App,
    on_retry: impl Fn(&mut Window, &mut App) + 'static,
) -> EmptyState {
    EmptyState::new(title)
        .illustration(Illustration::Error)
        .detail(detail)
        .alert()
        .action(
            Button::new("retry", t(cx, "common.retry"))
                .variant(ButtonVariant::Primary)
                .on_click(move |_, window, cx| on_retry(window, cx)),
        )
}

/// One placeholder bar.
pub fn skeleton(width: gpui::Length, height: f32, cx: &App) -> Div {
    div()
        .flex_none()
        .w(width)
        .h(px(height))
        .rounded_full()
        .bg(tokens(cx).text.alpha(0.09))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoadingShape {
    Rows,
    /// Rows with an app-sized picture.
    TallRows,
    /// One-line rows with a small picture.
    PictureRows,
    CompactRows,
    Form,
}

/// A pending pane drawn as the rows it is about to hold, so the layout settles
/// once. Its label is announced, since the placeholders say nothing.
#[derive(IntoElement)]
pub struct LoadingState {
    label: SharedString,
    shape: LoadingShape,
    rows: usize,
}

impl LoadingState {
    pub fn new(label: impl Into<SharedString>, shape: LoadingShape, rows: usize) -> Self {
        Self {
            label: label.into(),
            shape,
            rows,
        }
    }
}

impl RenderOnce for LoadingState {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const LINES: [(f32, f32); 4] = [(0.62, 0.38), (0.48, 0.31), (0.74, 0.45), (0.55, 0.35)];
        let opacity = late_fade("loading-state", window, cx);
        let picture = self.shape == LoadingShape::PictureRows;
        let (gap, height, inset, lead) = match self.shape {
            LoadingShape::TallRows => (12., 62., 16., 36.),
            LoadingShape::PictureRows => (8., 38., 10., 22.),
            LoadingShape::CompactRows => (8., 30., 10., 18.),
            _ => (12., 38., 14., 18.),
        };
        div()
            .id("loading-state")
            .role(Role::Status)
            .aria_label(self.label)
            .opacity(opacity)
            .flex()
            .flex_col()
            .gap(px(if picture { 0. } else { 8. }))
            .px(px(2.))
            .py(px(if picture { 4. } else { 14. }))
            .children((0..self.rows).map(|row| {
                if self.shape == LoadingShape::Form {
                    return div()
                        .flex()
                        .flex_col()
                        .items_start_dir(cx)
                        .gap(px(8.))
                        .child(skeleton(relative(0.32).into(), 8., cx))
                        .child(
                            skeleton(relative(1.).into(), 34., cx).rounded(crate::theme::RADIUS_SM),
                        );
                }
                let (line, sub) = LINES[row % LINES.len()];
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(gap))
                    .min_h(px(height))
                    .px(px(inset))
                    .child(skeleton(px(lead).into(), lead, cx).rounded(if picture {
                        crate::theme::RADIUS_XS
                    } else {
                        crate::theme::RADIUS_SM
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .flex_col()
                            .items_start_dir(cx)
                            .gap(px(6.))
                            .child(skeleton(relative(line).into(), 10., cx))
                            .child(skeleton(relative(sub).into(), 7., cx)),
                    )
            }))
    }
}

/// Covers the window while a folder is dragged over it. Draw it on every
/// frame, so it can fade out.
#[derive(IntoElement)]
pub struct DropOverlay {
    id: ElementId,
    active: bool,
}

impl DropOverlay {
    pub fn new(active: bool) -> Self {
        Self {
            id: "drop-overlay".into(),
            active,
        }
    }
}

impl RenderOnce for DropOverlay {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = gpui_base::Presence::new(self.id, self.active)
            .transition(super::ease(MOTION_BASE))
            .sample(window, cx);
        if !shown.should_render() {
            return div();
        }
        let colors = tokens(cx).clone();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.bg.alpha(0.72))
            .opacity(shown.progress)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .px(px(36.))
                    .py(px(28.))
                    .rounded(RADIUS_MD)
                    .bg(colors.surface_raised)
                    .shadow(colors.shadow_dialog.clone())
                    .child(illustration(Illustration::Drop, cx))
                    .child(
                        div()
                            .text_size(FS_CARD)
                            .font_weight(FontWeight::BOLD)
                            .child(t(cx, "drop.title")),
                    )
                    .child(
                        div()
                            .max_w(px(270.))
                            .text_center()
                            .text_size(FS_META)
                            .text_color(colors.muted)
                            .child(t(cx, "drop.body")),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn illustrations_take_every_colour_from_the_theme() {
        for kind in Illustration::ALL {
            let svg = kind.svg(kind.size(), &Tokens::light());
            assert!(svg.starts_with("<svg width="), "{kind:?}");
            assert!(!svg.contains("var("), "{kind:?}");
        }
    }
}
