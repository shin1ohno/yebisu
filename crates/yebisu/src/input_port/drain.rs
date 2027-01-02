//! Telling UIKit that the text changed. On an iPad that also delivers the text
//! UIKit still has: it comes from UIKit's own keyboard task queue, 13 ms after
//! a press as a rule and up to 440 ms, so no number of turns of the main queue
//! is a wait for it (F1 to F3 and F7 of docs/uikit-facts.md).
//!
//! herdr-uikit tells the delegate only of a change it sees in a frame
//! (`window/frame.rs`, `text_state::changed`), and ignores
//! `notify_text_input_changed`, so the app reaches the view itself.
#![cfg_attr(
    target_os = "ios",
    allow(
        unsafe_code,
        reason = "messages UIKit's text view and its input delegate through Objective-C"
    )
)]
use gpui::AsyncWindowContext;

/// Tells the input delegate of the window's text view that the text will change
/// and did. UIKit then forgets a composition it has, without a word (F9), so
/// this is for `Core::drains` and `Core::tells` alone. The two messages go together: half a pair
/// leaves UIKit's composition alive for good (F46). UIKit's callbacks enter the
/// app before this returns, so nothing of it may be borrowed: call this from a
/// task of the main thread, outside every `update`. Does nothing without a
/// text view that is first responder or without a delegate.
pub(super) fn tell_changed(cx: &mut AsyncWindowContext) {
    #[cfg(all(target_os = "ios", not(test)))]
    if let Ok(Some(view)) = cx.update(|window, _| uikit::text_view(window)) {
        uikit::tell(&view);
    }
    #[cfg(test)]
    test::deliver(cx);
    #[cfg(not(any(target_os = "ios", test)))]
    let _ = cx;
}

#[cfg(all(target_os = "ios", not(test)))]
mod uikit {
    use objc2::{MainThreadMarker, Message as _, msg_send, rc::Retained, runtime::AnyObject, sel};
    use objc2_foundation::NSArray;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// The text view is a child of GPUI's view; nothing it needs is deeper.
    const DEPTH: u8 = 2;

    /// The view of `window` that is first responder, kept alive by the caller.
    pub(super) fn text_view(window: &gpui::Window) -> Option<Retained<AnyObject>> {
        MainThreadMarker::new()?;
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::UiKit(handle) = handle.as_raw() else {
            return None;
        };
        // SAFETY: herdr-uikit's handle holds its live UIView, not null by
        // type, and `window` keeps that view for this call; it is retained
        // before the call ends. On the main thread, as checked above.
        let view = unsafe { handle.ui_view.cast::<AnyObject>().as_ref() };
        first_responder(view, DEPTH)
    }

    fn first_responder(view: &AnyObject, depth: u8) -> Option<Retained<AnyObject>> {
        // SAFETY: `view` is a UIView on the main thread; both messages are
        // UIView's own, take nothing and return what their types say.
        let (first, subviews): (bool, Retained<NSArray<AnyObject>>) =
            unsafe { (msg_send![view, isFirstResponder], msg_send![view, subviews]) };
        if first {
            return Some(view.retain());
        }
        let depth = depth.checked_sub(1)?;
        (0..subviews.count())
            .find_map(|index| first_responder(&subviews.objectAtIndex(index), depth))
    }

    pub(super) fn tell(view: &AnyObject) {
        // SAFETY: `respondsToSelector:` is NSObject's. The getter is sent only
        // to an object that has it, and `UITextInput` declares it nullable.
        let delegate: Option<Retained<AnyObject>> = unsafe {
            let has: bool = msg_send![view, respondsToSelector: sel!(inputDelegate)];
            if has {
                msg_send![view, inputDelegate]
            } else {
                None
            }
        };
        let Some(delegate) = delegate else {
            return;
        };
        // SAFETY: both messages are `UITextInputDelegate`'s and take the text
        // input that the change is about. The delegate and the view are
        // retained, so a callback that closes the window leaves them alive.
        unsafe {
            let () = msg_send![&*delegate, textWillChange: view];
            let () = msg_send![&*delegate, textDidChange: view];
        }
    }
}

/// Host tests stand in for UIKit's queue.
#[cfg(test)]
pub(super) mod test {
    use gpui::{App, AsyncWindowContext, Window};
    use std::{cell::RefCell, collections::VecDeque};

    type Text = Box<dyn FnOnce(&mut Window, &mut App)>;

    type Reads = Box<dyn FnMut(&mut Window, &mut App)>;

    thread_local! {
        static HELD: RefCell<VecDeque<Text>> = const { RefCell::new(VecDeque::new()) };
        static READS: RefCell<Option<Reads>> = const { RefCell::new(None) };
    }

    /// UIKit reads the text anew each time it was told and has delivered.
    pub(in crate::input_port) fn reads(reads: impl FnMut(&mut Window, &mut App) + 'static) {
        READS.set(Some(Box::new(reads)));
    }

    /// Holds the callback back until the app asks for what is pending.
    pub(in crate::input_port) fn hold(text: impl FnOnce(&mut Window, &mut App) + 'static) {
        HELD.with_borrow_mut(|held| held.push_back(Box::new(text)));
    }

    pub(super) fn deliver(cx: &mut AsyncWindowContext) {
        while let Some(text) = HELD.with_borrow_mut(VecDeque::pop_front) {
            if cx.update(text).is_err() {
                return;
            }
        }
        if let Some(mut reads) = READS.take()
            && cx.update(&mut reads).is_ok()
        {
            READS.set(Some(reads));
        }
    }
}
