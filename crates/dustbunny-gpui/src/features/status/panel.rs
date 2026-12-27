//! The System status overview the tray icon opens. It samples only while it is
//! up, and hands anything that needs the app to the main window.

use super::{StatusPage, ready, recent};
use crate::app::{open_page, open_process};
use crate::components::{Button, ButtonVariant, JustifyDir as _, control};
use crate::features::search::panel::pointer_display;
use crate::features::status::cards::{panel_cards, panel_waiting};
use crate::features::status::processes::process_icon;
use crate::format::{memory, percent};
use crate::i18n::t;
use crate::menus::Navigate;
use crate::router::Route;
use crate::services::system_status::Viewer;
use crate::theme::{FS_META, RADIUS_MD, RADIUS_XS, tokens};
use dustbunny_core::system_status::ProcessEntry;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle,
    FontWeight, Global, IntoElement, KeyDownEvent, Pixels, Point, Render, Role, ScrollHandle,
    SharedString, Window, WindowBounds, WindowKind, WindowOptions, div, point, prelude::*, px,
    size,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::{ElementExt as _, Root, scroll::ScrollableElement as _};
use std::time::{Duration, Instant};

const WIDTH: Pixels = px(360.);
const PAD: Pixels = px(8.);
const MARGIN: Pixels = px(8.);
const FIRST_HEIGHT: Pixels = px(602.);
const TOP_APPS: usize = 5;
/// A click on the icon takes the focus from the panel, which closes it before
/// the click is heard.
const SAME_CLICK: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Overview {
    window: Option<AnyWindowHandle>,
    closed: Option<Instant>,
    /// The press that is still down closed the panel.
    closing: bool,
    height: Option<Pixels>,
}

impl Global for Overview {}

/// The tray icon was pressed or let go. Linux only reports the latter.
pub fn clicked(pressed: bool, cx: &mut App) {
    if pressed {
        let closing = hide(cx) || just_closed(cx);
        cx.default_global::<Overview>().closing = closing;
        return;
    }
    let closing = std::mem::take(&mut cx.default_global::<Overview>().closing);
    if !closing && !hide(cx) && !just_closed(cx) {
        show(cx);
    }
}

fn just_closed(cx: &mut App) -> bool {
    let closed = cx.default_global::<Overview>().closed;
    closed.is_some_and(|at| at.elapsed() < SAME_CLICK)
}

pub fn show(cx: &mut App) {
    recent::stop_warming(cx);
    let overview = cx.default_global::<Overview>();
    if overview.window.is_some() {
        return;
    }
    let wanted = overview.height.unwrap_or(FIRST_HEIGHT);
    let display = pointer_display(cx);
    let (origin, height, max) = match &display {
        Some(display) => {
            let area = display.visible_bounds();
            let max = area.size.height - MARGIN * 2.;
            let height = wanted.min(max);
            (
                place(area, pointer_x(display.as_ref()), height),
                height,
                max,
            )
        }
        None => (Point::default(), wanted, wanted),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            origin,
            size(WIDTH, height),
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
        cx.default_global::<Overview>().window = Some(window.window_handle());
        let view = cx.new(|cx| Panel::new(height, max, window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opened.await;
        cx.update(|cx| match opened {
            Ok(window) => {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
            Err(err) => {
                tracing::warn!(%err, "cannot show the tray overview");
                open_page(Route::Status, cx);
            }
        });
    })
    .detach();
}

/// Closes the panel. False when it was not up.
fn hide(cx: &mut App) -> bool {
    let overview = cx.default_global::<Overview>();
    let Some(panel) = overview.window.take() else {
        return false;
    };
    overview.closed = Some(Instant::now());
    // The panel may be asking for this itself, while it is borrowed.
    cx.defer(move |cx| {
        let _ = panel.update(cx, |_, window, _| window.remove_window());
    });
    true
}

/// Under the pointer when the system tells where it is, otherwise at the end of
/// the screen, against the edge that holds the tray.
fn place(area: Bounds<Pixels>, pointer: Option<Pixels>, height: Pixels) -> Point<Pixels> {
    let first = area.left() + MARGIN;
    let last = (area.right() - WIDTH - MARGIN).max(first);
    let x = pointer.map_or(last, |at| (at - WIDTH / 2.).clamp(first, last));
    let y = if cfg!(windows) {
        area.bottom() - height - MARGIN
    } else {
        area.top() + MARGIN
    };
    point(x, y)
}

#[cfg(target_os = "macos")]
fn pointer_x(display: &dyn gpui::PlatformDisplay) -> Option<Pixels> {
    let screen = objc2_core_graphics::CGDisplayBounds(u64::from(display.id()) as u32);
    let at = objc2_app_kit::NSEvent::mouseLocation();
    Some(px((at.x - screen.origin.x) as f32))
}

#[cfg(not(target_os = "macos"))]
fn pointer_x(_: &dyn gpui::PlatformDisplay) -> Option<Pixels> {
    None
}

struct Panel {
    page: Entity<StatusPage>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    height: Pixels,
    max: Pixels,
}

impl Panel {
    fn new(height: Pixels, max: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = cx.new(|cx| StatusPage::new(Viewer::Panel, window, cx));
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut shown = false;
        cx.observe_window_activation(window, move |_, window, cx| {
            if window.is_window_active() {
                shown = true;
            } else if shown {
                hide(cx);
            }
        })
        .detach();
        let own = window.window_handle();
        cx.on_release(move |_, cx| {
            let overview = cx.default_global::<Overview>();
            if overview.window == Some(own) {
                overview.window = None;
            }
        })
        .detach();
        Self {
            page,
            focus,
            scroll: ScrollHandle::new(),
            height,
            max,
        }
    }

    // shortcut: the window grows from its top edge, so on Windows the first opening can end above the taskbar, until gpui can move a window
    fn fit(&mut self, content: Pixels, window: &mut Window, cx: &mut App) {
        let height = content.min(self.max).ceil();
        if height != self.height {
            self.height = height;
            let live = self.page.read(cx).live.as_ref();
            if live.is_some_and(|live| ready(&live.processes).is_some()) {
                cx.default_global::<Overview>().height = Some(height);
            }
            window.resize(size(WIDTH, height));
        }
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        div()
            .id("overview")
            .debug_selector(|| "overview".into())
            .role(Role::Dialog)
            .aria_label(t(cx, "status.title"))
            .track_focus(&self.focus)
            .on_key_down(|event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    hide(cx);
                }
            })
            .on_action(|Navigate(route): &Navigate, _, cx| {
                hide(cx);
                open_page(*route, cx);
            })
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .id("overview-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .p(PAD)
                            .on_prepaint(move |bounds, window, cx| {
                                let this = this.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = this.update(cx, |this, cx| {
                                        this.fit(bounds.size.height, window, cx);
                                    });
                                });
                            })
                            .child(self.page.clone()),
                    ),
            )
            .vertical_scrollbar(&self.scroll)
    }
}

impl StatusPage {
    /// The page's cards and top processes, sized for the panel.
    pub(super) fn panel(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let problems = self.problems();
        let cards = match self.readings(&problems, cx) {
            Some(readings) => panel_cards(&readings, window, cx),
            None => panel_waiting(cx),
        };
        let list = self.live.as_ref().and_then(|live| ready(&live.processes));
        let apps = list.map(|list| top_apps(&list.entries, cx));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(cards)
            .children(apps)
            .child(
                div().flex_row_dir(cx).justify_center().child(
                    Button::new("overview-open", t(cx, "status.openPage"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(Navigate(Route::Status)), cx);
                        }),
                ),
            )
            .into_any_element()
    }
}

fn top_apps(entries: &[ProcessEntry], cx: &mut App) -> impl IntoElement + use<> {
    let colors = tokens(cx).clone();
    let line = |cx: &App| {
        div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .w_full()
            .px(px(6.))
    };
    let name = || div().flex_1().min_w_0().truncate();
    let figure = |text: SharedString, cx: &App| {
        div()
            .flex_none()
            .w(px(64.))
            .flex_row_dir(cx)
            .justify_end_dir(cx)
            .child(text)
    };
    let head = line(cx)
        .pb(px(2.))
        .text_color(colors.muted)
        .child(name().child(t(cx, "status.topApps")))
        .child(figure(t(cx, "status.memory"), cx))
        .child(figure(t(cx, "status.processor"), cx));
    let rows: Vec<_> = entries
        .iter()
        .take(TOP_APPS)
        .enumerate()
        .map(|(index, entry)| {
            let mark = process_icon(entry, false, cx).size(px(18.));
            let title = SharedString::from(&entry.name);
            let opened = entry.clone();
            control(("overview-app", index), None, cx)
                .debug_selector(move || format!("overview-app-{index}"))
                .accessibility_label(title.clone())
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .w_full()
                .px(px(6.))
                .py(px(2.))
                .rounded(RADIUS_XS)
                .hover(|style| style.bg(colors.row_hover))
                .on_click(move |_, _, cx| {
                    hide(cx);
                    open_process(opened.clone(), cx);
                })
                .child(mark)
                .child(name().font_weight(FontWeight::MEDIUM).child(title))
                .child(figure(memory(entry.memory_bytes).into(), cx))
                .child(figure(percent(entry.usage, 1).into(), cx))
        })
        .collect();
    div()
        .id("overview-apps")
        .role(Role::List)
        .aria_label(t(cx, "status.topApps"))
        .w_full()
        .flex()
        .flex_col()
        .px(px(4.))
        .py(px(6.))
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
        .text_size(FS_META)
        .text_color(colors.text_soft)
        .child(head)
        .children(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overview_stays_on_the_screen_it_opens_on() {
        let area = Bounds::new(point(px(100.), px(30.)), size(px(1000.), px(900.)));
        let x = |pointer| place(area, pointer, px(600.)).x;
        assert_eq!(x(Some(px(600.))), px(600.) - WIDTH / 2.);
        assert_eq!(x(Some(px(1095.))), px(1100.) - WIDTH - MARGIN);
        assert_eq!(x(Some(px(0.))), px(108.));
        assert_eq!(x(None), px(1100.) - WIDTH - MARGIN);
        let y = place(area, None, px(600.)).y;
        assert_eq!(y, px(if cfg!(windows) { 322. } else { 38. }));
    }
}
