mod controller;
mod field;
mod field_input;
mod field_view;
mod model;
#[cfg(any(
    all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
    test
))]
pub(crate) mod qa;
mod retirement;
mod view;
pub(crate) use view::drawn_text;

use gpui::{Entity, FocusHandle, ScrollHandle, Subscription};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    pub host: String,
    pub generation: u64,
    pub boot: Option<String>,
    pub selection: u64,
    pub destination: Option<crate::terminal_input::Destination>,
}

impl Owner {
    /// Whether a palette retired under `self` may be reopened under `current`:
    /// the same owner, or the same host, link, boot and selection whose
    /// destination went away with the connection. A peer that drops while the
    /// palette is open closes it with a destination the offline owner can
    /// never have, which left every offline reopen refused until reconnect.
    pub(crate) fn admits_reopen(&self, current: &Owner) -> bool {
        self == current
            || current.destination.is_none()
                && self.host == current.host
                && self.generation == current.generation
                && self.boot == current.boot
                && self.selection == current.selection
    }
}

pub(crate) struct PaletteSession {
    pub identity: u64,
    pub entry: Entry,
    pub field: Entity<field::Field>,
    pub focus: FocusHandle,
    pub owner: Owner,
    pub live: Arc<AtomicBool>,
    pub native_ready: Arc<AtomicBool>,
    #[cfg(target_os = "ios")]
    pub retired_origin: Option<herdr_uikit::NativeInputOrigin>,
    pub selected: Option<model::Selection>,
    pub scroll: ScrollHandle,
    pub notice: Option<String>,
    pub retirement_prepared: bool,
    pub retirement_frame: Option<u64>,
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    pub qa: qa::PaintRef,
    pub _subscription: Subscription,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Entry {
    Menu,
    Keyboard,
    Prefix,
    Overflow,
    Status,
    Test,
}

#[derive(Default)]
pub(crate) struct PaletteState {
    pub identity: u64,
    pub session: Option<PaletteSession>,
    pub retiring: Option<PaletteSession>,
    pub frames: u64,
    pub last_close: Option<&'static str>,
    pub last_activation: Option<&'static str>,
    pub activations: u64,
    /// The times a row that cannot run was chosen.
    pub refusals: u64,
    /// Tests give the row of this command this reason: one that the host
    /// could send and no reason of today is as long as.
    #[cfg(test)]
    pub long_reason: Option<(&'static str, String)>,
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    pub next_session: u64,
}

impl PaletteState {
    pub(crate) fn is_open(&self) -> bool {
        self.session.is_some()
    }

    pub(crate) fn retire(&mut self) {
        if let Some(session) = self.session.take() {
            session.live.store(false, Ordering::Release);
            self.retiring = Some(session);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
