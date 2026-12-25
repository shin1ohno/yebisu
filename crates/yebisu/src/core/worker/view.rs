//! Who looks at this space on this iPad, and what that lets its worker ask
//! the terminals for. Every size a terminal takes reaches the program and
//! every other screen that shows it, so:
//!
//! - a space connected in the background and never drawn attaches nothing: a
//!   terminal another computer shows keeps the size it has there (herdr-app
//!   #905). The first frame that draws the space attaches it, once, at that
//!   frame's size;
//! - the terminals hidden here (the other tabs, and every tab while another
//!   host is on screen) follow a new width once it rested, so they are not
//!   drawn at the old one and then again (#756, #2145), but only those that
//!   still have the size this connection gave them last. Any other size is
//!   another screen's.
//!
//! A tab that keeps the computer's size (`keep.rs`) is only watched, drawn or
//! hidden: nothing here asks its terminals for a size.
//!
//! A height alone does not wake them: the software keyboard changes it all the
//! time, and a program that draws its conversation again each time would leave
//! copies of it in the history. They take it when they are drawn.
use super::{Active, DocTabs, active_layout, tab_commands};
use crate::{
    core::{
        Command, ended,
        screen::{self, Screen},
        status::StatusMailbox,
        store::{Saved, Workspace},
    },
    live::Live,
    shell::single_pane::{ColumnMetrics, Mailbox},
};
use sheprd_backend::{FrameData, Size, Terminal as _, TerminalId};
use sheprd_core_client::{
    CoreBackend,
    wire::{Attach, TerminalState},
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

/// How long a width must stay before the hidden terminals follow it.
const RESTED: Duration = Duration::from_millis(300);
/// How often a space nobody looked at yet is asked which terminals ended.
const ENDED_CHECK: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// Connected in the background, not drawn yet: nothing is attached.
    Never,
    /// Drawn before; another host is on screen.
    Away,
    Shown,
}

pub(super) struct View {
    seen: Seen,
    /// The size this connection gave each terminal last.
    given: BTreeMap<String, Size>,
    /// The tab whose size this view was told last.
    told: Option<Saved>,
    /// When the hidden terminals follow the width.
    due: Option<Instant>,
    /// Hidden terminals still to be given their size, one a pass, so input
    /// never waits for more than one of them.
    queue: VecDeque<(TerminalId, Size)>,
    checked: Instant,
    /// The core's lists, for `reclaim.rs` when the view comes back.
    listed: StatusMailbox,
}

impl View {
    pub(super) fn new(column: &Mailbox, listed: StatusMailbox) -> Self {
        Self {
            seen: if column.is_unseen() {
                Seen::Never
            } else {
                Seen::Shown
            },
            given: BTreeMap::new(),
            told: None,
            due: None,
            queue: VecDeque::new(),
            checked: Instant::now(),
            listed,
        }
    }

    /// The tab in use as this view may have it: attached, or at rest. Panes
    /// another computer changes while nobody looks here are not taken from it.
    pub(super) fn open(
        &mut self,
        backend: &CoreBackend,
        workspace: &mut Workspace,
        size: Size,
        column: Option<ColumnMetrics>,
    ) -> crate::Result<Active> {
        match self.seen {
            Seen::Never | Seen::Away => {
                self.seen = Seen::Never;
                Ok(resting(workspace))
            }
            Seen::Shown => Active::attach(backend, workspace, size, column),
        }
    }

    /// The first tab of a space that has none, or what the core said when it
    /// started no terminal for it.
    pub(super) fn first_tab(
        &mut self,
        backend: &CoreBackend,
        workspace: &mut Workspace,
        doc: &mut DocTabs,
        (size, column): (Size, Option<ColumnMetrics>),
    ) -> crate::Result<Result<Active, String>> {
        let shell = Default::default();
        if self.drives() {
            return tab_commands::create(backend, workspace, doc, (size, column), &shell);
        }
        match tab_commands::start(backend, workspace, doc, &shell)? {
            Ok(_) => self.open(backend, workspace, size, column).map(Ok),
            Err(said) => Ok(Err(said)),
        }
    }

    /// Takes `command` in before it runs, with the `size` it brings. True
    /// when it is the first of a user who now looks at the space, whose tab
    /// is then attached.
    pub(super) fn sees(
        &mut self,
        command: &Command,
        backend: &CoreBackend,
        (workspace, active): (&mut Workspace, &mut Active),
        (size, column): (&mut Size, &Mailbox),
    ) -> crate::Result<bool> {
        match command {
            Command::Refit(next) => {
                *size = *next;
                self.told = active_layout(workspace).cloned();
                self.due = Some(Instant::now() + RESTED);
                if self.seen == Seen::Shown {
                    self.seen = Seen::Away;
                }
                return Ok(false);
            }
            // The Inbox writes it to a terminal without showing its space.
            Command::SendEscape { .. } => return Ok(false),
            Command::Resize(next) => {
                *size = *next;
                self.told = active_layout(workspace).cloned();
                self.due = Some(Instant::now() + RESTED);
            }
            _ => {}
        }
        match std::mem::replace(&mut self.seen, Seen::Shown) {
            Seen::Shown => return Ok(false),
            Seen::Away => {
                // Another device may have sized it meanwhile, as while the
                // window was behind another app's.
                self.listed.note_in_front();
                return Ok(false);
            }
            Seen::Never => {}
        }
        *size = first_size(workspace, *size, column);
        *active = Active::attach(backend, workspace, *size, column.latest())?;
        Ok(true)
    }

    /// Whether the terminals attached may be sent a size without a look at
    /// what they have.
    pub(super) fn drives(&self) -> bool {
        self.seen == Seen::Shown
    }

    /// Whether the tab in use is attached: somebody looked at it once.
    pub(super) fn attached(&self) -> bool {
        self.seen != Seen::Never
    }

    /// What a view that was never drawn publishes: its rows, no frame.
    pub(super) fn publish(&self, live: &mut Live) {
        if self.seen == Seen::Never {
            live.surface = None;
        }
    }

    /// One pass of the worker: true when a pane of the tab in use ended while
    /// nobody was attached.
    pub(super) fn pass(
        &mut self,
        backend: &CoreBackend,
        workspace: &mut Workspace,
        active: &mut Active,
        size: Size,
        column: Option<ColumnMetrics>,
    ) -> crate::Result<bool> {
        self.given.append(&mut active.given);
        let now = Instant::now();
        if self.seen == Seen::Never {
            if now.duration_since(self.checked) < ENDED_CHECK {
                return Ok(false);
            }
            self.checked = now;
            return drop_ended(backend, workspace, active);
        }
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            self.plan(backend, workspace, size, column)?;
        }
        if let Some((id, size)) = self.queue.pop_front() {
            self.follow(backend, workspace, active, (id, size))?;
        }
        Ok(false)
    }

    /// Queues the hidden terminals whose width changes, except those another
    /// screen has sized since.
    fn plan(
        &mut self,
        backend: &CoreBackend,
        workspace: &Workspace,
        size: Size,
        column: Option<ColumnMetrics>,
    ) -> crate::Result<()> {
        self.queue.clear();
        let mut wanted = Vec::new();
        for (index, tab) in workspace.tabs.iter().enumerate() {
            if index == workspace.active && self.drives() || workspace.watches(index) {
                continue;
            }
            // As it will be asked for: going from a split to a tab of one pane
            // is no new width.
            let own = self.told.as_ref().map_or(size, |drawn| {
                screen::in_place_of(drawn, size, &tab.layout, column)
            });
            let sizes = screen::sizes(own, &tab.layout, column)?;
            for (id, next) in tab.layout.ids.iter().zip(sizes) {
                if let (Some(next), Some(had)) = (next, self.given.get(id.as_str()))
                    && next.cols() != had.cols()
                {
                    wanted.push((id.clone(), next));
                }
            }
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let listed: BTreeMap<String, (u16, u16)> = backend
            .core()
            .list(false)?
            .terminals
            .into_iter()
            .map(|terminal| (terminal.address, (terminal.cols, terminal.rows)))
            .collect();
        self.given.retain(|id, _| listed.contains_key(id));
        self.queue.extend(wanted.into_iter().filter(|(id, _)| {
            self.given
                .get(id.as_str())
                .is_some_and(|had| listed.get(id.as_str()) == Some(&(had.cols(), had.rows())))
        }));
        Ok(())
    }

    /// Gives one hidden terminal its size: through its attachment while its
    /// tab has one, else by attaching for no longer than that takes.
    fn follow(
        &mut self,
        backend: &CoreBackend,
        workspace: &Workspace,
        active: &mut Active,
        (id, size): (TerminalId, Size),
    ) -> crate::Result<()> {
        let attached = active_layout(workspace)
            .and_then(|saved| saved.ids.iter().position(|shown| *shown == id));
        if let Some(index) = attached {
            // Shown again meanwhile, it was sized with its tab.
            if self.drives()
                || active.watching()
                || active.screens.get(index).is_none_or(|s| s.ended)
            {
                return Ok(());
            }
            if let Some(terminal) = active.terminals.get_mut(index) {
                terminal.resize(size)?;
            }
        } else {
            let attach = Attach {
                cols: size.cols(),
                rows: size.rows(),
                terminal: id.as_str(),
                ..Attach::default()
            };
            match backend.core().attach(&attach) {
                Ok(attachment) => drop(attachment),
                Err(sheprd_core_client::Error::Lost) => {
                    return Err(sheprd_core_client::Error::Lost.into());
                }
                Err(error) => {
                    tracing::debug!(%error, terminal = %id.as_str(), "hidden terminal not sized");
                    return Ok(());
                }
            }
        }
        self.given.insert(id.as_str().to_owned(), size);
        Ok(())
    }
}

/// The size to attach the tab in use with: what the view asked for or its
/// column has room for, else `size`.
pub(super) fn first_size(workspace: &Workspace, size: Size, column: &Mailbox) -> Size {
    let size = column.first_size().unwrap_or(size);
    active_layout(workspace).map_or(size, |saved| {
        screen::first_size(size, saved, column.latest())
    })
}

/// The tab in use with nothing attached: a blank screen for each pane, as the
/// layout has them.
fn resting(workspace: &Workspace) -> Active {
    let panes = active_layout(workspace).map_or(0, |saved| saved.ids.len());
    let blank = || Screen {
        frame: Some(FrameData {
            width: 0,
            height: 0,
            cells: vec![],
            cursor: None,
            hyperlinks: vec![],
            graphics: vec![],
        }),
        ..Screen::default()
    };
    let mut active = Active::default();
    active.screens = std::iter::repeat_with(blank).take(panes).collect();
    active
}

/// Takes the panes out whose program ended, as an attach would find them.
fn drop_ended(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    active: &mut Active,
) -> crate::Result<bool> {
    let Some(ids) = active_layout(workspace).map(|saved| saved.ids.clone()) else {
        return Ok(false);
    };
    let listed = backend.core().list(false)?.terminals;
    let runs = |id: &TerminalId| {
        listed.iter().any(|terminal| {
            terminal.address == id.as_str() && terminal.state != TerminalState::Finished
        })
    };
    let mut changed = false;
    for id in ids.iter().filter(|id| !runs(id)) {
        changed |= ended::remove_terminal(workspace, id);
    }
    if changed {
        *active = resting(workspace);
    }
    Ok(changed)
}

#[cfg(all(test, unix))]
#[path = "view_tests.rs"]
mod tests;
