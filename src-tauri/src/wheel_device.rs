//! Observes macOS `NSScrollWheel` events to tell each webview whether the
//! active scroll device emits discrete notched ticks (`!hasPreciseScrollingDeltas`)
//! or continuous pixel deltas (trackpad, Magic Mouse, smooth-scroll daemons).
//! Events are returned unmodified.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, class, msg_send};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use tauri::{AppHandle, Manager};

const NS_EVENT_MASK_SCROLL_WHEEL: u64 = 1 << 22;

thread_local! {
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

fn is_discrete(event: *mut AnyObject) -> bool {
    unsafe {
        let precise: bool = msg_send![event, hasPreciseScrollingDeltas];
        let phase: usize = msg_send![event, phase];
        let momentum: usize = msg_send![event, momentumPhase];
        !precise && phase == 0 && momentum == 0
    }
}

pub fn install(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        install_on_main_thread(handle);
    });
}

fn install_on_main_thread(app: AppHandle) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    let already_installed = MONITOR.with(|slot| slot.borrow().is_some());
    if already_installed {
        return;
    }

    let synced: RefCell<HashMap<String, (usize, bool)>> = RefCell::new(HashMap::new());
    let block = RcBlock::new(move |event: NonNull<AnyObject>| -> *mut AnyObject {
        let ptr = event.as_ptr();
        let discrete = is_discrete(ptr);
        let script = if discrete {
            "window.__dustbunnyWheelDevice='discrete'"
        } else {
            "window.__dustbunnyWheelDevice='precise'"
        };

        let mut cache = synced.borrow_mut();
        for (label, webview) in app.webview_windows() {
            let window_id = webview.ns_window().map(|p| p as usize).unwrap_or(0);
            if cache.get(&label) == Some(&(window_id, discrete)) {
                continue;
            }
            if webview.eval(script).is_ok() {
                cache.insert(label, (window_id, discrete));
            }
        }
        ptr
    });

    let monitor: Option<Retained<AnyObject>> = unsafe {
        msg_send![
            class!(NSEvent),
            addLocalMonitorForEventsMatchingMask: NS_EVENT_MASK_SCROLL_WHEEL,
            handler: &*block
        ]
    };

    if let Some(monitor) = monitor {
        MONITOR.with(|slot| *slot.borrow_mut() = Some(monitor));
    }
}
