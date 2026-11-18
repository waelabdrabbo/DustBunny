//! The standard About panel resolves its icon by name, and a dev build launched
//! from a bare binary has no bundle to supply one.

use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

const ICON: &[u8] = include_bytes!("../icons/128x128@2x.png");

pub fn install() {
    unsafe {
        let data: *mut AnyObject = msg_send![
            class!(NSData),
            dataWithBytes: ICON.as_ptr().cast::<std::ffi::c_void>(),
            length: ICON.len()
        ];
        if data.is_null() {
            return;
        }

        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithData: data];
        if image.is_null() {
            return;
        }

        let name = NSString::from_str("NSApplicationIcon");
        let _: bool = msg_send![image, setName: &*name];

        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, setApplicationIconImage: image];
        }
        let _: () = msg_send![image, release];
    }
}
