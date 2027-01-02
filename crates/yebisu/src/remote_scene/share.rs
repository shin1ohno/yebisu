//! Hands a file of the host to the system's share sheet: another app shows it,
//! or it is kept in Files. yebisu runs nothing of it.
use std::{
    io,
    path::{Path, PathBuf},
};

/// The files that were handed on last, in the app's own temporary folder.
const FOLDER: &str = "from-the-host";

pub(super) fn folder() -> PathBuf {
    let folder = std::env::temp_dir().join(FOLDER);
    // Tests run side by side.
    #[cfg(test)]
    let folder = folder.join(format!("{:?}", std::thread::current().id()));
    folder
}

/// Writes the file for the system, and removes the ones before it. Not on the UI
/// thread. `name` is one name that the person has seen (`files::file_name`).
pub(super) fn write(name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    clear();
    let folder = folder();
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(name);
    if path.parent() != Some(folder.as_path()) {
        return Err(io::Error::other("no name of a file"));
    }
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// What is left of it goes.
pub(super) fn clear() {
    // There may be none.
    let _gone = std::fs::remove_dir_all(folder());
}

/// Shows the share sheet. False when there is no window for it.
#[cfg(target_os = "ios")]
#[allow(
    unsafe_code,
    reason = "UIKit's share sheet has no safe binding here; main thread only"
)]
pub(super) fn offer(path: &Path, window: &gpui::Window) -> bool {
    use super::native::{Rect, view_of};
    use objc2::{
        class, msg_send,
        rc::{Allocated, Retained},
        runtime::AnyObject,
    };
    use objc2_foundation::{NSArray, NSString};
    let Some(view) = view_of(window) else {
        return false;
    };
    let path = NSString::from_str(&path.to_string_lossy());
    // SAFETY: GPUI calls this on the main thread, which owns UIKit. The view is the
    // live one of this window, and every selector is public API of UIKit.
    unsafe {
        let view = &*view.as_ptr().cast::<AnyObject>();
        let shown_in: Option<Retained<AnyObject>> = msg_send![view, window];
        let Some(shown_in) = shown_in else {
            return false;
        };
        let root: Option<Retained<AnyObject>> = msg_send![&*shown_in, rootViewController];
        let Some(root) = root else {
            return false;
        };
        let busy: Option<Retained<AnyObject>> = msg_send![&*root, presentedViewController];
        if busy.is_some() {
            return false;
        }
        let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*path];
        let items = NSArray::from_retained_slice(&[url]);
        let sheet: Allocated<AnyObject> = msg_send![class!(UIActivityViewController), alloc];
        let none: Option<&NSArray<AnyObject>> = None;
        let sheet: Retained<AnyObject> =
            msg_send![sheet, initWithActivityItems: &*items, applicationActivities: none];
        // On an iPad it is a popover, which has to come from somewhere.
        let popover: Option<Retained<AnyObject>> =
            msg_send![&*sheet, popoverPresentationController];
        if let Some(popover) = popover {
            let bounds: Rect = msg_send![view, bounds];
            let _: () = msg_send![&*popover, setSourceView: view];
            let _: () = msg_send![&*popover, setSourceRect: bounds.top_middle()];
        }
        let nothing: Option<&block2::DynBlock<dyn Fn()>> = None;
        let _: () =
            msg_send![&*root, presentViewController: &*sheet, animated: true, completion: nothing];
    }
    true
}

/// There is no share sheet; tests look at what was written.
#[cfg(not(target_os = "ios"))]
pub(super) const fn offer(_: &Path, _: &gpui::Window) -> bool {
    true
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;
