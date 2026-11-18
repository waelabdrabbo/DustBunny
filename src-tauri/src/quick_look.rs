//! Quick Look peeks through the app's own `QLPreviewPanel`, so the panel carries
//! DustBunny's icon and title instead of the `qlmanage` tool's debug chrome.

use dustbunny_core::{Error, Result};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, class, define_class, msg_send};
use objc2_foundation::{NSString, NSURL};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
use tauri::AppHandle;

#[link(name = "QuickLookUI", kind = "framework")]
unsafe extern "C" {}

thread_local! {
    // `dataSource` is an unretained property, so the source object has to outlive
    // the panel, and both only ever belong to the main thread.
    static SOURCE: RefCell<Option<Retained<PreviewSource>>> = const { RefCell::new(None) };
}

struct PreviewItems {
    urls: Vec<Retained<NSURL>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DustBunnyPreviewItems"]
    #[ivars = PreviewItems]
    struct PreviewSource;

    unsafe impl NSObjectProtocol for PreviewSource {}

    impl PreviewSource {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: &AnyObject) -> isize {
            self.ivars().urls.len() as isize
        }

        #[unsafe(method(previewPanel:previewItemAtIndex:))]
        fn item_at(&self, _panel: &AnyObject, index: isize) -> *mut AnyObject {
            let url = usize::try_from(index)
                .ok()
                .and_then(|index| self.ivars().urls.get(index));
            match url {
                Some(url) => std::ptr::from_ref(&**url).cast_mut().cast(),
                None => std::ptr::null_mut(),
            }
        }
    }
);

impl PreviewSource {
    fn new(urls: Vec<Retained<NSURL>>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(PreviewItems { urls });
        unsafe { msg_send![super(this), init] }
    }
}

/// Show `paths` in the shared panel, starting at `index`. The panel is the
/// system one, so the arrow keys walk the items and escape closes it.
pub fn present(app: &AppHandle, paths: &[PathBuf], index: usize) -> Result<()> {
    let Some(last) = paths.len().checked_sub(1) else {
        return Err(Error::internal("nothing to preview"));
    };
    let index = index.min(last);
    for path in paths {
        if !path.exists() {
            return Err(Error::NotFound(path.display().to_string()));
        }
    }
    let paths = paths.to_vec();
    let fallback = paths[index].clone();
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(show(&paths, index, &fallback));
    })
    .map_err(|err| Error::internal(format!("cannot reach the main thread: {err}")))?;
    rx.recv_timeout(Duration::from_secs(2))
        .map_err(|_| Error::internal("quick look did not start"))?
}

fn show(paths: &[PathBuf], index: usize, fallback: &Path) -> Result<()> {
    let Some(_main) = MainThreadMarker::new() else {
        return crate::open::quick_look(fallback);
    };
    let panel: *mut AnyObject = unsafe { msg_send![class!(QLPreviewPanel), sharedPreviewPanel] };
    if panel.is_null() {
        return crate::open::quick_look(fallback);
    }
    let source = PreviewSource::new(paths.iter().map(|path| url(path)).collect());
    unsafe {
        let _: () = msg_send![panel, setDataSource: &*source];
        let _: () = msg_send![panel, reloadData];
        let _: () = msg_send![panel, setCurrentPreviewItemIndex: index as isize];
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
        }
        let _: () = msg_send![panel, makeKeyAndOrderFront: None::<&AnyObject>];
    }
    SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
    Ok(())
}

fn url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}
