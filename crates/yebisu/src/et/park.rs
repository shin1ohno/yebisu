//! E3: a Herdr 2 link carried by ET outlives a Background. Where
//! `suspend.rs` gives a view's link up, a view whose core runs on a live ET
//! session keeps it instead: its core, Live, inbox and input destination
//! stay, and the session's resend buffer and catchup carry it through the
//! suspension (docs/et-transport.md, C-ET). The return asks each parked
//! link with the session's own check (`liveness.rs`, `Carried::check`):
//! one that answers goes on as it was, with no dial; one that does not, or
//! whose session was revoked meanwhile, is abandoned (its session killed)
//! and dialed again over SSH, through the same path as a held link that did
//! not answer, so its Live starts over with the new link's generation and
//! no boot or projection of the old one is drawn with the new one.
//!
//! While the app is suspended (`Reconnect::suspended`) no command reaches a
//! parked link, as for any link.
use super::registry;
use crate::{
    hosts::mutants::{Mutant, mutated},
    terminal_view::TerminalView,
};

/// Parks `view` instead of giving its link up, when its core runs on a live
/// ET session. Whether it did.
pub(crate) fn parks(view: &mut TerminalView) -> bool {
    if mutated(Mutant::EtCoreDropped) {
        return false;
    }
    // The return asks only what `liveness.rs`'s `ask` asks: a manual view
    // or a version mismatch gives its link up, as before ET.
    let asked = view.reconnect.automatic && view.live.version_mismatch.get().is_none();
    if !asked && !mutated(Mutant::EtParksUnasked) {
        return false;
    }
    let Some(core) = &view.core else {
        return false;
    };
    if core.finished() || registry::carried(view.link.generation).is_none() {
        return false;
    }
    view.reconnect.parked = true;
    crate::diagnostics::record("et_parked");
    true
}
