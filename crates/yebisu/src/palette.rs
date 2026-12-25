mod controller;
mod model;
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
pub(crate) mod qa;
pub(crate) mod view;

use crate::input_target::Target;
use gpui::ScrollHandle;

/// The terminal under the palette, which its commands are for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    pub host: String,
    pub selection: u64,
    /// A switch the person asked for, not answered yet.
    pub asked: Option<u64>,
    pub target: Option<Target>,
}

impl Owner {
    /// Whether `now` is still the terminal the person saw. What answers the
    /// switch they were waiting for is.
    fn holds(&self, now: &Self) -> bool {
        let same = match (self.asked, now.asked) {
            (Some(_), None) => true,
            (was, asked) => was == asked && self.target == now.target,
        };
        same && self.host == now.host && self.selection == now.selection
    }
}

/// An open palette. Its query is text of the input core, not kept here.
pub(crate) struct PaletteSession {
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub entry: Entry,
    pub owner: Owner,
    /// Another terminal took the owner's place. The palette stays open, so
    /// that a query being typed does not go on in a shell, runs nothing more
    /// and says so until Return, Escape or a tap.
    pub ended: bool,
    pub selected: Option<model::Selection>,
    pub scroll: ScrollHandle,
    pub notice: Option<String>,
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub qa: qa::PaintRef,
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

    /// Another surface opens in its place.
    pub(crate) fn retire(&mut self) {
        self.session = None;
    }
}

#[cfg(test)]
pub(crate) mod tests;
