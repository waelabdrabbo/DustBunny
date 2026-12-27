//! The floating search panel the global shortcut summons. On macOS it takes
//! the keyboard without bringing the app's other windows forward. Anything
//! that needs the app is handed to the main window.

use super::SearchView;
use crate::chrome::LINUX;
use crate::theme::MOTION_BASE;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Global, IntoElement, Pixels,
    PlatformDisplay, Point, Render, Window, WindowBounds, WindowKind, WindowOptions, div, point,
    prelude::*, px, size,
};
use gpui_component::Root;
use std::rc::Rc;

pub const WIDTH: Pixels = px(640.);
const INITIAL_HEIGHT: Pixels = px(420.);
const MIN_HEIGHT: Pixels = px(96.);
const MAX_HEIGHT: Pixels = px(640.);

#[derive(Default)]
struct OpenPanel(Option<AnyWindowHandle>);

impl Global for OpenPanel {}

/// Shows the panel, or hides it when it is already up.
pub fn toggle(cx: &mut App) {
    if !hide(cx) {
        show(cx);
    }
}

pub fn show(cx: &mut App) {
    if cx.default_global::<OpenPanel>().0.is_some() {
        return;
    }
    let (display, origin, max) = placement(cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            origin,
            size(WIDTH, INITIAL_HEIGHT.min(max)),
        ))),
        display_id: display.map(|display| display.id()),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("app.dustbunny.desktop".into()),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| Panel::new(max, window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opened.await;
        cx.update(|cx| match opened {
            Ok(window) => {
                let _ = window.update(cx, |_, window, _| window.activate_window());
                cx.set_global(OpenPanel(Some(window.into())));
            }
            Err(err) => {
                tracing::warn!(%err, "cannot show the quick search panel");
                crate::app::on_main(cx, super::open_index);
            }
        });
    })
    .detach();
}

/// Closes the panel. False when it was not up.
pub fn hide(cx: &mut App) -> bool {
    let Some(panel) = cx.default_global::<OpenPanel>().0.take() else {
        return false;
    };
    // The panel may be asking for this itself, while it is borrowed.
    cx.defer(move |cx| {
        let _ = panel.update(cx, |_, window, _| window.remove_window());
    });
    true
}

/// The screen under the pointer, or the primary one.
pub fn pointer_display(cx: &App) -> Option<Rc<dyn PlatformDisplay>> {
    cx.displays()
        .into_iter()
        .find(|display| holds_pointer(display.as_ref(), cx))
        .or_else(|| cx.primary_display())
}

/// The screen under the pointer, the panel's corner in the upper part of it,
/// and the tallest it may grow there.
fn placement(cx: &App) -> (Option<Rc<dyn PlatformDisplay>>, Point<Pixels>, Pixels) {
    let Some(display) = pointer_display(cx) else {
        return (None, point(px(0.), px(0.)), MAX_HEIGHT);
    };
    let (origin, max) = place(display.visible_bounds());
    (Some(display), origin, max)
}

fn place(area: Bounds<Pixels>) -> (Point<Pixels>, Pixels) {
    let origin = point(
        area.origin.x + (area.size.width - WIDTH) / 2.,
        area.origin.y + area.size.height * 0.18,
    );
    let max = (area.size.height * 0.7).clamp(MIN_HEIGHT, MAX_HEIGHT);
    (origin, max)
}

/// gpui gives every macOS screen the same corner, so ask the system for it.
#[cfg(target_os = "macos")]
fn holds_pointer(display: &dyn PlatformDisplay, cx: &App) -> bool {
    use objc2_core_graphics::CGDisplayBounds;

    let Some(primary) = cx.primary_display() else {
        return false;
    };
    let screen = CGDisplayBounds(u64::from(display.id()) as u32);
    let at = objc2_app_kit::NSEvent::mouseLocation();
    // AppKit counts up from the bottom of the primary screen.
    let y = f64::from(primary.bounds().size.height) - at.y;
    (screen.origin.x..screen.origin.x + screen.size.width).contains(&at.x)
        && (screen.origin.y..screen.origin.y + screen.size.height).contains(&y)
}

#[cfg(windows)]
fn holds_pointer(display: &dyn PlatformDisplay, _: &App) -> bool {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint},
        UI::WindowsAndMessaging::GetCursorPos,
    };

    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: GetCursorPos writes only the point it is given.
    if unsafe { GetCursorPos(&mut at) } == 0 {
        return false;
    }
    // SAFETY: MonitorFromPoint takes a value POINT and returns an HMONITOR or null.
    let monitor = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONULL) };
    !monitor.is_null() && monitor as usize as u64 == u64::from(display.id())
}

/// Linux does not tell an app where the pointer is outside its windows.
#[cfg(target_os = "linux")]
fn holds_pointer(_: &dyn PlatformDisplay, _: &App) -> bool {
    false
}

struct Panel {
    search: Entity<SearchView>,
    height: Pixels,
}

impl Panel {
    fn new(max: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| SearchView::new(super::Start::Panel(max), window, cx));
        search.update(cx, |search, cx| search.focus(window, cx));
        let mut shown = false;
        cx.observe_window_activation(window, move |_, window, cx| {
            if window.is_window_active() {
                shown = true;
            } else if shown {
                hide(cx);
            }
        })
        .detach();
        cx.on_release(|_, cx| {
            cx.default_global::<OpenPanel>().0 = None;
        })
        .detach();
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        Self {
            search,
            height: INITIAL_HEIGHT.min(max),
        }
    }
}

impl Render for Panel {
    /// Keeps the window as tall as its content, with the top edge in place.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(content) = self.search.read(cx).height() {
            let target = f32::from(content.max(MIN_HEIGHT));
            let height = if LINUX || cx.reduce_motion() {
                target
            } else {
                gpui_base::motion::transition(
                    "panel-height",
                    target,
                    crate::components::ease(MOTION_BASE),
                    window,
                    cx,
                )
            };
            let height = px(height.round());
            if height != self.height {
                self.height = height;
                window.resize(size(WIDTH, height));
            }
        }
        div()
            .size_full()
            .overflow_hidden()
            .child(self.search.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_sits_high_on_whichever_screen_it_opens() {
        let area = Bounds::new(point(px(1440.), px(30.)), size(px(1920.), px(1000.)));
        let (origin, max) = place(area);
        assert_eq!(origin, point(px(2080.), px(210.)));
        assert_eq!(max, MAX_HEIGHT);
        let small = Bounds::new(point(px(0.), px(0.)), size(px(1024.), px(600.)));
        assert_eq!(place(small).1, px(420.));
    }
}
