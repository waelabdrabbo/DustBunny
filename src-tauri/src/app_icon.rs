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
    #[cfg(windows)]
    {
        windows_icon_data_url(install_path, icon_hint, size_px)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        non_macos_icon_data_url(install_path, icon_hint, size_px)
    }
}

/// Parse a Windows `DisplayIcon` registry string such as
/// `"C:\Program Files\Acme\acme.exe",0` or `"C:\App\icon.ico"` into a file path
/// and optional icon index.
#[cfg(any(windows, test))]
pub fn parse_windows_icon_hint(hint: &str) -> Option<(String, i32)> {
    let trimmed = hint.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (raw_path, index) = if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some((quoted, tail)) = rest.split_once('"') {
            let idx = tail
                .trim()
                .strip_prefix(',')
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0);
            (quoted.trim(), idx)
        } else {
            (rest.trim(), 0)
        }
    } else if let Some((head, tail)) = trimmed.rsplit_once(',') {
        if let Ok(idx) = tail.trim().parse::<i32>() {
            (head.trim(), idx)
        } else {
            (trimmed, 0)
        }
    } else {
        (trimmed, 0)
    };
    let clean = raw_path.trim().trim_matches('"');
    if clean.is_empty() {
        None
    } else {
        Some((clean.to_owned(), index))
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

#[cfg(windows)]
fn windows_icon_data_url(
    install_path: &Path,
    icon_hint: Option<&str>,
    size_px: u32,
) -> Option<String> {
    let (candidate, icon_index) = icon_hint
        .and_then(parse_windows_icon_hint)
        .map(|(path, idx)| (std::path::PathBuf::from(path), idx))
        .filter(|(path, _)| path.is_file())
        .or_else(|| find_windows_exe_in_dir(install_path).map(|path| (path, 0)))?;

    let ext = candidate
        .extension()
        .and_then(|v| v.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        return dustbunny_core::duplicates::thumbnail_data_url(&candidate, size_px).ok();
    }
    extract_windows_pe_icon(&candidate, icon_index, size_px)
}

#[cfg(windows)]
fn find_windows_exe_in_dir(install_path: &Path) -> Option<std::path::PathBuf> {
    if install_path.is_file() {
        return Some(install_path.to_path_buf());
    }
    let entries = std::fs::read_dir(install_path).ok()?;
    let mut best: Option<std::path::PathBuf> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !name.contains("unins") && !name.contains("update") {
                return Some(path);
            }
            if best.is_none() {
                best = Some(path);
            }
        }
    }
    best
}

#[cfg(windows)]
fn extract_windows_pe_icon(path: &Path, icon_index: i32, size_px: u32) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW,
    };
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target = size_px.clamp(16, 256) as i32;
    let mut hicon: HICON = std::ptr::null_mut();
    let mut icon_id = 0u32;
    let extracted = unsafe {
        PrivateExtractIconsW(
            wide.as_ptr(),
            icon_index,
            target,
            target,
            &raw mut hicon,
            &raw mut icon_id,
            1,
            0,
        )
    };
    if extracted == 0 || hicon.is_null() {
        let mut large: HICON = std::ptr::null_mut();
        let count = unsafe {
            ExtractIconExW(
                wide.as_ptr(),
                icon_index,
                &raw mut large,
                std::ptr::null_mut(),
                1,
            )
        };
        if count == 0 || large.is_null() {
            return None;
        }
        hicon = large;
    }

    struct IconGuard(HICON);
    impl Drop for IconGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DestroyIcon(self.0);
                }
            }
        }
    }
    let _icon_guard = IconGuard(hicon);

    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(hicon, &raw mut info) } == 0 {
        return None;
    }
    struct BitmapGuard(windows_sys::Win32::Graphics::Gdi::HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0.cast());
                }
            }
        }
    }
    let _color_guard = BitmapGuard(info.hbmColor);
    let _mask_guard = BitmapGuard(info.hbmMask);

    let hbm = if !info.hbmColor.is_null() {
        info.hbmColor
    } else {
        info.hbmMask
    };
    if hbm.is_null() {
        return None;
    }

    let mut bmp: BITMAP = unsafe { std::mem::zeroed() };
    if unsafe {
        GetObjectW(
            hbm.cast(),
            std::mem::size_of::<BITMAP>() as i32,
            (&raw mut bmp).cast(),
        )
    } == 0
    {
        return None;
    }
    let width = u32::try_from(bmp.bmWidth).ok()?;
    let height = u32::try_from(bmp.bmHeight.abs()).ok()?;
    if width == 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }

    let hdc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if hdc.is_null() {
        return None;
    }
    struct DcGuard(windows_sys::Win32::Graphics::Gdi::HDC);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
    let _dc_guard = DcGuard(hdc);

    let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = width as i32;
    bmi.bmiHeader.biHeight = -(height as i32);
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
    let rows = unsafe {
        GetDIBits(
            hdc,
            hbm,
            0,
            height,
            bgra.as_mut_ptr().cast(),
            &raw mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if rows == 0 {
        return None;
    }

    let pixels = bgra.as_chunks::<4>().0;
    let any_alpha = pixels.iter().any(|px| px[3] != 0);
    let mut rgba = Vec::with_capacity(bgra.len());
    for px in pixels {
        rgba.push(px[2]);
        rgba.push(px[1]);
        rgba.push(px[0]);
        rgba.push(if any_alpha { px[3] } else { 255 });
    }
    dustbunny_core::duplicates::rgba_to_png_data_url(width, height, rgba, size_px).ok()
}

#[cfg(not(any(target_os = "macos", windows)))]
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

#[cfg(not(any(target_os = "macos", windows)))]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_display_icon_hints() {
        assert_eq!(
            parse_windows_icon_hint(r#""C:\Program Files\Acme Editor\acme.exe",0"#),
            Some((r"C:\Program Files\Acme Editor\acme.exe".to_owned(), 0))
        );
        assert_eq!(
            parse_windows_icon_hint(r"C:\Program Files\Acme\shell.dll,-105"),
            Some((r"C:\Program Files\Acme\shell.dll".to_owned(), -105))
        );
        assert_eq!(
            parse_windows_icon_hint(r#""C:\App\icon.ico""#),
            Some((r"C:\App\icon.ico".to_owned(), 0))
        );
        assert_eq!(parse_windows_icon_hint("   "), None);
    }

    #[cfg(target_os = "macos")]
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
