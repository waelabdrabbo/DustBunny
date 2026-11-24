//! Opt-in system-wide shortcut that summons DustBunny straight into the Dust
//! Index search overlay.

use dustbunny_core::settings::normalize_shortcut_chord;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShortcutStatus {
    pub supported: bool,
    pub registered: bool,
    pub chord: Option<String>,
    pub error: Option<String>,
}

static CURRENT_STATUS: Mutex<Option<ShortcutStatus>> = Mutex::new(None);

pub fn current_status(configured: Option<String>) -> ShortcutStatus {
    if let Ok(slot) = CURRENT_STATUS.lock()
        && let Some(status) = slot.as_ref()
    {
        return status.clone();
    }
    ShortcutStatus {
        supported: cfg!(target_os = "macos"),
        registered: false,
        chord: configured,
        error: None,
    }
}

pub fn apply_shortcut(app: &AppHandle, raw_chord: Option<String>) -> ShortcutStatus {
    let chord = match raw_chord {
        None => None,
        Some(raw) if raw.trim().is_empty() => None,
        Some(raw) => match normalize_shortcut_chord(&raw) {
            Ok(normalized) => Some(normalized),
            Err(err) => {
                let status = ShortcutStatus {
                    supported: cfg!(target_os = "macos"),
                    registered: false,
                    chord: None,
                    error: Some(err.to_string()),
                };
                store_status(&status);
                return status;
            }
        },
    };

    #[cfg(target_os = "macos")]
    let status = macos::register(app, chord);

    #[cfg(not(target_os = "macos"))]
    let status = {
        let _ = app;
        ShortcutStatus {
            supported: false,
            registered: false,
            chord,
            error: None,
        }
    };

    store_status(&status);
    status
}

fn store_status(status: &ShortcutStatus) {
    if let Ok(mut slot) = CURRENT_STATUS.lock() {
        *slot = Some(status.clone());
    }
}

#[cfg(target_os = "macos")]
fn trigger_global_search(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    let _ = app.emit("open-global-search", ());
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{ShortcutStatus, trigger_global_search};
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};
    use tauri::AppHandle;

    type OSStatus = i32;
    type EventHandlerCallRef = *mut c_void;
    type EventRef = *mut c_void;
    type EventTargetRef = *mut c_void;
    type EventHotKeyRef = *mut c_void;
    type EventHandlerRef = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
    const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"DBNY");
    const HOTKEY_ID: u32 = 1;

    const CMD_KEY: u32 = 1 << 8;
    const SHIFT_KEY: u32 = 1 << 9;
    const OPTION_KEY: u32 = 1 << 11;
    const CONTROL_KEY: u32 = 1 << 12;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> EventTargetRef;
        fn InstallEventHandler(
            in_target: EventTargetRef,
            in_handler: extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus,
            in_num_types: u32,
            in_list: *const EventTypeSpec,
            in_user_data: *mut c_void,
            out_ref: *mut EventHandlerRef,
        ) -> OSStatus;
        fn RegisterEventHotKey(
            in_hot_key_code: u32,
            in_hot_key_modifiers: u32,
            in_hot_key_id: EventHotKeyID,
            in_target: EventTargetRef,
            in_options: u32,
            out_ref: *mut EventHotKeyRef,
        ) -> OSStatus;
        fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> OSStatus;
    }

    struct HotkeySlot(usize);
    static REGISTERED_REF: Mutex<Option<HotkeySlot>> = Mutex::new(None);
    static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
    static HANDLER_INSTALLED: OnceLock<()> = OnceLock::new();

    extern "C" fn hotkey_callback(
        _next: EventHandlerCallRef,
        _event: EventRef,
        _user_data: *mut c_void,
    ) -> OSStatus {
        if let Some(app) = APP_HANDLE.get() {
            trigger_global_search(app);
        }
        0
    }

    fn parse_macos_chord(chord: &str) -> Option<(u32, u32)> {
        let mut mods = 0u32;
        let mut key_code: Option<u32> = None;
        for part in chord.split('+') {
            match part {
                "CommandOrControl" => mods |= CMD_KEY,
                "Control" => mods |= CONTROL_KEY,
                "Alt" => mods |= OPTION_KEY,
                "Shift" => mods |= SHIFT_KEY,
                other => key_code = mac_keycode(other),
            }
        }
        Some((mods, key_code?))
    }

    fn mac_keycode(key: &str) -> Option<u32> {
        let code = match key {
            "A" => 0,
            "S" => 1,
            "D" => 2,
            "F" => 3,
            "H" => 4,
            "G" => 5,
            "Z" => 6,
            "X" => 7,
            "C" => 8,
            "V" => 9,
            "B" => 11,
            "Q" => 12,
            "W" => 13,
            "E" => 14,
            "R" => 15,
            "Y" => 16,
            "T" => 17,
            "1" => 18,
            "2" => 19,
            "3" => 20,
            "4" => 21,
            "6" => 22,
            "5" => 23,
            "9" => 25,
            "7" => 26,
            "8" => 28,
            "0" => 29,
            "O" => 31,
            "U" => 32,
            "I" => 34,
            "P" => 35,
            "L" => 37,
            "J" => 38,
            "K" => 40,
            "/" => 44,
            "N" => 45,
            "M" => 46,
            "Space" => 49,
            "F1" => 122,
            "F2" => 120,
            "F3" => 99,
            "F4" => 118,
            "F5" => 96,
            "F6" => 97,
            "F7" => 98,
            "F8" => 100,
            "F9" => 101,
            "F10" => 109,
            "F11" => 103,
            "F12" => 111,
            _ => return None,
        };
        Some(code)
    }

    pub fn register(app: &AppHandle, chord: Option<String>) -> ShortcutStatus {
        let _ = APP_HANDLE.set(app.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let chord_clone = chord.clone();
        let dispatch = app.run_on_main_thread(move || {
            let result = unsafe {
                if let Ok(mut slot) = REGISTERED_REF.lock()
                    && let Some(prev) = slot.take()
                {
                    let _ = UnregisterEventHotKey(prev.0 as EventHotKeyRef);
                }

                let Some(chord_str) = chord_clone else {
                    let _ = tx.send(ShortcutStatus {
                        supported: true,
                        registered: false,
                        chord: None,
                        error: None,
                    });
                    return;
                };

                let Some((mods, key_code)) = parse_macos_chord(&chord_str) else {
                    let _ = tx.send(ShortcutStatus {
                        supported: true,
                        registered: false,
                        chord: None,
                        error: Some(format!("unsupported key in shortcut: {chord_str}")),
                    });
                    return;
                };

                HANDLER_INSTALLED.get_or_init(|| {
                    let spec = EventTypeSpec {
                        event_class: K_EVENT_CLASS_KEYBOARD,
                        event_kind: K_EVENT_HOT_KEY_PRESSED,
                    };
                    let mut handler_ref: EventHandlerRef = std::ptr::null_mut();
                    let _ = InstallEventHandler(
                        GetApplicationEventTarget(),
                        hotkey_callback,
                        1,
                        &spec,
                        std::ptr::null_mut(),
                        &mut handler_ref,
                    );
                });

                let mut hotkey_ref: EventHotKeyRef = std::ptr::null_mut();
                let id = EventHotKeyID {
                    signature: HOTKEY_SIGNATURE,
                    id: HOTKEY_ID,
                };
                let status_code = RegisterEventHotKey(
                    key_code,
                    mods,
                    id,
                    GetApplicationEventTarget(),
                    0,
                    &mut hotkey_ref,
                );
                if status_code == 0 && !hotkey_ref.is_null() {
                    if let Ok(mut slot) = REGISTERED_REF.lock() {
                        *slot = Some(HotkeySlot(hotkey_ref as usize));
                    }
                    ShortcutStatus {
                        supported: true,
                        registered: true,
                        chord: Some(chord_str),
                        error: None,
                    }
                } else {
                    ShortcutStatus {
                        supported: true,
                        registered: false,
                        chord: None,
                        error: Some(
                            "shortcut could not be registered (may already be in use)".to_owned(),
                        ),
                    }
                }
            };
            let _ = tx.send(result);
        });

        if dispatch.is_err() {
            return ShortcutStatus {
                supported: true,
                registered: false,
                chord,
                error: Some("cannot dispatch shortcut registration to main thread".to_owned()),
            };
        }
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .unwrap_or(ShortcutStatus {
                supported: true,
                registered: false,
                chord,
                error: Some("timed out registering shortcut".to_owned()),
            })
    }
}
