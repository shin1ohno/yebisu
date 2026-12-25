//! Which document space the iPad draws once the drawn one is gone (#467).
//!
//! The person stays on the machine they worked on: the space used last
//! there, then its neighbour in the document. Only a machine with nothing
//! left gives way to the space used last anywhere.
use super::{
    herdr_doc::{SpaceView, View},
    other_machine,
};

/// Spaces remembered in order of use; older ones are forgotten.
const USED: usize = 32;

/// The machine of a space's terminals: `Some("box")` for one this core
/// added, `None` for this core's own.
type Machine = Option<String>;

struct Seen {
    id: String,
    /// `None` while no read showed a terminal in it.
    machine: Option<Machine>,
}

#[derive(Default)]
pub(super) struct Recent {
    /// The spaces of the last readable document, in its order.
    order: Vec<Seen>,
    /// What was drawn, the latest first; `None` is the iPad-only tabs.
    used: Vec<Option<String>>,
}

impl Recent {
    /// `space` is drawn now, or the iPad-only tabs, if there are any
    /// (`local`): without them nothing was in use.
    pub(super) fn drawn(&mut self, space: Option<&String>, local: bool) {
        if space.is_none() && !local {
            return;
        }
        self.used.retain(|used| used.as_ref() != space);
        self.used.insert(0, space.cloned());
        self.used.truncate(USED);
    }

    /// The document as it is now. A space whose last terminal just ended
    /// keeps the machine it was on.
    pub(super) fn see(&mut self, view: &View) {
        self.order = view
            .spaces
            .iter()
            .map(|space| Seen {
                id: space.id.clone(),
                machine: machine(space).or_else(|| self.machine(&space.id).cloned()),
            })
            .collect();
    }

    /// What to draw after `gone` left the document `view`: a space, or the
    /// iPad-only tabs (`Some(None)`) while there are any (`local`). No
    /// `gone` means that no space was drawn. `None` when nothing is known of
    /// what was. Call it before `see(view)`.
    pub(super) fn after(
        &self,
        gone: Option<&str>,
        view: &View,
        local: bool,
    ) -> Option<Option<String>> {
        let (home, before, after) = match gone {
            Some(gone) => {
                let index = self.order.iter().position(|seen| seen.id == gone)?;
                let (before, after) = (&self.order[..index], &self.order[index + 1..]);
                (self.order[index].machine.as_ref(), before, after)
            }
            None if local => return None,
            // The last iPad-only tab closed: it ran on this core.
            None if self.used.first() == Some(&None) => (Some(&None), &[][..], &self.order[..]),
            None => return None,
        };
        let here = |id: &str| {
            let space = view.spaces.iter().find(|space| space.id == id);
            space.is_some_and(|space| {
                let now = machine(space);
                home.is_some() && now.as_ref().or(self.machine(id)) == home
            })
        };
        let exists = |id: &str| !id.is_empty() && view.spaces.iter().any(|space| space.id == id);
        // The iPad-only tabs run on this core.
        let local_here = local && home == Some(&None);
        let used_here = self.used.iter().find(|used| match used {
            Some(id) => exists(id) && here(id),
            None => local_here,
        });
        if let Some(used) = used_here {
            return Some(used.clone());
        }
        let neighbour = after
            .iter()
            .chain(before.iter().rev())
            .find(|seen| exists(&seen.id) && here(&seen.id));
        if let Some(seen) = neighbour {
            return Some(Some(seen.id.clone()));
        }
        if local_here {
            return Some(None);
        }
        self.used
            .iter()
            .find(|used| used.as_ref().map_or(local, |id| exists(id)))
            .cloned()
    }

    fn machine(&self, id: &str) -> Option<&Machine> {
        self.order
            .iter()
            .find(|seen| seen.id == id)?
            .machine
            .as_ref()
    }
}

fn machine(space: &SpaceView) -> Option<Machine> {
    let address = space.tabs.iter().flat_map(|tab| &tab.terminals).next()?;
    Some(other_machine(address).map(|(machine, _)| machine.to_owned()))
}
