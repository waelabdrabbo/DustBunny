//! The shared controls every page builds from.

mod button;
mod dialog;
mod empty;
mod feedback;
mod field;
#[cfg(debug_assertions)]
mod gallery;
mod layout;
mod list;
mod marks;
mod menu;
mod review;
mod toggles;
mod tooltip;

pub use button::*;
pub use dialog::*;
pub use empty::*;
pub use feedback::*;
pub use field::*;
#[cfg(debug_assertions)]
pub use gallery::Gallery;
pub use layout::*;
pub use list::*;
pub use marks::*;
pub use menu::*;
pub use review::*;
pub use toggles::*;
pub use tooltip::*;

use crate::theme::tokens;
use gpui::{
    App, ClickEvent, ElementId, FocusHandle, Hsla, MouseButton, Pixels, StyleRefinement, Styled,
    Svg, Transformation, Window, prelude::*, px, svg,
};
use gpui_base::motion::Transition;
use std::{rc::Rc, time::Duration};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A bundled Phosphor icon, named without its folder and extension.
pub fn icon(name: &str, size: impl Into<Pixels>, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .flex_none()
        .size(size.into())
        .text_color(color)
}

/// An icon that points along the text, so it mirrors with it.
pub fn dir_icon(name: &str, size: impl Into<Pixels>, color: Hsla, cx: &App) -> Svg {
    let icon = icon(name, size, color);
    if gpui_base::LayoutDirection::global(cx).is_rtl() {
        icon.with_transformation(Transformation::scale(gpui::size(-1., 1.)))
    } else {
        icon
    }
}

/// An unstyled button: rings on keyboard focus only, keeps the keyboard where
/// it was when clicked, and never lets a press drag the title bar beneath.
pub(crate) fn control(
    id: impl Into<ElementId>,
    focus: Option<&FocusHandle>,
    cx: &App,
) -> gpui_base::Button {
    let ring = tokens(cx).focus_ring();
    gpui_base::Button::new(id)
        .flex_none()
        .line_height(gpui::relative(1.45))
        .focus_visible(|style| style.shadow(ring))
        .when_some(focus, |this, focus| this.track_focus(focus))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

/// The hover look of a choice, left off while `off`. gpui colours a label from
/// the hover it last tracked, and tracks it only while a hover style is set, so
/// a picked choice keeps an empty one instead of none.
pub(crate) trait HoverUnless: InteractiveElement + Sized {
    fn hover_unless(
        self,
        off: bool,
        look: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        self.hover(|style| if off { style } else { look(style) })
    }
}

impl<E: InteractiveElement> HoverUnless for E {}

/// Packs a `flex_row_dir` row at its start or end edge. gpui's own start and
/// end ignore the row's direction, so a mirrored row needs them swapped.
pub(crate) trait JustifyDir: Styled + Sized {
    /// Lines a column up at the edge its text starts from.
    fn items_start_dir(self, cx: &App) -> Self {
        if gpui_base::LayoutDirection::global(cx).is_rtl() {
            self.items_end()
        } else {
            self.items_start()
        }
    }

    fn items_end_dir(self, cx: &App) -> Self {
        if gpui_base::LayoutDirection::global(cx).is_rtl() {
            self.items_start()
        } else {
            self.items_end()
        }
    }

    fn justify_start_dir(self, cx: &App) -> Self {
        if gpui_base::LayoutDirection::global(cx).is_rtl() {
            self.justify_end()
        } else {
            self.justify_start()
        }
    }

    fn justify_end_dir(self, cx: &App) -> Self {
        if gpui_base::LayoutDirection::global(cx).is_rtl() {
            self.justify_start()
        } else {
            self.justify_end()
        }
    }
}

impl<E: Styled> JustifyDir for E {}

/// The app's standard easing over a number of seconds.
pub fn ease(seconds: f32) -> Transition {
    Transition::new(Duration::from_secs_f32(seconds))
        .ease(gpui_base::animation::cubic_bezier(0.2, 0., 0., 1.))
}

fn ease_out(seconds: f32) -> Transition {
    Transition::new(Duration::from_secs_f32(seconds))
        .ease(gpui_base::animation::cubic_bezier(0.16, 1., 0.3, 1.))
}

pub(crate) const PILL: Pixels = px(999.);
