use crate::state::{Geometry, WINDOW_MIN_SIZE, restore_window};
#[cfg(not(target_os = "macos"))]
use crate::{i18n::t, theme::tokens};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Styled, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowDecorations, WindowOptions, div, px, size,
};
use gpui_component::TitleBar;

pub const MACOS: bool = cfg!(target_os = "macos");
pub const LINUX: bool = cfg!(target_os = "linux");

pub const TITLEBAR_HEIGHT: Pixels = px(if MACOS { 52. } else { 48. });
pub const RAIL_TOGGLE_START: Pixels = px(if MACOS { 84. } else { 18. });
pub const TRAFFIC_LIGHTS_CLEARANCE: Pixels = px(88.);
pub const CAPTION_AREA: Pixels = px(if MACOS {
    0.
} else if LINUX {
    120.
} else {
    138.
});

pub fn window_options(geometry: Option<&Geometry>, cx: &App) -> WindowOptions {
    let (display_id, bounds) = restore_window(geometry, cx);
    WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(size(px(WINDOW_MIN_SIZE.0), px(WINDOW_MIN_SIZE.1))),
        titlebar: Some(TitlebarOptions {
            title: Some("DustBunny".into()),
            appears_transparent: true,
            traffic_light_position: traffic_light_position(),
        }),
        app_id: Some("app.dustbunny.desktop".into()),
        window_background: if LINUX {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        },
        window_decorations: LINUX.then_some(WindowDecorations::Client),
        ..TitleBar::window_options()
    }
}

/// AppKit draws taller window buttons when the binary links an SDK before
/// macOS 26 or runs on an earlier macOS, so their height is measured.
#[cfg(target_os = "macos")]
fn traffic_light_position() -> Option<gpui::Point<Pixels>> {
    use objc2_app_kit::{NSWindow, NSWindowButton, NSWindowStyleMask};

    let close = NSWindow::standardWindowButton_forStyleMask(
        NSWindowButton::CloseButton,
        NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::FullSizeContentView,
        objc2::MainThreadMarker::new()?,
    )?;
    let height = px(close.frame().size.height as f32);
    Some(gpui::point(px(20.), (TITLEBAR_HEIGHT - height) / 2.))
}

#[cfg(not(target_os = "macos"))]
fn traffic_light_position() -> Option<gpui::Point<Pixels>> {
    None
}

/// Hides the window but keeps it, the way a macOS app closes its main window.
#[cfg(target_os = "macos")]
pub fn hide_window(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
        // SAFETY: gpui hands out its live NSView, and this runs on the main thread.
        let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
        if let Some(window) = view.window() {
            window.orderOut(None);
        }
    }
}

/// A strip of window title bar: it drags the window and double-clicks to zoom.
pub fn drag_strip(content: impl IntoElement) -> TitleBar {
    TitleBar::new()
        .window_controls(false)
        .h(TITLEBAR_HEIGHT)
        .pl(px(0.))
        .pr(px(0.))
        .border_b_0()
        .bg(gpui::transparent_black())
        .child(div().size_full().child(content))
}

#[cfg(target_os = "macos")]
pub fn caption_buttons(_: &Window, _: &App) -> Option<AnyElement> {
    None
}

#[cfg(not(target_os = "macos"))]
fn caption_font(cx: &App) -> &'static str {
    static FONT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FONT.get_or_init(|| pick_caption_font(&cx.text_system().all_font_names()))
}

#[cfg(any(not(target_os = "macos"), test))]
fn pick_caption_font(installed: &[String]) -> &'static str {
    if installed
        .iter()
        .any(|name| name.eq_ignore_ascii_case("Segoe Fluent Icons"))
    {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}

#[cfg(not(target_os = "macos"))]
pub fn caption_buttons(window: &Window, cx: &App) -> Option<AnyElement> {
    use gpui::{MouseButton, Role, WindowControlArea, prelude::*, svg};
    use gpui_base::LogicalStyledExt as _;

    let colors = tokens(cx).clone();
    let maximized = window.is_maximized();
    let active = window.is_window_active();
    let (maximize_key, maximize_glyph, maximize_icon) = if maximized {
        ("window.restore", "\u{e923}", "icons/copy-bold.svg")
    } else {
        ("window.maximize", "\u{e922}", "icons/square-bold.svg")
    };
    let buttons = [
        (
            "window.minimize",
            "\u{e921}",
            "icons/minus-bold.svg",
            WindowControlArea::Min,
        ),
        (
            maximize_key,
            maximize_glyph,
            maximize_icon,
            WindowControlArea::Max,
        ),
        (
            "window.close",
            "\u{e8bb}",
            "icons/x-bold.svg",
            WindowControlArea::Close,
        ),
    ]
    .map(|(key, glyph, icon, area)| {
        let close = area == WindowControlArea::Close;
        let button = div()
            .id(key)
            .role(Role::Button)
            .aria_label(t(cx, key))
            .flex()
            .items_center()
            .justify_center()
            .occlude();
        if LINUX {
            button
                .size(px(24.))
                .rounded_full()
                .bg(colors.hover_overlay)
                .hover(|style| style.bg(colors.press_overlay))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    _ => window.dispatch_action(Box::new(crate::menus::CloseWindow), cx),
                })
                .child(svg().path(icon).size(px(14.)).text_color(if active {
                    colors.text
                } else {
                    colors.muted
                }))
        } else {
            button
                .w(px(46.))
                .h(TITLEBAR_HEIGHT)
                .window_control_area(area)
                .font_family(caption_font(cx))
                .text_size(px(10.))
                .text_color(if active { colors.text } else { colors.muted })
                .hover(|style| {
                    if close {
                        style.bg(colors.negative).text_color(colors.negative_ink)
                    } else {
                        style.bg(colors.hover_overlay).text_color(colors.text)
                    }
                })
                .child(glyph)
        }
    });
    Some(
        div()
            .absolute()
            .top_0()
            .inset_e(px(0.), cx)
            .h(TITLEBAR_HEIGHT)
            .flex_row_dir(cx)
            .items_center()
            .when(LINUX, |this| this.gap(px(12.)).px(px(12.)))
            .children(buttons)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_caption_font_falls_back_to_mdl2_when_fluent_is_missing() {
        let win11 = vec!["Segoe UI".to_owned(), "Segoe Fluent Icons".to_owned()];
        assert_eq!(pick_caption_font(&win11), "Segoe Fluent Icons");
        let win10 = vec!["Segoe UI".to_owned(), "Segoe MDL2 Assets".to_owned()];
        assert_eq!(pick_caption_font(&win10), "Segoe MDL2 Assets");
    }
}
