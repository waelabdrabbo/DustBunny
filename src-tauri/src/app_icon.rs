//! Native application icon helpers: installs DustBunny's own About-panel icon
//! in macOS dev builds and extracts per-app PNG data URLs for the Applications
//! inventory.

use std::path::Path;

#[cfg(all(target_os = "macos", debug_assertions))]
const ICON: &[u8] = include_bytes!("../icons/128x128@2x.png");

#[cfg(all(target_os = "macos", debug_assertions))]
pub fn install() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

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

/// Extract a PNG (or SVG on Linux) data URL representing an installed
/// application's icon at `size_px × size_px`.
pub fn icon_data_url_for_app(
    install_path: &Path,
    icon_hint: Option<&str>,
    size_px: u32,
) -> Option<String> {
    let size_px = size_px.clamp(16, 256);
    #[cfg(target_os = "macos")]
    {
        let _ = icon_hint;
        macos_icon_data_url(install_path, size_px)
    }
    #[cfg(not(target_os = "macos"))]
    {
        non_macos_icon_data_url(install_path, icon_hint, size_px)
    }
}

#[cfg(target_os = "macos")]
fn macos_icon_data_url(path: &Path, size_px: u32) -> Option<String> {
    use base64::Engine as _;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    if !path.exists() {
        return None;
    }

    const NS_BITMAP_IMAGE_FILE_TYPE_PNG: usize = 4;
    const NS_COMPOSITING_OPERATION_SOURCE_OVER: usize = 2;
    const NS_IMAGE_INTERPOLATION_HIGH: usize = 3;

    autoreleasepool(|_| unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        if workspace.is_null() {
            return None;
        }
        let ns_path = NSString::from_str(&path.to_string_lossy());
        let image: *mut AnyObject = msg_send![workspace, iconForFile: &*ns_path];
        if image.is_null() {
            return None;
        }

        let dim = size_px as isize;
        let color_space = NSString::from_str("NSCalibratedRGBColorSpace");
        let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
        let rep: *mut AnyObject = msg_send![
            rep,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
            pixelsWide: dim,
            pixelsHigh: dim,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: &*color_space,
            bytesPerRow: 0isize,
            bitsPerPixel: 0isize
        ];
        if rep.is_null() {
            return None;
        }

        let size = NSSize::new(f64::from(size_px), f64::from(size_px));
        let _: () = msg_send![rep, setSize: size];

        let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
        let context: *mut AnyObject =
            msg_send![class!(NSGraphicsContext), graphicsContextWithBitmapImageRep: rep];
        if context.is_null() {
            let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
            let _: () = msg_send![rep, release];
            return None;
        }
        let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: context];
        let _: () = msg_send![context, setImageInterpolation: NS_IMAGE_INTERPOLATION_HIGH];

        let target = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let source = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let _: () = msg_send![
            image,
            drawInRect: target,
            fromRect: source,
            operation: NS_COMPOSITING_OPERATION_SOURCE_OVER,
            fraction: 1.0f64
        ];
        let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];

        let props: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        let png_data: *mut AnyObject = msg_send![
            rep,
            representationUsingType: NS_BITMAP_IMAGE_FILE_TYPE_PNG,
            properties: props
        ];

        let result = if !png_data.is_null() {
            let len: usize = msg_send![png_data, length];
            let ptr: *const u8 = msg_send![png_data, bytes];
            if len > 0 && !ptr.is_null() {
                let bytes = std::slice::from_raw_parts(ptr, len);
                Some(format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(bytes)
                ))
            } else {
                None
            }
        } else {
            None
        };

        let _: () = msg_send![rep, release];
        result
    })
}

#[cfg(not(target_os = "macos"))]
fn non_macos_icon_data_url(
    _install_path: &Path,
    icon_hint: Option<&str>,
    size_px: u32,
) -> Option<String> {
    use base64::Engine as _;
    use std::path::PathBuf;

    let raw = icon_hint?.trim().trim_matches('"');
    let raw = raw.split(',').next()?.trim();
    if raw.is_empty() {
        return None;
    }

    let candidate = PathBuf::from(raw);
    let resolved = if candidate.is_file() {
        Some(candidate)
    } else if !raw.contains(['/', '\\']) {
        find_themed_icon(raw)
    } else {
        None
    }?;

    let ext = resolved
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)?;
    if ext == "svg" {
        let bytes = std::fs::read(&resolved).ok()?;
        if bytes.is_empty() || bytes.len() > 256 * 1024 {
            return None;
        }
        return Some(format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
    }
    dustbunny_core::duplicates::thumbnail_data_url(&resolved, size_px).ok()
}

#[cfg(not(target_os = "macos"))]
fn find_themed_icon(name: &str) -> Option<std::path::PathBuf> {
    let mut bases = vec![
        std::path::PathBuf::from("/usr/share/icons/hicolor"),
        std::path::PathBuf::from("/usr/local/share/icons/hicolor"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        bases.push(std::path::PathBuf::from(home).join(".local/share/icons/hicolor"));
    }
    for base in &bases {
        for size in ["128x128", "64x64", "256x256", "48x48", "scalable"] {
            for ext in ["png", "svg"] {
                let candidate = base.join(size).join("apps").join(format!("{name}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    for ext in ["png", "svg"] {
        let candidate =
            std::path::PathBuf::from("/usr/share/pixmaps").join(format!("{name}.{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn extracts_png_icon_for_macos_app_bundle() {
        let bundle = Path::new("/System/Applications/Calculator.app");
        if !bundle.exists() {
            return;
        }
        let data_url = icon_data_url_for_app(bundle, None, 64).expect("icon data url");
        assert!(data_url.starts_with("data:image/png;base64,"));
        assert!(data_url.len() > 128);
    }
}
