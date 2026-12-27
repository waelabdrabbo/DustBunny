use crate::chrome::{
    LINUX, MACOS, RAIL_TOGGLE_START, TITLEBAR_HEIGHT, caption_buttons, drag_strip,
};
use crate::components::{
    Callout, DropOverlay, Feedback, FeedbackTone, Hint, Hinted as _, Message, TooltipLayer,
};
use crate::features::apps::AppsPage;
use crate::features::cleanup::page::CleanupPage;
use crate::features::debloat::DebloatPage;
use crate::features::home::HomePage;
use crate::features::runtimes::RuntimesPage;
use crate::features::scan::ScanPage;
use crate::features::scan::explorer::kept;
use crate::features::status::StatusPage;
use crate::i18n::{Locale, t};
use crate::menus::{
    Navigate, OpenHelp, OpenSearch, OpenSettings, OpenShortcuts, OpenUpdates, ScanMenu, ToggleRail,
};
use crate::page::PageFrame;
use crate::router::Route;
use crate::services::{Event, system_status::Viewer};
use crate::state::{Geometry, UiState};
use crate::store::{Go, scan_failure_key, settings, store};
use crate::theme::{
    self, CONTROL_LG, CONTROL_MD, CONTROL_SM, FS_BODY, FS_META, FS_MICRO, MOTION_BASE, MOTION_FAST,
    MOTION_LAYOUT, Tokens, tokens, ui_font,
};
use dustbunny_core::scan::ScanStatus;
use dustbunny_core::settings::Theme as ThemeSetting;
use dustbunny_core::system_status::ProcessEntry;
use gpui::{
    Action, AnyElement, AnyView, App, Context, Div, Entity, ExternalPaths, FocusHandle, FontWeight,
    IntoElement, MouseButton, ParentElement, Pixels, Render, Role, ScrollHandle, SharedString,
    Stateful, Styled, Subscription, Window, div, img, prelude::*, px, relative, svg,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _, animation::cubic_bezier};
use gpui_component::window_corner_radii;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

pub const RAIL_WIDTH: Pixels = px(212.);
pub const RAIL_COLLAPSED: Pixels = px(64.);

fn lerp(open: f32, collapsed: f32, t: f32) -> Pixels {
    px(open + (collapsed - open) * t)
}

/// How far the rail is folded, from 0 (open) to 1. The parts of the rail
/// settle at different speeds, so each reads its own duration.
#[derive(Clone, Copy)]
struct RailMotion {
    from: f32,
    to: f32,
    started: Option<Instant>,
}

impl RailMotion {
    fn at_rest(collapsed: bool) -> Self {
        let to = f32::from(u8::from(collapsed));
        Self {
            from: to,
            to,
            started: None,
        }
    }

    fn start(&mut self, collapsed: bool) {
        *self = Self {
            from: self.value(MOTION_LAYOUT),
            started: Some(Instant::now()),
            ..Self::at_rest(collapsed)
        };
    }

    fn value(&self, duration: f32) -> f32 {
        let Some(started) = self.started else {
            return self.to;
        };
        let progress = (started.elapsed().as_secs_f32() / duration).min(1.);
        self.from + (self.to - self.from) * cubic_bezier(0.16, 1., 0.3, 1.)(progress)
    }

    fn settle(&mut self) -> bool {
        if self
            .started
            .is_some_and(|started| started.elapsed().as_secs_f32() >= MOTION_LAYOUT)
        {
            self.started = None;
        }
        self.started.is_none()
    }
}

/// What fills the window beside the rail.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Page(Route),
    Scan {
        id: String,
        tab: Option<SharedString>,
    },
}

impl Place {
    fn route(&self) -> Route {
        match self {
            Self::Page(route) => *route,
            Self::Scan { .. } => Route::Scan,
        }
    }
}

pub struct Shell {
    data_dir: PathBuf,
    place: Place,
    /// Built when the place is first drawn, and dropped on leaving it.
    screen: Option<AnyView>,
    dropping: bool,
    geometry: Option<Geometry>,
    scroll: ScrollHandle,
    rail: RailMotion,
    focus: HashMap<&'static str, FocusHandle>,
    feedback: Entity<Feedback>,
    callout: Entity<Callout>,
    tooltips: Entity<TooltipLayer>,
    #[cfg(debug_assertions)]
    gallery: Option<Entity<crate::components::Gallery>>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(
        data_dir: PathBuf,
        launch_route: Option<Route>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe_window_bounds(window, |this, window, cx| this.track_geometry(window, cx)),
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    store(cx).update(cx, |store, cx| store.load_access(cx));
                }
                cx.notify();
            }),
            cx.subscribe_in(&store(cx), window, |this, _, to: &Go, _, cx| {
                this.go(to, cx);
            }),
            cx.subscribe_in(&store(cx), window, |this, _, event: &Event, window, cx| {
                this.hear(event, window, cx);
            }),
            cx.observe_window_appearance(window, |_, _, cx| {
                if settings(cx).theme == ThemeSetting::System {
                    cx.defer(|cx| theme::set_theme(ThemeSetting::System, cx));
                }
            }),
            // A page keeps text it was built with, e.g. its placeholders.
            cx.observe_global::<Locale>(|this, cx| {
                this.screen = None;
                cx.notify();
            }),
            cx.on_app_quit(|this, _| {
                this.save_geometry();
                std::future::ready(())
            }),
        ];
        let state = UiState::read(cx).clone();
        Self {
            data_dir,
            place: Place::Page(launch_route.unwrap_or(state.last_route)),
            screen: None,
            dropping: false,
            rail: RailMotion::at_rest(state.rail_collapsed),
            geometry: None,
            scroll: ScrollHandle::new(),
            focus: HashMap::new(),
            feedback: cx.new(|_| Feedback::default()),
            callout: Callout::mount(cx),
            tooltips: cx.new(|cx| TooltipLayer::new(window, cx)),
            #[cfg(debug_assertions)]
            gallery: std::env::var_os("DUSTBUNNY_GALLERY")
                .map(|_| cx.new(|cx| crate::components::Gallery::new(window, cx))),
            _subscriptions: subscriptions,
        }
    }

    fn track_geometry(&mut self, window: &Window, cx: &mut Context<Self>) {
        let display = window
            .display(cx)
            .and_then(|display| display.uuid().ok())
            .map(|id| id.to_string());
        self.geometry = Some(Geometry::new(
            window.inner_window_bounds().get_bounds(),
            display,
            window.is_maximized(),
        ));
        cx.notify();
    }

    pub fn save_geometry(&self) {
        if let Some(geometry) = &self.geometry {
            geometry.save(&self.data_dir);
        }
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        self.open(Place::Page(route), cx);
    }

    /// Opens an app's dialog on the System status page, which must be the one
    /// navigated to.
    pub fn show_process(
        &mut self,
        entry: ProcessEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(window, cx);
        let screen = self.screen.clone().map(AnyView::downcast::<StatusPage>);
        if let Some(Ok(page)) = screen {
            page.update(cx, |page, cx| page.show_process(entry, window, cx));
        }
    }

    fn open(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.place != place {
            let route = place.route();
            let scan = match &place {
                Place::Scan { id, .. } => Some(id.clone()),
                Place::Page(_) => None,
            };
            store(cx).update(cx, |store, cx| {
                store.shared.open_scan = scan;
                store.shared.scan_menu = ScanMenu::default();
                cx.notify();
            });
            self.place = place;
            self.screen = None;
            self.scroll = ScrollHandle::new();
            UiState::change(cx, |state| state.last_route = route);
            cx.notify();
        }
    }

    fn go(&mut self, to: &Go, cx: &mut Context<Self>) {
        match to.clone() {
            Go::Home => self.navigate(Route::Scan, cx),
            Go::Scan { id, tab } => self.open(Place::Scan { id, tab }, cx),
            Go::Folder { id, node } => {
                kept(&id, cx, |kept| kept.focus = Some(node));
                let tab = Some("results".into());
                self.screen = None;
                self.open(Place::Scan { id, tab }, cx);
                cx.notify();
            }
            Go::Tell(message) => {
                self.feedback
                    .update(cx, |feedback, cx| feedback.notify(None, message, cx));
            }
        }
    }

    /// Reports a scan that ended while the window showed something else.
    fn hear(&mut self, event: &Event, window: &Window, cx: &mut Context<Self>) {
        let Event::ScanFinished { scan_id, summary } = event else {
            return;
        };
        if summary.status == ScanStatus::Complete && !window.is_window_active() {
            window.request_attention();
        }
        let watched = matches!(&self.place, Place::Scan { id, .. } if id == scan_id);
        if summary.status != ScanStatus::Failed || watched {
            return;
        }
        let id = scan_id.clone();
        let reason = scan_failure_key(summary.error_code.as_deref());
        let feedback = self.feedback.downgrade();
        let message = Message::new(FeedbackTone::Error)
            .title(t(cx, "scan.failed"))
            .text(t(cx, &reason))
            .action(t(cx, "scan.openScan"), move |_, cx| {
                let _ = feedback.update(cx, |feedback, cx| feedback.dismiss(&None, cx));
                crate::store::go(
                    Go::Scan {
                        id: id.clone(),
                        tab: None,
                    },
                    cx,
                );
            });
        self.go(&Go::Tell(message), cx);
    }

    pub fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        UiState::change(cx, |state| state.rail_collapsed = !state.rail_collapsed);
        let collapsed = UiState::read(cx).rail_collapsed;
        if LINUX || cx.reduce_motion() {
            self.rail = RailMotion::at_rest(collapsed);
        } else {
            self.rail.start(collapsed);
        }
        cx.notify();
    }

    /// The rail's own focus handles, so its hints can follow the keyboard.
    fn focus(&mut self, key: &'static str, cx: &App) -> FocusHandle {
        self.focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    fn rail_toggle(&mut self, cx: &App) -> impl IntoElement + use<> {
        // Painted last, but still the first stop for Tab.
        let focus = self.focus("rail-toggle", cx).tab_index(-1);
        let collapsed = UiState::read(cx).rail_collapsed;
        let label = t(
            cx,
            if collapsed {
                "nav.expandRail"
            } else {
                "nav.collapseRail"
            },
        );
        let colors = tokens(cx).clone();
        div()
            .id("rail-toggle")
            .debug_selector(|| "rail-toggle".into())
            .absolute()
            .top((TITLEBAR_HEIGHT - CONTROL_SM) / 2.)
            .inset_s(RAIL_TOGGLE_START, cx)
            .size(CONTROL_SM)
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .group("rail-toggle")
            .hover(|style| style.bg(colors.hover_overlay))
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_expanded(!collapsed)
            .track_focus(&focus)
            .map(|this| pressable(this, &ToggleRail, &colors))
            .hinted(Hint::label(label), Some(&focus))
            .child(
                svg()
                    .path("icons/sidebar-simple-bold.svg")
                    .size(px(16.))
                    .text_color(colors.muted)
                    .group_hover("rail-toggle", |style| style.text_color(colors.text)),
            )
    }

    fn brand(&self, layout: f32, cx: &App) -> impl IntoElement {
        let brand = div().flex_none().flex_row_dir(cx).items_center();
        let fade = 1. - self.rail.value(MOTION_FAST);
        let (brand, mark) = if MACOS {
            (
                brand
                    .h(CONTROL_LG)
                    .mb(px(14.))
                    .gap(lerp(10., 0., layout))
                    .px(lerp(4., 2., layout)),
                img("brand/app-mark.png").size(CONTROL_MD),
            )
        } else {
            (
                brand
                    .h(TITLEBAR_HEIGHT)
                    .mb(px(8.))
                    .gap(px(8.))
                    .ps(RAIL_TOGGLE_START + CONTROL_SM + px(8.) - px(12.), cx),
                img("brand/app-mark.png").size(px(24.)).opacity(fade),
            )
        };
        brand.child(mark.flex_none()).child(
            self.folding_label(t(cx, "app.name"), 160.)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.1)),
        )
    }

    fn folding_label(&self, text: SharedString, width: f32) -> Div {
        div()
            .max_w(lerp(width, 0., self.rail.value(MOTION_BASE)))
            .opacity(1. - self.rail.value(MOTION_FAST))
            .overflow_hidden()
            .whitespace_nowrap()
            .child(text)
    }

    fn search_launcher(&self, layout: f32, cx: &App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        div()
            .id("search-launcher")
            .debug_selector(|| "search-launcher".into())
            .group("search-launcher")
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .overflow_hidden()
            .h(CONTROL_MD)
            .mb(px(14.))
            .mx(lerp(0., 2., layout))
            .gap(lerp(8., 0., layout))
            .ps(lerp(12., 7., layout), cx)
            .pe(lerp(12., 0., layout), cx)
            .rounded_full()
            .bg(colors.surface)
            .shadow(colors.shadow_card.clone())
            .text_size(FS_META)
            .text_color(colors.muted)
            .hover(|style| {
                style
                    .bg(colors.surface_hover)
                    .text_color(colors.text)
                    .shadow(colors.shadow_raised.clone())
            })
            .active(|style| style.bg(colors.surface_sunken))
            .role(Role::Button)
            .aria_label(t(cx, "search.launcher"))
            .aria_keyshortcuts(if MACOS { "Meta+K" } else { "Control+K" })
            .map(|this| pressable(this, &OpenSearch, &colors))
            .child(
                svg()
                    .path("icons/magnifying-glass-bold.svg")
                    .flex_none()
                    .size(px(16.))
                    .text_color(colors.muted)
                    .group_hover("search-launcher", |style| style.text_color(colors.text)),
            )
            .child(
                self.folding_label(t(cx, "common.search"), 200.)
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .h(px(18.))
                    .max_w(lerp(64., 0., self.rail.value(MOTION_BASE)))
                    .px(lerp(6., 0., self.rail.value(MOTION_BASE)))
                    .opacity(1. - self.rail.value(MOTION_FAST))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .rounded_full()
                    .bg(colors.control_bg)
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(if MACOS { "⌘ K" } else { "Ctrl K" }),
            )
    }

    fn rail_link(
        &mut self,
        key: &'static str,
        icon: &'static str,
        (active, bright): (bool, bool),
        update: Option<SharedString>,
        action: &dyn Action,
        cx: &App,
    ) -> Stateful<Div> {
        let (label, focus) = (t(cx, key), self.focus(key, cx));
        let name = match &update {
            Some(update) => format!("{label} · {update}").into(),
            None => label.clone(),
        };
        let layout = self.rail.value(MOTION_LAYOUT);
        let colors = tokens(cx).clone();
        div()
            .id(icon
                .trim_end_matches("-duotone.svg")
                .trim_end_matches("-fill.svg"))
            .group("rail-link")
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .h(CONTROL_LG)
            .gap(lerp(10., 0., layout))
            .px(lerp(11., 9., layout))
            .rounded_full()
            .text_color(if bright { colors.text } else { colors.muted })
            .when(active, |this| {
                this.bg(colors.row_selected).font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |this| {
                this.hover(|style| {
                    let style = style.bg(colors.row_hover);
                    if bright {
                        style
                    } else {
                        style.text_color(colors.text_soft)
                    }
                })
            })
            .aria_label(name.clone())
            .track_focus(&focus)
            .map(|this| pressable(this, action, &colors))
            .when(UiState::read(cx).rail_collapsed, |this| {
                this.hinted(Hint::label(name), Some(&focus))
            })
            .relative()
            .when(update.is_some(), |this| {
                this.child(
                    update_dot(colors.info)
                        .absolute()
                        .top(CONTROL_LG / 2. - px(10.))
                        .inset_s(RAIL_COLLAPSED / 2. - px(10.), cx),
                )
            })
            .child(
                svg()
                    .path(icon)
                    .flex_none()
                    .size(px(18.))
                    .text_color(if bright { colors.text } else { colors.muted })
                    .when(!bright, |this| {
                        this.group_hover("rail-link", |style| style.text_color(colors.text_soft))
                    }),
            )
            .child(self.folding_label(label, 160.))
    }

    fn rail(&mut self, layout: f32, cx: &App) -> impl IntoElement + use<> {
        let links = Route::ALL.map(|route| {
            let active = self.place == Place::Page(route);
            self.rail_link(
                route.nav_key(),
                route.icon(active),
                (active, true),
                None,
                &Navigate(route),
                cx,
            )
            .role(Role::Link)
            .aria_selected(active)
            .debug_selector(move || route.nav_key().into())
        });
        let (brand, launcher) = (
            self.brand(layout, cx).into_any_element(),
            self.search_launcher(layout, cx).into_any_element(),
        );
        let motion = self.rail.value(MOTION_BASE);
        let hint = store(cx).read(cx).updates.hint(cx);
        let version = self.version(hint.clone(), cx);
        let collapsed = UiState::read(cx).rail_collapsed;
        let update = hint.filter(|_| collapsed).map(|(label, _)| label);
        let settings: &dyn Action = if update.is_some() {
            &OpenUpdates
        } else {
            &OpenSettings
        };
        let mut utility = |key, icon, update, action: &dyn Action| {
            div().flex_row_dir(cx).child(
                self.rail_link(key, icon, (false, false), update, action, cx)
                    .role(Role::Button),
            )
        };
        div()
            .id("rail")
            .debug_selector(|| "rail".into())
            .flex_none()
            .flex()
            .flex_col()
            .w(lerp(RAIL_WIDTH.into(), RAIL_COLLAPSED.into(), layout))
            .h_full()
            .px(lerp(12., 14., layout))
            .pt(if MACOS { TITLEBAR_HEIGHT } else { px(0.) })
            .pb(px(12.))
            .child(brand)
            .child(launcher)
            .child(
                div()
                    .id("rail-nav")
                    .role(Role::Navigation)
                    .aria_label(t(cx, "nav.primary"))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(links),
            )
            .child(
                div()
                    .mt_auto()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(utility(
                        "nav.help",
                        "icons/question-duotone.svg",
                        None,
                        &OpenHelp,
                    ))
                    .child(utility(
                        "nav.settings",
                        "icons/gear-six-duotone.svg",
                        update,
                        settings,
                    ))
                    .child(
                        utility(
                            "help.shortcutsTitle",
                            "icons/keyboard-duotone.svg",
                            None,
                            &OpenShortcuts,
                        )
                        .items_center()
                        .justify_between()
                        .gap(lerp(8., 0., motion))
                        .child(version),
                    ),
            )
    }

    /// The version, which opens the update settings while there is an update.
    fn version(&self, hint: Option<(SharedString, SharedString)>, cx: &App) -> AnyElement {
        const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
        let colors = tokens(cx).clone();
        let text = self
            .folding_label(VERSION.into(), 96.)
            .text_size(FS_MICRO)
            .text_color(colors.muted);
        let Some((label, value)) = hint else {
            return text.into_any_element();
        };
        if UiState::read(cx).rail_collapsed {
            return text.into_any_element();
        }
        div()
            .id("rail-version")
            .group("rail-version")
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(4.))
            .role(Role::Button)
            .aria_label(format!("{VERSION} · {label}"))
            .map(|this| pressable(this, &OpenUpdates, &colors))
            .hinted(
                Hint {
                    label: Some(label),
                    value: Some(value),
                    ..Hint::default()
                },
                None,
            )
            .child(text.group_hover("rail-version", |style| style.text_color(colors.text)))
            .child(update_dot(colors.info))
            .into_any_element()
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(debug_assertions)]
        if let Some(gallery) = &self.gallery {
            return crate::page::Page::new(t(cx, self.place.route().title_key()), &self.scroll)
                .child(gallery.clone())
                .into_any_element();
        }
        let screen = match self.screen.clone() {
            Some(screen) => screen,
            None => match &self.place {
                Place::Page(Route::Scan) => cx.new(HomePage::new).into(),
                Place::Page(Route::Cleanup) => cx.new(|cx| CleanupPage::new(window, cx)).into(),
                Place::Page(Route::Apps) => cx.new(|cx| AppsPage::new(window, cx)).into(),
                Place::Page(Route::Runtimes) => cx.new(|cx| RuntimesPage::new(window, cx)).into(),
                Place::Page(Route::Debloat) => cx.new(|cx| DebloatPage::new(window, cx)).into(),
                Place::Page(Route::Status) => cx
                    .new(|cx| StatusPage::new(Viewer::Page, window, cx))
                    .into(),
                Place::Scan { id, tab } => {
                    let (id, tab) = (id.clone(), tab.clone());
                    cx.new(|cx| ScanPage::new(id, tab.as_deref(), window, cx))
                        .into()
                }
            },
        };
        self.screen = Some(screen.clone());
        screen.into_any_element()
    }
}

fn update_dot(color: gpui::Hsla) -> Div {
    div().flex_none().size(px(6.)).rounded_full().bg(color)
}

/// Runs an action on click, Enter or Space, and rings on keyboard focus. The
/// press is claimed so the title bar beneath never starts a window drag.
fn pressable(element: Stateful<Div>, action: &dyn Action, colors: &Tokens) -> Stateful<Div> {
    let action = action.boxed_clone();
    let ring = colors.focus_ring();
    element
        .focusable()
        .tab_index(0)
        .focus_visible(|style| style.shadow(ring))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.rail.settle() {
            window.request_animation_frame();
        }
        let layout = self.rail.value(MOTION_LAYOUT);
        let radii = window_corner_radii(window, cx);
        let rail_width = lerp(RAIL_WIDTH.into(), RAIL_COLLAPSED.into(), layout);
        let rtl = LayoutDirection::global(cx).is_rtl();
        cx.set_global(PageFrame {
            rail: layout,
            width: window.viewport_size().width - rail_width,
            feedback: Some(self.feedback.clone()),
        });
        let page = self.page(window, cx);
        // A drag that leaves the window ends without another event here.
        let dropping = self.dropping && cx.has_active_drag();
        div()
            .id("app-shell")
            .on_drag_move::<ExternalPaths>(cx.listener(|this, _, _, cx| {
                if !this.dropping {
                    this.dropping = true;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, _, cx| {
                this.dropping = false;
                cx.notify();
                let paths = dropped.paths().iter();
                let roots: Vec<_> = paths.map(|path| path.display().to_string()).collect();
                if !roots.is_empty() {
                    store(cx).update(cx, |store, cx| store.scan(roots, cx));
                }
            }))
            .relative()
            .size_full()
            .flex_row_dir(cx)
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .bg(tokens(cx).bg)
            .text_color(tokens(cx).text)
            .font(ui_font(cx))
            .text_size(FS_BODY)
            .line_height(relative(1.45))
            .when(rtl, |this| this.text_right())
            .child(
                div()
                    .id("rail-strip")
                    .absolute()
                    .top_0()
                    .inset_s(px(0.), cx)
                    .w(rail_width)
                    .child(drag_strip(div())),
            )
            .child(self.rail(layout, cx))
            .child(
                div()
                    .id("app-main")
                    .role(Role::Main)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(page),
            )
            // Above the page, whose title bar reaches under it once the rail collapses.
            .child(self.rail_toggle(cx))
            .children(caption_buttons(window, cx))
            .child(DropOverlay::new(dropping))
            .child(self.tooltips.clone())
            .child(self.callout.clone())
    }
}
