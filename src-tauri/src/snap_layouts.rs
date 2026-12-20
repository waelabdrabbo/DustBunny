//! The Snap Layouts flyout the maximize button opens. `tauri-plugin-decorum`
//! summons it with Win+Z, which shows the keyboard flyout: unlike the hover
//! flyout of a native maximize button, it stays open when the pointer leaves.
//! The frontend records the flyout once it opens and dismisses it when the
//! pointer comes back over the window.

use tauri::WebviewWindow;

#[cfg(windows)]
mod native {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use tauri::WebviewWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_ESCAPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    /// The foreground window the flyout opened as, or zero when none is open.
    static FLYOUT: AtomicIsize = AtomicIsize::new(0);

    fn foreground() -> isize {
        unsafe { GetForegroundWindow() as isize }
    }

    pub fn track(window: &WebviewWindow) {
        let own = window.hwnd().map(|hwnd| hwnd.0 as isize).unwrap_or(0);
        let current = foreground();
        let flyout = if current != 0 && current != own {
            current
        } else {
            0
        };
        FLYOUT.store(flyout, Ordering::SeqCst);
    }

    /// Presses Escape only while the recorded flyout still has the keyboard,
    /// so the key can never reach another window.
    pub fn dismiss() {
        let flyout = FLYOUT.swap(0, Ordering::SeqCst);
        if flyout == 0 || foreground() != flyout {
            return;
        }
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_ESCAPE,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let inputs = [key(0), key(KEYEVENTF_KEYUP)];
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }
}

#[tauri::command]
pub fn snap_layouts_track(window: WebviewWindow) {
    #[cfg(windows)]
    native::track(&window);
    #[cfg(not(windows))]
    let _ = window;
}

#[tauri::command]
pub fn snap_layouts_dismiss() {
    #[cfg(windows)]
    native::dismiss();
}
