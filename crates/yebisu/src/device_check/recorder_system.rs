//! What goes between yebisu and the system: addresses and notifications handed
//! over, the pasteboard, a screenshot, and the time of day.
use super::{State, parts::Words, state, with};
use crate::{
    device_check::{guard, tap},
    handoff::Payload,
};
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
            // Kept back by the session: iPadOS never got it.
            accepted: guard::stays_here().then_some(false),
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

/// The session itself puts something on the pasteboard, which `write` does. The record
/// looks there right before and right after it: a later look would see one change and
/// not that iPadOS or another app had made one too.
pub(crate) fn puts_on_the_pasteboard(write: impl FnOnce()) {
    with(|state| state.look_at_the_pasteboard(tap::now()));
    write();
    #[cfg(test)]
    super::rig::wrote_pasteboard();
    with(|state| {
        state.put = state::pasteboard_count();
        state.look_at_the_pasteboard(tap::now());
    });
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

/// Listens for iPadOS's notices of a screenshot and of the lock, and looks for its
/// Wi-Fi, once for the process.
#[cfg(target_os = "ios")]
pub(super) fn listen() {
    uikit::listen();
    static LOOKS: std::sync::Once = std::sync::Once::new();
    LOOKS.call_once(|| {
        let started = std::thread::Builder::new()
            .name("yebisu-check-network".into())
            .spawn(network::watch);
        if let Err(error) = started {
            tracing::warn!(%error, "nobody looks for the network");
        }
    });
}
#[cfg(not(target_os = "ios"))]
pub(super) const fn listen() {}

/// The iPad was locked, or unlocked, as its protected files say it: some ten seconds
/// after the lock, and only with a passcode. Home sends the same phases and not this.
#[cfg(any(test, target_os = "ios"))]
pub(super) fn locked(locked: bool) {
    with(|state| {
        state.emit(Event::Screen {
            key: "system.locked".into(),
            value: locked.into(),
        });
    });
}

/// Whether the iPad's own Wi-Fi has an address, which no address is told of: a hand
/// that did not turn it off must not look like an app that noticed nothing.
#[cfg(any(test, target_os = "ios"))]
pub(super) mod network {
    use crate::device_check::tap;
    use std::sync::{Mutex, PoisonError};
    use yebisu_check::event::Event;

    /// The Wi-Fi of every iPad and iPhone.
    const WIFI: &str = "en0";
    static LAST: Mutex<Option<bool>> = Mutex::new(None);

    /// A new tape wants to know it again.
    pub(in super::super) fn afresh() {
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// `up` are the interfaces with an address of their own.
    pub(in super::super) fn tell(mut up: impl Iterator<Item = String>) {
        if !tap::recording() {
            return;
        }
        let now = up.any(|name| name == WIFI);
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.replace(now) != Some(now) {
            tap::record(|| Event::Screen {
                key: "system.wifi".into(),
                value: now.into(),
            });
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn watch() {
        const OFTEN: std::time::Duration = std::time::Duration::from_millis(500);
        loop {
            if tap::recording() {
                tell(interfaces().into_iter());
            }
            std::thread::sleep(OFTEN);
        }
    }

    /// The names of the interfaces that have an IPv4 address and run.
    #[cfg(any(test, target_os = "ios"))]
    #[allow(
        unsafe_code,
        reason = "reads the list that getifaddrs allocates, and frees it"
    )]
    pub(in super::super) fn interfaces() -> Vec<String> {
        let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
        let mut names = Vec::new();
        // SAFETY: getifaddrs fills `first` or fails; every entry is valid until
        // freeifaddrs, its name is a C string, and an address may be null.
        unsafe {
            if libc::getifaddrs(&raw mut first) != 0 {
                return names;
            }
            let mut next = first;
            while let Some(entry) = next.as_ref() {
                let runs = entry.ifa_flags & (libc::IFF_RUNNING as u32) != 0;
                let family = entry.ifa_addr.as_ref().map(|address| address.sa_family);
                if runs && family.is_some_and(|family| i32::from(family) == libc::AF_INET) {
                    let name = std::ffi::CStr::from_ptr(entry.ifa_name);
                    names.push(name.to_string_lossy().into_owned());
                }
                next = entry.ifa_next;
            }
            libc::freeifaddrs(first);
        }
        names
    }
}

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
            #[unsafe(method(locked:))]
            fn locked(&self, _: &NSNotification) {
                super::locked(true);
            }
            #[unsafe(method(unlocked:))]
            fn unlocked(&self, _: &NSNotification) {
                super::locked(false);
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
                // SAFETY: each selector is a method above with its one argument;
                // UIKit posts the notifications on the main thread, and the
                // observer lives as long as that thread.
                unsafe {
                    for (selector, name) in [
                        (
                            sel!(taken:),
                            objc2_ui_kit::UIApplicationUserDidTakeScreenshotNotification,
                        ),
                        (
                            sel!(locked:),
                            objc2_ui_kit::UIApplicationProtectedDataWillBecomeUnavailable,
                        ),
                        (
                            sel!(unlocked:),
                            objc2_ui_kit::UIApplicationProtectedDataDidBecomeAvailable,
                        ),
                    ] {
                        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                            &listener,
                            selector,
                            Some(name),
                            None,
                        );
                    }
                }
                listener
            });
        });
    }
}
