//! Whose size an open tab has.
//!
//! A tab of the `herdr-app` document is on the computer's screen too. Drawing
//! it here must not change it there, so its panes attach as observers and are
//! drawn at the size the computer gave them. This iPad takes the size with the
//! first key, or when the person asks for it (Fit to iPad). It gives it back
//! as soon as another screen sizes the tab again: that person is there now.
//!
//! A program that reads the mouse gets a tap and a wheel turn at the size it
//! has: that pane attaches as a viewer of exactly that size, and nothing else
//! changes. Tabs the computer does not show, and terminals this iPad started,
//! have its size from the start. A host can be set to fit every tab at once.
//! When another screen sizes one of those, this iPad reads what the program
//! draws since at the wrong size: it is attached anew, at this iPad's size, as
//! soon as the person is here again: with the app, its window or the host in
//! front, a key, a tap or a turn of the wheel. A visible window nobody touches
//! changes nothing, so two devices side by side do not take the size from each
//! other in turns, and a core that keeps the other one's size is asked once.
use super::{status::StatusMailbox, store::Workspace, worker::Active};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::{ClientMouseKind, ClientPaneInputEvent, Size, Terminal as _};
use sheprd_core_client::CoreBackend;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// How many started terminals are remembered.
const STARTED: usize = 256;
/// Lists in a row that must show another size before the tab is given back.
/// They count from the last size this iPad sent: one that was on its way then
/// is from before it.
const LOST: u8 = 2;
/// Lists after a return or a key that may still tell of a size given before it.
const BACK: u8 = LOST + 1;

/// Tabs open without the computer's terminals changing, unless a host is set
/// to fit them. Tests set the rule they are about; the others size every tab
/// at once, as before.
const DEFAULT: bool = !cfg!(test);

/// The rule of `host`: true keeps the computer's size. Its sessions read it
/// while they run, so a change applies to the tab on the screen.
pub(crate) fn rule(host: &str) -> Arc<AtomicBool> {
    static RULES: Mutex<BTreeMap<String, Arc<AtomicBool>>> = Mutex::new(BTreeMap::new());
    RULES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(host.to_owned())
        .or_insert_with(|| Arc::new(AtomicBool::new(DEFAULT)))
        .clone()
}

/// What a session knows of the sizes of its tabs.
#[derive(Default)]
pub(super) struct Keep {
    rule: Option<Arc<AtomicBool>>,
    /// The rule the drawn tab was attached with.
    applied: bool,
    /// Terminals this iPad started, the oldest first.
    started: Vec<String>,
    /// The tab that has this iPad's size, by its id.
    taken: Option<String>,
    /// The list read last, and how many in a row said another size.
    read: u64,
    lost: u8,
    /// The panes of the drawn tab, which is this iPad's, that another screen
    /// sized, with that size.
    elsewhere: BTreeMap<String, Size>,
    /// What `elsewhere` said when the sizes were asked back last: while the
    /// core keeps them, no key asks again.
    refused: BTreeMap<String, Size>,
    /// The lists since the person came back or typed that are still to come.
    back: u8,
    /// The size each terminal had when the session began: the first attach
    /// asks for it, so connecting changes none.
    listed: BTreeMap<String, Size>,
}

impl Keep {
    pub(super) fn new(host: &str, listed: &[sheprd_core_client::wire::Terminal]) -> Self {
        let rule = rule(host);
        Self {
            applied: rule.load(Ordering::Acquire),
            rule: Some(rule),
            listed: listed
                .iter()
                .filter_map(|terminal| {
                    let size = Size::new(terminal.cols, terminal.rows).ok()?;
                    // A viewer of one column cannot hold a wide character.
                    (size.cols() >= super::observer::LEAST)
                        .then(|| (terminal.address.clone(), size))
                })
                .collect(),
            ..Self::default()
        }
    }

    /// This iPad started `address`: no other screen gave it a size.
    pub(super) fn started(&mut self, address: &str) {
        if self.started.len() == STARTED {
            self.started.remove(0);
        }
        self.started.push(address.to_owned());
    }

    /// The size of `address` for the session's first attach.
    pub(super) fn listed(&self, address: &str) -> Option<Size> {
        self.listed.get(address).copied()
    }

    /// The first attach is done.
    pub(super) fn attached(&mut self) {
        self.listed.clear();
    }
}

impl Workspace {
    /// Whether the drawn tab is attached without taking its size. A tab left
    /// is given up: it is watched again when it comes back.
    pub(super) fn begin_attach(&mut self) -> bool {
        let Some(tab) = self.tabs.get(self.active) else {
            return false;
        };
        let keep = &mut self.keep;
        keep.elsewhere.clear();
        keep.back = 0;
        if keep.taken.as_ref().is_some_and(|taken| *taken != tab.id) {
            keep.taken = None;
        }
        self.watches(self.active)
    }

    /// Whether tab `index` has the computer's size, which nothing done here
    /// but its first key may change.
    pub(super) fn watches(&self, index: usize) -> bool {
        let (keep, Some(tab)) = (&self.keep, self.tabs.get(index)) else {
            return false;
        };
        let own = |id: &sheprd_backend::TerminalId| {
            keep.started.iter().any(|address| address == id.as_str())
        };
        keep.applied
            && self.doc_view.space.is_some()
            && keep.taken.as_ref() != Some(&tab.id)
            && !tab.layout.ids.iter().all(own)
    }
}

/// The iPad's room for the drawn tab.
pub(super) type Room = (Size, Option<ColumnMetrics>);

/// The person asks for it: gives the drawn tab this iPad's size, and draws one
/// that another screen sized anew, now or when the next lists tell of it. True
/// when it was attached anew.
pub(super) fn take(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    active: &mut Active,
    room: Room,
) -> crate::Result<bool> {
    workspace.keep.refused.clear();
    used(backend, workspace, active, room)
}

/// `take`, for what the person types or scrolls: a core that keeps the other
/// screen's size is not asked with every key.
fn used(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    active: &mut Active,
    room: Room,
) -> crate::Result<bool> {
    let keep = &mut workspace.keep;
    if active.watching() {
        keep.taken = workspace
            .tabs
            .get(workspace.active)
            .map(|tab| tab.id.clone());
        keep.lost = 0;
    } else if keep.elsewhere.is_empty() || keep.elsewhere == keep.refused {
        // The lists may tell of another size only now.
        keep.back = BACK;
        return Ok(false);
    } else {
        keep.refused = std::mem::take(&mut keep.elsewhere);
    }
    active.attach_again(backend, workspace, room)?;
    Ok(true)
}

/// Gives pane `index` of the drawn tab `event`, after what it needs first: a
/// key takes the size, the mouse goes to a program that reads it at the size
/// a watched tab has. True when the tab was attached anew.
pub(super) fn input(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    active: &mut Active,
    (index, event): (usize, &ClientPaneInputEvent),
    room: Room,
) -> crate::Result<bool> {
    let drawn = |workspace: &Workspace| {
        let tab = workspace.tabs.get(workspace.active);
        tab.map(|tab| tab.layout.ids.clone()).unwrap_or_default()
    };
    let Some(id) = drawn(workspace).get(index).cloned() else {
        return Ok(false);
    };
    let mut changed = false;
    match event {
        ClientPaneInputEvent::Mouse { .. } if active.watching() => {
            active.drive(backend, &id, (index, event))?;
        }
        // A pointer that only passes over the tab does not use it.
        ClientPaneInputEvent::Mouse {
            kind: ClientMouseKind::Moved,
            ..
        } => {}
        _ => changed = used(backend, workspace, active, room)?,
    }
    // A pane that had ended left the tab meanwhile, and the ones after it
    // moved up: only the pane the event is for gets it.
    let place = drawn(workspace).iter().position(|known| *known == id);
    if let Some(terminal) = place.and_then(|index| active.terminals.get_mut(index)) {
        terminal.input(event)?;
    }
    Ok(changed)
}

/// The app, its window or this host is in front again. A tab of this iPad's size
/// that another screen sized meanwhile is attached anew; the lists may tell
/// of that only now.
pub(super) fn returned(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    active: &mut Active,
    room: Room,
) -> crate::Result<bool> {
    if active.watching() {
        return Ok(false);
    }
    take(backend, workspace, active, room)
}

/// Follows a changed rule, and what the host's lists say of the sizes: a tab
/// another screen sized since is watched again. True when the drawn tab was
/// attached anew. A changed rule waits until the space is `shown`, as a size
/// this iPad takes back does.
pub(super) fn follow(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    active: &mut Active,
    (statuses, shown): (&StatusMailbox, bool),
    room: Room,
) -> crate::Result<bool> {
    let rule = workspace
        .keep
        .rule
        .as_ref()
        .is_some_and(|rule| rule.load(Ordering::Acquire));
    if shown && rule != workspace.keep.applied {
        workspace.keep.applied = rule;
        workspace.keep.taken = None;
        active.attach_again(backend, workspace, room)?;
        return Ok(true);
    }
    let (read, facts) = statuses.sizes();
    if read == workspace.keep.read {
        return Ok(false);
    }
    workspace.keep.read = read;
    let back = workspace.keep.back > 0;
    workspace.keep.back = workspace.keep.back.saturating_sub(1);
    let Some(tab) = workspace.tabs.get(workspace.active) else {
        return Ok(false);
    };
    let mut elsewhere = BTreeMap::new();
    for (index, id) in tab.layout.ids.iter().enumerate() {
        let listed = facts
            .get(id.as_str())
            .and_then(|fact| Size::new(fact.cols, fact.rows).ok());
        if let Some(listed) = listed {
            active.follow(index, listed);
            if active.sent(index).is_some_and(|sent| sent != listed) {
                elsewhere.insert(id.as_str().to_owned(), listed);
            }
        }
    }
    // While this iPad's own size keeps changing every list is a step behind.
    if active.take_resized() {
        workspace.keep.lost = 0;
        return Ok(false);
    }
    if elsewhere.is_empty() {
        workspace.keep.lost = 0;
        workspace.keep.refused.clear();
        return Ok(false);
    }
    workspace.keep.lost += 1;
    if workspace.keep.lost < LOST {
        return Ok(false);
    }
    workspace.keep.lost = 0;
    if active.watching() {
        // The pane the mouse was in has another size now: only watch it.
        active.attach_again(backend, workspace, room)?;
        return Ok(true);
    }
    if workspace.keep.taken.take().is_none() {
        // Not a tab of the computer's: it is not watched, and has this iPad's
        // size again when the person is back.
        if !back || !shown || elsewhere == workspace.keep.refused {
            workspace.keep.elsewhere = elsewhere;
            return Ok(false);
        }
        workspace.keep.refused = elsewhere;
    }
    active.attach_again(backend, workspace, room)?;
    Ok(true)
}

/// The lists of the session `lists` belongs to.
pub(super) fn statuses(lists: &super::SessionList) -> StatusMailbox {
    lists
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .statuses
        .clone()
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;
