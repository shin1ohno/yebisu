//! Takes a terminal's size back for the device in use. Another client of the
//! same core (the desktop app, a phone) that sizes a terminal leaves it so;
//! an iPad whose link lived on asked for its size long ago and would draw
//! lines cut for the other screen. When its window comes to the front, and
//! when something is typed or scrolled here, the sizes the core lists are
//! compared with the ones asked for, and only a terminal that differs is
//! sized again. A visible window nobody touches changes nothing, so two
//! devices side by side do not take the size from each other in turns.
//!
//! A tab this iPad only watches has the computer's size and keeps it. One it
//! took from the computer is left to `keep::follow` on a return: whoever
//! sized it meanwhile has it. Typing takes either (`keep::input`).
use super::Active;
use crate::core::{
    keep::{self, Room},
    status::StatusMailbox,
    store::{Saved, Workspace},
};
use sheprd_client::protocol::ClientPaneInputEvent;
use sheprd_core_client::CoreBackend;
use std::collections::BTreeMap;

/// Columns and rows.
type Cells = (u16, u16);

pub(super) struct Reclaim {
    listed: StatusMailbox,
    /// The window came to the front after this list; the next one decides.
    returned: Option<u64>,
    /// The last list looked at.
    seen: u64,
    /// The last list compared, or one that may be older than our own size.
    settled: u64,
    /// Sizes taken back that the core still lists: not asked for again
    /// until it has listed ours.
    contested: BTreeMap<String, Cells>,
}

impl Reclaim {
    pub(super) fn new(listed: StatusMailbox) -> Self {
        Self {
            listed,
            returned: None,
            seen: 0,
            settled: 0,
            contested: BTreeMap::new(),
        }
    }

    /// The panes were sized now. A list already asked for may not know.
    pub(super) fn sized(&mut self) {
        self.settled = self.listed.sizes().0 + 1;
    }

    /// Every pass: looks at each new list, and takes sizes back with the
    /// first one after the return.
    pub(super) fn poll(
        &mut self,
        active: &mut Active,
        (workspace, saved): (&Workspace, &Saved),
        room: Room,
    ) -> crate::Result<()> {
        let lists = self.listed.sizes().0;
        if self.listed.take_in_front() {
            // The window is in front again: the next list tells.
            self.returned = Some(lists);
            self.contested.clear();
        }
        if lists == self.seen {
            return Ok(());
        }
        self.seen = lists;
        // Not a list that was on its way when the panes were sized here.
        let after = self.settled;
        let returned = self.returned.take_if(|at| lists > (*at).max(after));
        let returned = returned.is_some();
        let take = returned && !workspace.took_size();
        self.compare(active, saved, room, take)
    }

    /// Gives pane `index` `event`: this device is the one in use, so the
    /// sizes come first. True when the tab was attached anew.
    pub(super) fn input(
        &mut self,
        backend: &CoreBackend,
        workspace: &mut Workspace,
        active: &mut Active,
        target: (usize, &ClientPaneInputEvent),
        room: Room,
    ) -> crate::Result<bool> {
        let lists = self.listed.sizes().0;
        if lists > self.settled
            && let Some(saved) = super::active_layout(workspace)
        {
            self.settled = lists;
            self.compare(active, saved, room, true)?;
        }
        keep::input(backend, workspace, active, target, room)
    }

    /// Forgets the sizes the core gave back; with `take`, asks for those it
    /// lists otherwise.
    fn compare(
        &mut self,
        active: &mut Active,
        saved: &Saved,
        (size, column): Room,
        take: bool,
    ) -> crate::Result<()> {
        let (_, facts) = self.listed.sizes();
        let sized = active.size_panes(saved, size, column, |address, ours| {
            let ours = (ours.cols(), ours.rows());
            // A host that lists no sizes says 0.
            let listed = facts
                .get(address)
                .map(|fact| (fact.cols, fact.rows))
                .filter(|listed| *listed != (0, 0));
            match listed {
                Some(listed) if listed != ours => {
                    take && self.contested.insert(address.to_owned(), listed) != Some(listed)
                }
                Some(_) => {
                    self.contested.remove(address);
                    false
                }
                None => false,
            }
        })?;
        if sized {
            active.sizes_taken_back();
        }
        Ok(())
    }
}

impl crate::core::Session {
    /// The window that shows this session came to the front.
    pub(crate) fn note_in_front(&self) {
        self.statuses.note_in_front();
    }
}

#[cfg(test)]
#[path = "reclaim_tests.rs"]
mod tests;
