//! Opt-in system-wide shortcut that summons the Dust Index search panel.
//! A Wayland session lets no app grab a key, so there the
//! user binds the panel's launch command in their desktop settings instead.

use super::{Event, Services};
use dustbunny_core::settings::normalize_shortcut_chord;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::cell::RefCell;
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub struct ShortcutStatus {
    pub supported: bool,
    pub registered: bool,
    pub chord: Option<String>,
    pub error: Option<String>,
    /// The command to bind in the desktop's own shortcut settings when the
    /// app cannot register a global key itself.
    pub launch_command: Option<String>,
}

/// The launch flag that summons the panel, for a desktop shortcut bound to a
/// command where the app cannot register a global key itself.
pub const PANEL_FLAG: &str = "--quick-search";

fn launch_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {PANEL_FLAG}", exe.display()))
}

fn supported() -> bool {
    #[cfg(target_os = "linux")]
    return !wayland_session();
    #[cfg(not(target_os = "linux"))]
    true
}

#[cfg(target_os = "linux")]
fn wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind.eq_ignore_ascii_case("wayland"))
}

fn status(registered: bool, chord: Option<String>, error: Option<String>) -> ShortcutStatus {
    let supported = supported();
    ShortcutStatus {
        supported,
        registered,
        chord,
        error,
        launch_command: if supported { None } else { launch_command() },
    }
}

static CURRENT_STATUS: Mutex<Option<ShortcutStatus>> = Mutex::new(None);

pub fn current_status(configured: Option<String>) -> ShortcutStatus {
    if let Ok(slot) = CURRENT_STATUS.lock()
        && let Some(status) = slot.as_ref()
    {
        return status.clone();
    }
    status(false, configured, None)
}

/// Registers the chord, or none. Runs on the main thread.
pub fn apply_shortcut(app: &Services, raw_chord: Option<String>) -> ShortcutStatus {
    let chord = match raw_chord {
        None => None,
        Some(raw) if raw.trim().is_empty() => None,
        Some(raw) => match normalize_shortcut_chord(&raw) {
            Ok(normalized) => Some(normalized),
            Err(err) => {
                let status = status(false, None, Some(err.to_string()));
                store_status(&status);
                return status;
            }
        },
    };

    let status = if !supported() {
        status(false, chord, None)
    } else {
        register(app, chord)
    };
    store_status(&status);
    status
}

fn store_status(status: &ShortcutStatus) {
    if let Ok(mut slot) = CURRENT_STATUS.lock() {
        *slot = Some(status.clone());
    }
}

thread_local! {
    static REGISTERED: RefCell<Option<(GlobalHotKeyManager, Option<HotKey>)>> =
        const { RefCell::new(None) };
}

fn register(app: &Services, chord: Option<String>) -> ShortcutStatus {
    let failed = |err: String| {
        let error = format!("shortcut could not be registered (may already be in use): {err}");
        status(false, None, Some(error))
    };
    REGISTERED.with_borrow_mut(|slot| {
        if slot.is_none() {
            if chord.is_none() {
                return status(false, None, None);
            }
            match GlobalHotKeyManager::new() {
                Ok(manager) => *slot = Some((manager, None)),
                Err(err) => return failed(err.to_string()),
            }
            let app = app.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state() == HotKeyState::Pressed {
                    app.emit(Event::ToggleQuickSearch);
                }
            }));
        }
        let Some((manager, held)) = slot else {
            return failed(String::new());
        };
        if let Some(previous) = held.take() {
            let _ = manager.unregister(previous);
        }
        let Some(chord) = chord else {
            return status(false, None, None);
        };
        let key: HotKey = match chord.parse() {
            Ok(key) => key,
            Err(_) => {
                let error = format!("unsupported key in shortcut: {chord}");
                return status(false, None, Some(error));
            }
        };
        match manager.register(key) {
            Ok(()) => {
                *held = Some(key);
                status(true, Some(chord), None)
            }
            Err(err) => failed(err.to_string()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chord_the_settings_accept_names_a_real_key() {
        let keys = ["A", "Z", "0", "9", "/", "Space", "F1", "F12"];
        for key in keys {
            let chord = normalize_shortcut_chord(&format!("CommandOrControl+Shift+{key}"));
            let chord = chord.unwrap();
            assert!(chord.parse::<HotKey>().is_ok(), "{chord}");
        }
    }
}
