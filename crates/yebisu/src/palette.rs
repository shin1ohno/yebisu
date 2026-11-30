mod controller;
mod field;
mod field_input;
mod field_view;
mod model;
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
pub(crate) mod qa;
mod retirement;
mod view;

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

pub(crate) struct PaletteSession {
    pub entry: Entry,
    pub field: Entity<field::Field>,
    pub focus: FocusHandle,
    pub owner: Owner,
    pub live: Arc<AtomicBool>,
    pub selected: Option<model::Selection>,
    pub scroll: ScrollHandle,
    pub notice: Option<String>,
    pub retirement_prepared: bool,
    pub retirement_frame: Option<u64>,
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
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
    pub session: Option<PaletteSession>,
    pub retiring: Option<PaletteSession>,
    pub frames: u64,
    pub last_close: Option<&'static str>,
    pub last_activation: Option<&'static str>,
    pub activations: u64,
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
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
