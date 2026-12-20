//! The floating search panel the global shortcut summons. On macOS it is a
//! non-activating `NSPanel`: it takes the keyboard without bringing the app's
//! other windows forward. On Windows and Linux it is a frameless, always-on-top
//! window outside the taskbar. Anything that needs the app is handed to the
//! main window.

use crate::commands::{ApiError, ApiResult};
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

#[cfg(target_os = "macos")]
use macos as native;
#[cfg(not(target_os = "macos"))]
use portable as native;

pub const LABEL: &str = "quick-search";

/// The launch flag that summons the panel, for a desktop shortcut bound to a
/// command where the app cannot register a global key itself.
pub const FLAG: &str = "--quick-search";

const URL: &str = "quick-search.html";
const TITLE: &str = "DustBunny Search";
const WIDTH: f64 = 640.0;
const INITIAL_HEIGHT: f64 = 420.0;
const MIN_HEIGHT: f64 = 96.0;
const MAX_HEIGHT: f64 = 640.0;
const RESIZE_DURATION: Duration = Duration::from_millis(180);

static LAUNCHED_FOR_PANEL: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);
static SHOW_GEN: AtomicU64 = AtomicU64::new(0);
static MAX: Mutex<f64> = Mutex::new(MAX_HEIGHT);

#[derive(Clone, Copy, Debug, Serialize)]
pub struct QuickSearchState {
    pub visible: bool,
    pub max_height: f64,
}

pub fn is_requested<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> bool {
    args.iter().any(|arg| arg.as_ref() == FLAG)
}

/// Records that this process was started only to show the panel, so the main
/// window stays hidden until the user asks for it.
pub fn mark_launched_for_panel() {
    LAUNCHED_FOR_PANEL.store(true, Ordering::SeqCst);
}

pub fn launched_for_panel() -> bool {
    LAUNCHED_FOR_PANEL.load(Ordering::SeqCst)
}

/// The command a desktop shortcut can run to summon the panel.
pub fn launch_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {FLAG}", exe.display()))
}

fn max_height() -> f64 {
    MAX.lock().map(|max| *max).unwrap_or(MAX_HEIGHT)
}

fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Where the panel's top-left corner goes, in the upper part of the screen
/// under the pointer, and the tallest it may grow there.
fn placement(app: &AppHandle) -> (Option<PhysicalPosition<i32>>, f64) {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return (None, MAX_HEIGHT);
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let width = f64::from(area.size.width);
    let height = f64::from(area.size.height);
    let x = f64::from(area.position.x) + (width - WIDTH * scale) / 2.0;
    let y = f64::from(area.position.y) + height * 0.18;
    let max = (height / scale * 0.7).clamp(MIN_HEIGHT, MAX_HEIGHT);
    (
        Some(PhysicalPosition::new(x.round() as i32, y.round() as i32)),
        max,
    )
}

fn show(app: &AppHandle) -> tauri::Result<()> {
    native::ensure(app)?;
    let (position, max) = placement(app);
    if let Ok(mut slot) = MAX.lock() {
        *slot = max;
    }
    let was_shown = SHOWN.swap(true, Ordering::SeqCst);
    let generation = SHOW_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    if let Err(err) = native::show(app, position, max, !was_shown) {
        SHOWN.store(false, Ordering::SeqCst);
        return Err(err);
    }
    if !was_shown {
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            if SHOWN.load(Ordering::SeqCst) && SHOW_GEN.load(Ordering::SeqCst) == generation {
                let reveal_handle = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    if SHOWN.load(Ordering::SeqCst) && SHOW_GEN.load(Ordering::SeqCst) == generation
                    {
                        native::reveal(&reveal_handle);
                    }
                });
            }
        });
    }
    let _ = app.emit_to(
        LABEL,
        "quick-search-shown",
        QuickSearchState {
            visible: true,
            max_height: max,
        },
    );
    Ok(())
}

fn hide(app: &AppHandle) {
    SHOW_GEN.fetch_add(1, Ordering::SeqCst);
    if !SHOWN.swap(false, Ordering::SeqCst) {
        return;
    }
    native::hide(app);
    let _ = app.emit_to(LABEL, "quick-search-hidden", ());
}

/// Shows the panel, or hides it when it is already up. Runs on the main thread.
pub fn toggle(app: &AppHandle) -> tauri::Result<()> {
    if SHOWN.load(Ordering::SeqCst) {
        hide(app);
        Ok(())
    } else {
        show(app)
    }
}

/// Toggles the panel from any thread; without a panel the main window opens
/// its own search instead.
pub fn request_toggle(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(err) = toggle(&handle) {
            tracing::warn!(?err, "cannot show the quick search panel");
            focus_main(&handle);
            let _ = handle.emit("open-global-search", ());
        }
    });
}

/// Shows the panel from any thread without hiding it when it is already up;
/// without a panel the main window opens its own search instead.
pub fn request_show(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(err) = show(&handle) {
            tracing::warn!(?err, "cannot show the quick search panel");
            focus_main(&handle);
            let _ = handle.emit("open-global-search", ());
        }
    });
}

/// Builds the panel ahead of the first press, so summoning it never waits
/// for a webview to load.
pub fn prepare(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(err) = native::ensure(&handle) {
            tracing::warn!(?err, "cannot build the quick search panel");
        }
    });
}

/// Drops the panel and its webview once no shortcut can summon it.
pub fn release(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        hide(&handle);
        native::release(&handle);
    });
}

#[tauri::command]
pub fn quick_search_state() -> QuickSearchState {
    QuickSearchState {
        visible: SHOWN.load(Ordering::SeqCst),
        max_height: max_height(),
    }
}

#[tauri::command]
pub fn quick_search_hide(app: AppHandle) {
    hide(&app);
}

#[tauri::command]
pub fn quick_search_fit(app: AppHandle, height: f64, animate: Option<bool>) {
    native::set_height(
        &app,
        height.clamp(MIN_HEIGHT, max_height()),
        animate.unwrap_or(false),
    );
}

#[tauri::command]
pub fn quick_search_reveal(app: AppHandle) {
    if SHOWN.load(Ordering::SeqCst) {
        native::reveal(&app);
    }
}

#[tauri::command]
pub fn quick_search_handoff(app: AppHandle, handoff: serde_json::Value) -> ApiResult<()> {
    hide(&app);
    focus_main(&app);
    app.emit_to("main", "search-handoff", handoff)
        .map_err(|err| ApiError {
            code: "window".to_owned(),
            message: err.to_string(),
        })
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{INITIAL_HEIGHT, LABEL, RESIZE_DURATION, TITLE, URL, WIDTH};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use tauri::{
        AppHandle, PhysicalPosition, TitleBarStyle, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    };
    use tauri_nspanel::{
        CollectionBehavior, ManagerExt, PanelHandle, PanelLevel, StyleMask, WebviewWindowExt,
    };

    #[allow(clippy::unused_unit)]
    mod class {
        use tauri_nspanel::tauri_panel;

        tauri_panel! {
            panel!(QuickSearchPanel {
                config: {
                    can_become_key_window: true,
                    can_become_main_window: false,
                    is_floating_panel: true
                }
            })

            panel_event!(QuickSearchPanelEvents {
                window_did_resign_key(notification: &NSNotification) -> ()
            })
        }

        /// Calls `on_resign` whenever the panel stops being the key window.
        pub fn on_resign_key(
            panel: &tauri_nspanel::PanelHandle<tauri::Wry>,
            on_resign: impl Fn() + 'static,
        ) {
            let events = QuickSearchPanelEvents::new();
            events.window_did_resign_key(move |_| on_resign());
            panel.set_event_handler(Some(events.as_ref()));
        }
    }
    use class::QuickSearchPanel;

    fn hide_window_buttons(window: &WebviewWindow) {
        let Ok(ns_window) = window.ns_window() else {
            return;
        };
        let ns_window = ns_window.cast::<AnyObject>();
        for button in 0usize..3 {
            unsafe {
                let control: *mut AnyObject = msg_send![ns_window, standardWindowButton: button];
                if let Some(control) = control.as_ref() {
                    let _: () = msg_send![control, setHidden: true];
                }
            }
        }
    }

    fn panel(app: &AppHandle) -> Option<PanelHandle<tauri::Wry>> {
        app.get_webview_panel(LABEL).ok()
    }

    pub fn ensure(app: &AppHandle) -> tauri::Result<()> {
        if panel(app).is_some() {
            return Ok(());
        }
        let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(URL.into()))
            .title(TITLE)
            .inner_size(WIDTH, INITIAL_HEIGHT)
            .resizable(false)
            .minimizable(false)
            .maximizable(false)
            .closable(false)
            .title_bar_style(TitleBarStyle::Overlay)
            .hidden_title(true)
            .visible(false)
            .focused(false)
            .skip_taskbar(true)
            .build()?;
        hide_window_buttons(&window);
        crate::window_chrome::unlock_high_refresh_rate(&window);

        let panel = window.to_panel::<QuickSearchPanel>()?;
        panel
            .add_style_mask(StyleMask::empty().nonactivating_panel().into())
            .map_err(|err| tauri::Error::Io(std::io::Error::other(format!("{err:?}"))))?;
        panel.set_level(PanelLevel::Floating.value());
        panel.set_collection_behavior(
            CollectionBehavior::new()
                .can_join_all_spaces()
                .full_screen_auxiliary()
                .transient()
                .into(),
        );
        panel.set_hides_on_deactivate(false);

        let handle = app.clone();
        class::on_resign_key(&panel, move || super::hide(&handle));
        Ok(())
    }

    /// Resizes the panel with its top edge fixed; AppKit frames grow upward.
    /// The animator retargets an animation already in flight, and a
    /// zero-length one cancels it before an immediate resize.
    pub fn set_height(app: &AppHandle, height: f64, animate: bool) {
        let Some(panel) = panel(app) else {
            return;
        };
        let ns_panel = panel.as_panel();
        unsafe {
            let frame: NSRect = msg_send![ns_panel, frame];
            if (frame.size.height - height).abs() < 0.5 {
                return;
            }
            let top = frame.origin.y + frame.size.height;
            let next = NSRect::new(
                NSPoint::new(frame.origin.x, top - height),
                NSSize::new(frame.size.width, height),
            );
            let duration = if animate {
                RESIZE_DURATION.as_secs_f64()
            } else {
                0.0
            };
            let _: () = msg_send![class!(NSAnimationContext), beginGrouping];
            let context: *mut AnyObject = msg_send![class!(NSAnimationContext), currentContext];
            if let Some(context) = context.as_ref() {
                let _: () = msg_send![context, setDuration: duration];
            }
            let animator: *mut AnyObject = msg_send![ns_panel, animator];
            if let Some(animator) = animator.as_ref() {
                let _: () = msg_send![animator, setFrame: next, display: true];
            }
            let _: () = msg_send![class!(NSAnimationContext), endGrouping];
            if !animate {
                let _: () = msg_send![ns_panel, setFrame: next, display: true];
            }
        }
    }

    fn set_alpha(app: &AppHandle, alpha: f64) {
        if let Some(panel) = panel(app) {
            unsafe {
                let _: () = msg_send![panel.as_panel(), setAlphaValue: alpha];
            }
        }
    }

    pub fn reveal(app: &AppHandle) {
        set_alpha(app, 1.0);
    }

    pub fn show(
        app: &AppHandle,
        position: Option<PhysicalPosition<i32>>,
        max: f64,
        hidden_until_ready: bool,
    ) -> tauri::Result<()> {
        let panel = panel(app).ok_or(tauri::Error::WindowNotFound)?;
        if let Some(position) = position
            && let Some(window) = tauri::Manager::get_webview_window(app, LABEL)
        {
            let _ = window.set_position(position);
        }
        let current: NSRect = unsafe { msg_send![panel.as_panel(), frame] };
        set_height(app, current.size.height.min(max), false);
        if hidden_until_ready {
            set_alpha(app, 0.0);
        }
        panel.show_and_make_key();
        Ok(())
    }

    pub fn hide(app: &AppHandle) {
        if let Some(panel) = panel(app) {
            panel.hide();
        }
    }

    pub fn release(app: &AppHandle) {
        if let Some(panel) = panel(app)
            && let Some(window) = panel.to_window()
        {
            let _ = window.destroy();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod portable {
    use super::{INITIAL_HEIGHT, LABEL, RESIZE_DURATION, TITLE, URL, WIDTH};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    use tauri::{
        AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
        WebviewWindowBuilder, WindowEvent,
    };

    fn window(app: &AppHandle) -> Option<WebviewWindow> {
        app.get_webview_window(LABEL)
    }

    pub fn ensure(app: &AppHandle) -> tauri::Result<()> {
        if window(app).is_some() {
            return Ok(());
        }
        let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(URL.into()))
            .title(TITLE)
            .inner_size(WIDTH, INITIAL_HEIGHT)
            .decorations(false)
            .shadow(true);
        #[cfg(windows)]
        let builder = builder.scroll_bar_style(tauri::webview::ScrollBarStyle::FluentOverlay);
        let window = builder
            .resizable(false)
            .minimizable(false)
            .maximizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible(false)
            .focused(false)
            .build()?;
        let handle = app.clone();
        window.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                super::hide(&handle);
            }
        });
        Ok(())
    }

    static RESIZE_GEN: AtomicU64 = AtomicU64::new(0);

    fn logical_height(window: &WebviewWindow) -> Option<f64> {
        let scale = window.scale_factor().ok()?;
        let size = window.inner_size().ok()?;
        Some(f64::from(size.height) / scale)
    }

    /// Window origins are the top-left corner here, so a resize keeps the top.
    /// Each step lands on the main thread behind a generation check, so a
    /// newer resize always wins over a step still in flight. WebKitGTK paints
    /// blank frames while a window resizes repeatedly, so Linux snaps.
    pub fn set_height(app: &AppHandle, height: f64, animate: bool) {
        let generation = RESIZE_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        let Some(window) = window(app) else {
            return;
        };
        let from = match logical_height(&window) {
            Some(from) if animate && !cfg!(target_os = "linux") => from,
            _ => {
                let _ = window.set_size(LogicalSize::new(WIDTH, height));
                return;
            }
        };
        if (from - height).abs() < 0.5 {
            return;
        }
        std::thread::spawn(move || {
            let start = Instant::now();
            loop {
                if RESIZE_GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                let t = (start.elapsed().as_secs_f64() / RESIZE_DURATION.as_secs_f64()).min(1.0);
                let eased = 1.0 - (1.0 - t).powi(3);
                let step = from + (height - from) * eased;
                let target = window.clone();
                let _ = window.run_on_main_thread(move || {
                    if RESIZE_GEN.load(Ordering::SeqCst) == generation {
                        let _ = target.set_size(LogicalSize::new(WIDTH, step));
                    }
                });
                if t >= 1.0 {
                    return;
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        });
    }

    pub fn reveal(_app: &AppHandle) {}

    pub fn show(
        app: &AppHandle,
        position: Option<PhysicalPosition<i32>>,
        max: f64,
        _hidden_until_ready: bool,
    ) -> tauri::Result<()> {
        let window = window(app).ok_or(tauri::Error::WindowNotFound)?;
        if let Some(position) = position {
            let _ = window.set_position(position);
        }
        let scale = window.scale_factor().unwrap_or(1.0);
        if let Ok(size) = window.inner_size() {
            let height = f64::from(size.height) / scale;
            if height > max {
                set_height(app, max, false);
            }
        }
        window.show()?;
        let _ = window.set_focus();
        Ok(())
    }

    pub fn hide(app: &AppHandle) {
        RESIZE_GEN.fetch_add(1, Ordering::SeqCst);
        if let Some(window) = window(app) {
            let _ = window.hide();
        }
    }

    pub fn release(app: &AppHandle) {
        if let Some(window) = window(app) {
            let _ = window.destroy();
        }
    }
}
