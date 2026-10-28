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
}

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
