//! Native window chrome: geometry persistence, frame theme, and macOS vibrancy.

use crate::state::AppState;
use dustbunny_core::settings::Theme as SettingsTheme;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, Runtime, Size, Theme,
    WebviewWindow, Window,
};

const GEOMETRY_FILE: &str = "window-state.json";
const GEOMETRY_VERSION: u32 = 1;

static MATERIAL: OnceLock<&'static str> = OnceLock::new();

pub fn material() -> &'static str {
    MATERIAL.get().copied().unwrap_or("none")
}

fn data_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.try_state::<AppState>()
        .map(|state| state.store.paths.root.clone())
}

fn tauri_theme(theme: SettingsTheme) -> Option<Theme> {
    match theme {
        SettingsTheme::System => None,
        SettingsTheme::Dark => Some(Theme::Dark),
        SettingsTheme::Light => Some(Theme::Light),
    }
}

pub fn apply_theme<R: Runtime>(window: &WebviewWindow<R>, theme: SettingsTheme) {
    // Linux has no window theme API; the GTK frame follows the desktop theme.
    let _ = window.set_theme(tauri_theme(theme));
    let resolved = tauri_theme(theme).or_else(|| window.theme().ok());
    paint_background(window, resolved.unwrap_or(Theme::Dark));
}

/// Repaints the background after the system theme flips, when the app follows it.
pub fn follow_system_theme<R: Runtime>(app: &AppHandle<R>, system: Theme) {
    let follows = app
        .try_state::<AppState>()
        .is_none_or(|state| state.settings().theme == SettingsTheme::System);
    if let (true, Some(window)) = (follows, app.get_webview_window("main")) {
        paint_background(&window, system);
    }
}

/// WebView2 fills the area a resize uncovers with white until the page
/// repaints; the theme's `--bg` keeps that strip invisible.
#[cfg(windows)]
fn paint_background<R: Runtime>(window: &WebviewWindow<R>, theme: Theme) {
    use tauri::window::Color;
    let color = match theme {
        Theme::Light => Color(0xf2, 0xf5, 0xfa, 0xff),
        _ => Color(0x07, 0x0e, 0x1c, 0xff),
    };
    let _ = window.set_background_color(Some(color));
}

#[cfg(not(windows))]
fn paint_background<R: Runtime>(_window: &WebviewWindow<R>, _theme: Theme) {}

#[cfg(target_os = "macos")]
fn apply_material<R: Runtime>(window: &WebviewWindow<R>) -> &'static str {
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    let effects = EffectsBuilder::new()
        .effect(Effect::UnderWindowBackground)
        .state(EffectState::Active)
        .build();
    let _ = window.set_effects(effects);
    "vibrancy"
}

#[cfg(not(target_os = "macos"))]
fn apply_material<R: Runtime>(_window: &WebviewWindow<R>) -> &'static str {
    "none"
}

#[cfg(target_os = "macos")]
pub fn unlock_high_refresh_rate<R: Runtime>(window: &WebviewWindow<R>) {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, sel};
    use objc2_foundation::NSString;

    const FEATURE_KEY: &str = "PreferPageRenderingUpdatesNear60FPSEnabled";

    unsafe fn disable_feature(
        prefs: *mut AnyObject,
        prefs_cls: &AnyClass,
        list_sel: objc2::runtime::Sel,
        experimental: bool,
    ) -> bool {
        let cls_responds: bool = unsafe { msg_send![prefs_cls, respondsToSelector: list_sel] };
        let set_sel = if experimental {
            sel!(_setEnabled:forExperimentalFeature:)
        } else {
            sel!(_setEnabled:forFeature:)
        };
        let prefs_responds: bool = unsafe { msg_send![prefs, respondsToSelector: set_sel] };
        if !cls_responds || !prefs_responds {
            return false;
        }

        let features: *mut AnyObject = if experimental {
            unsafe { msg_send![prefs_cls, _experimentalFeatures] }
        } else {
            unsafe { msg_send![prefs_cls, _features] }
        };
        if features.is_null() {
            return false;
        }

        let target = NSString::from_str(FEATURE_KEY);
        let count: usize = unsafe { msg_send![features, count] };
        for index in 0..count {
            let feature: *mut AnyObject = unsafe { msg_send![features, objectAtIndex: index] };
            if feature.is_null() {
                continue;
            }
            let has_key: bool = unsafe { msg_send![feature, respondsToSelector: sel!(key)] };
            if !has_key {
                continue;
            }
            let key: *mut AnyObject = unsafe { msg_send![feature, key] };
            if key.is_null() {
                continue;
            }
            let matches: bool = unsafe { msg_send![key, isEqualToString: &*target] };
            if matches {
                if experimental {
                    let _: () = unsafe {
                        msg_send![prefs, _setEnabled: false, forExperimentalFeature: feature]
                    };
                } else {
                    let _: () =
                        unsafe { msg_send![prefs, _setEnabled: false, forFeature: feature] };
                }
                return true;
            }
        }
        false
    }

    let _ = window.with_webview(|webview| unsafe {
        let wk_webview = webview.inner().cast::<AnyObject>();
        if wk_webview.is_null() {
            return;
        }
        let config: *mut AnyObject = msg_send![wk_webview, configuration];
        if config.is_null() {
            return;
        }
        let prefs: *mut AnyObject = msg_send![config, preferences];
        if prefs.is_null() {
            return;
        }
        let Some(prefs_cls) = AnyClass::get(c"WKPreferences") else {
            return;
        };
        if !disable_feature(prefs, prefs_cls, sel!(_features), false) {
            let _ = disable_feature(prefs, prefs_cls, sel!(_experimentalFeatures), true);
        }
    });
}

#[cfg(target_os = "macos")]
const TITLE_ROW_HEIGHT: f64 = 52.0;

/// AppKit draws the legacy window buttons (taller, lower in a shorter
/// titlebar) when the binary links an SDK before macOS 26 or runs on an
/// earlier macOS, so the inset that centres them in the title row is read
/// from a window this process lays out rather than fixed in the config.
#[cfg(target_os = "macos")]
fn traffic_light_inset_y() -> Option<f64> {
    use objc2::msg_send;
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    const STYLE: usize = 1 | 2 | 4 | 8 | (1 << 15);
    const BACKING_BUFFERED: usize = 2;

    let class = AnyClass::get(c"NSWindow")?;
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class, alloc];
        let window: Option<Retained<AnyObject>> = msg_send![
            alloc,
            initWithContentRect: rect,
            styleMask: STYLE,
            backing: BACKING_BUFFERED,
            defer: true
        ];
        let window = window?;
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        let close: *mut AnyObject = msg_send![&*window, standardWindowButton: 0usize];
        let close = close.as_ref()?;
        let frame: NSRect = msg_send![close, frame];
        Some(TITLE_ROW_HEIGHT / 2.0 + frame.origin.y - frame.size.height / 2.0)
    }
}

/// The macOS config declares the main window with `create: false` so its
/// traffic light inset can follow the chrome AppKit actually draws.
#[cfg(target_os = "macos")]
pub fn create_main_window<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::{LogicalPosition, WebviewWindowBuilder};

    if app.get_webview_window("main").is_some() {
        return Ok(());
    }
    let Some(config) = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .cloned()
    else {
        return Ok(());
    };
    let x = config
        .traffic_light_position
        .as_ref()
        .map_or(20.0, |position| position.x);
    let mut builder = WebviewWindowBuilder::from_config(app, &config)?;
    if let Some(y) = traffic_light_inset_y() {
        builder = builder.traffic_light_position(LogicalPosition::new(x, y));
    }
    builder.build()?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn create_main_window<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<()> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn unlock_high_refresh_rate<R: Runtime>(_window: &WebviewWindow<R>) {}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let theme = app
        .try_state::<AppState>()
        .map(|state| state.settings().theme)
        .unwrap_or(SettingsTheme::System);

    if let Some(dir) = data_dir(app) {
        restore_geometry(&window, &dir);
    }
    apply_theme(&window, theme);
    unlock_high_refresh_rate(&window);
    let _ = MATERIAL.set(apply_material(&window));
}

#[derive(Debug, Serialize, Deserialize)]
struct Geometry {
    version: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

fn save_values(data_dir: &Path, geometry: Geometry) {
    let path = data_dir.join(GEOMETRY_FILE);
    if serde_json::to_vec_pretty(&geometry)
        .ok()
        .and_then(|bytes| std::fs::write(path, bytes).ok())
        .is_none()
    {
        tracing::warn!("cannot persist window geometry");
    }
}

fn geometry_of<R: Runtime>(window: &Window<R>) -> Option<Geometry> {
    let position = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    Some(Geometry {
        version: GEOMETRY_VERSION,
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: window.is_maximized().unwrap_or(false),
    })
}

pub fn save_window<R: Runtime>(window: &Window<R>) {
    let Some(dir) = data_dir(window.app_handle()) else {
        return;
    };
    if let Some(geometry) = geometry_of(window) {
        save_values(&dir, geometry);
    }
}

pub fn save_webview<R: Runtime>(window: &WebviewWindow<R>) {
    let Some(dir) = data_dir(window.app_handle()) else {
        return;
    };
    let Some(position) = window.outer_position().ok() else {
        return;
    };
    let Some(size) = window.outer_size().ok() else {
        return;
    };
    save_values(
        &dir,
        Geometry {
            version: GEOMETRY_VERSION,
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            maximized: window.is_maximized().unwrap_or(false),
        },
    );
}

fn intersects_monitor<R: Runtime>(window: &WebviewWindow<R>, geometry: &Geometry) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    monitors.iter().any(|monitor| {
        let position = monitor.position();
        let size = monitor.size();
        let overlap_x = (geometry.x + geometry.width as i32).min(position.x + size.width as i32)
            - geometry.x.max(position.x);
        let overlap_y = (geometry.y + geometry.height as i32).min(position.y + size.height as i32)
            - geometry.y.max(position.y);
        overlap_x >= 100 && overlap_y >= 80
    })
}

fn restore_geometry<R: Runtime>(window: &WebviewWindow<R>, data_dir: &Path) {
    let path = data_dir.join(GEOMETRY_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let Ok(geometry) = serde_json::from_slice::<Geometry>(&bytes) else {
        return;
    };
    if geometry.version != GEOMETRY_VERSION || geometry.width < 640 || geometry.height < 400 {
        return;
    }

    let _ = window.set_size(Size::Physical(PhysicalSize::new(
        geometry.width,
        geometry.height,
    )));
    if intersects_monitor(window, &geometry) {
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(
            geometry.x, geometry.y,
        )));
    } else {
        let _ = window.center();
    }
    if geometry.maximized {
        let _ = window.maximize();
    }
}
