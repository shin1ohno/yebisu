//! The terminal a frame shows, for everything bound to that frame: a
//! selection, a link card, a wheel step. Where a key goes is another
//! question (`input_target::Target`), and where it is decided another place
//! (`input_port`).
use crate::{live::Live, terminal::InputTarget, terminal_view::TerminalView};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Destination {
    pub generation: u64,
    pub epoch: u64,
    pub boot: String,
    pub target: InputTarget,
}

pub(crate) fn destination(live: &Live, generation: u64) -> Option<Destination> {
    if !live.connected || live.version_mismatch.get().is_some() {
        return None;
    }
    let snapshot = live.snapshot.as_ref()?;
    let surface = live.surface.as_ref()?;
    if !crate::live::coherent(snapshot, surface) {
        return None;
    }
    let target = match &surface.popup {
        Some(popup) => InputTarget::Popup(popup.terminal_id.clone()),
        None => InputTarget::Pane(snapshot.focused_pane_id.clone()?),
    };
    Some(Destination {
        generation,
        epoch: live.input_epoch,
        boot: snapshot.boot_id.clone(),
        target,
    })
}

/// How the person wants keys to mean, in every terminal view alike.
#[derive(Default)]
pub(crate) struct InputOptions {
    pub option_alt: bool,
    pub command_control: bool,
    pub caret_anchor: bool,
}

#[derive(Default)]
pub(crate) struct TerminalInput {
    pub options: InputOptions,
}

impl TerminalView {
    /// The terminal drawn now, if its connection has one.
    pub(crate) fn destination(&self) -> Option<Destination> {
        destination(&self.live, self.link.generation)
    }

    /// Whether what is drawn has the size the host was last asked for.
    pub(crate) fn at_size(&self) -> bool {
        self.destination().is_some()
            && self.size.is_none_or(|size| {
                self.live.surface.as_ref().is_some_and(|surface| {
                    surface.frame.width == size.surface_size.cols
                        && surface.frame.height == size.surface_size.rows
                })
            })
    }
}

#[cfg(test)]
#[path = "terminal_input_tests.rs"]
mod tests;
