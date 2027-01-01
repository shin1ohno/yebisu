//! What goes between yebisu and the system: addresses and notifications handed
//! over, the pasteboard, a screenshot, and the time of day.
use super::{State, parts::Words, state, with};
use crate::handoff::Payload;
use std::time::{SystemTime, UNIX_EPOCH};
use yebisu_check::event::{By, Event, Found, Opening};

/// The wall clock, in milliseconds since 1970.
pub(super) fn utc() -> Option<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// yebisu handed the address `url`, which it found on `host`, to the system.
/// iPadOS's answer is not known: GPUI returns nothing, and herdr-uikit only
/// traces a refusal, which becomes the fact `open_refused` (`trace`).
pub(crate) fn opened(host: &str, url: &str) {
    with(|state| {
        let address = state.words(Words::Of(host.to_owned(), url.to_owned()));
        state.emit(Event::Opened {
            to: Opening::Browser,
            address,
            accepted: None,
        });
    });
}

/// iPadOS took the request to show a notification, or not. Whether it showed it
/// only the owner knows.
pub(crate) fn notified(accepted: bool) {
    with(|state| {
        state.emit(Event::Opened {
            to: Opening::Notification,
            address: None,
            accepted: Some(accepted),
        });
    });
}

impl State {
    fn pasteboard_read(&mut self, by: &str, found: Option<(&'static str, usize, bool)>) {
        let change = state::pasteboard_count();
        // What the session put there is its own until somebody copies again.
        let untouched = self.put.is_some() && self.put == change;
        let got = found.map(|(kind, size, shown)| Found {
            kind: kind.to_owned(),
            size: u64::try_from(size).unwrap_or(u64::MAX),
            own: shown || untouched,
        });
        self.emit(Event::PasteboardRead {
            by: by.to_owned(),
            got,
        });
    }
}

/// `by` read the pasteboard's content for a field of yebisu's own.
pub(crate) fn pasted_text(by: &str, text: Option<&str>) {
    with(|state| {
        let found = text.map(|text| {
            let shown = state.shown.iter().any(|shown| shown == text);
            ("text", text.len(), shown)
        });
        state.pasteboard_read(by, found);
    });
}

/// The same for the terminal, which takes images too.
pub(crate) fn pasted(image_only: bool, payload: Option<&Payload>) {
    let by = if image_only { "paste_image" } else { "paste" };
    match payload {
        Some(Payload::Text(text)) => pasted_text(by, Some(text)),
        Some(Payload::Image(bytes)) => {
            with(|state| state.pasteboard_read(by, Some(("image", bytes.len(), false))));
        }
        None => pasted_text(by, None),
    }
}

/// The session itself put something on the pasteboard just now.
pub(crate) fn put_on_the_pasteboard() {
    #[cfg(test)]
    super::rig::wrote_pasteboard();
    with(|state| state.put = state::pasteboard_count());
}

/// iPadOS says that the owner took a screenshot.
pub(crate) fn screenshot() {
    with(|state| {
        let parts = state.parts.visible();
        state.emit(Event::Picture {
            by: By::System,
            file: None,
            parts,
        });
    });
}

/// Types of the pasteboard as the record names them. An app's own type would
/// say which app the owner copied from.
#[cfg(any(test, target_os = "ios"))]
pub(super) fn public_types(types: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut named: Vec<String> = types
        .into_iter()
        .map(|name| {
            if name.starts_with("public.") {
                name
            } else {
                "other".to_owned()
            }
        })
        .collect();
    named.sort();
    named.dedup();
    named
}

/// Listens for iPadOS's notice of a screenshot, once for the process.
#[cfg(target_os = "ios")]
pub(super) fn listen() {
    uikit::listen();
}
#[cfg(not(target_os = "ios"))]
pub(super) const fn listen() {}

#[cfg(target_os = "ios")]
mod uikit {
    #![allow(
        unsafe_code,
        reason = "observes one public UIKit notification on the main thread"
    )]
    use objc2::{AnyThread, define_class, msg_send, rc::Retained, runtime::NSObject, sel};
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
    use std::cell::OnceCell;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and the class has
        // no state and no Drop.
        #[unsafe(super(NSObject))]
        #[name = "YebisuCheckScreenshots"]
        struct Listener;

        impl Listener {
            #[unsafe(method(taken:))]
            fn taken(&self, _: &NSNotification) {
                super::screenshot();
            }
        }

        unsafe impl NSObjectProtocol for Listener {}
    );

    impl Listener {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: `init` of NSObject.
            unsafe { msg_send![super(this), init] }
        }
    }

    thread_local! {
        /// Kept for good: the centre does not retain its observers.
        static LISTENER: OnceCell<Retained<Listener>> = const { OnceCell::new() };
    }

    pub(super) fn listen() {
        LISTENER.with(|listener| {
            listener.get_or_init(|| {
                let listener = Listener::new();
                // SAFETY: the selector is the method above with its one
                // argument; UIKit posts the notification on the main thread,
                // and the observer lives as long as that thread.
                unsafe {
                    NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                        &listener,
                        sel!(taken:),
                        Some(objc2_ui_kit::UIApplicationUserDidTakeScreenshotNotification),
                        None,
                    );
                }
                listener
            });
        });
    }
}
