//! What the user does with a session's tabs, panes and spaces. The host can
//! refuse such an act or leave it unanswered. Then that act alone ends: the
//! layout is the one before it, its reason goes to the status line
//! (docs/terminal.md), and the connection, the panes on the screen and what
//! was typed meanwhile are as they were. Only a lost link ends the worker.
use super::{
    Active, DocTabs, active_layout_mut,
    panes::{self, Done, Panes},
    tab_commands,
};
use crate::core::{
    Command,
    doc_tabs::drawn,
    herdr_doc_sync::{DOC_POLL, DocWriter},
    store::{DocView, Workspace},
};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::Size;
use sheprd_core_client::CoreBackend;
use std::time::Instant;

pub(super) struct Acts<'a> {
    pub(super) backend: &'a CoreBackend,
    pub(super) writer: Option<&'a DocWriter>,
    pub(super) size: Size,
    pub(super) column: Option<ColumnMetrics>,
    /// The host and session whose layout file the iPad keeps.
    pub(super) place: (&'a str, &'a str),
}

impl Acts<'_> {
    /// Runs one act. An `Err` is the end of the connection.
    pub(super) fn run(
        &self,
        command: Command,
        workspace: &mut Workspace,
        doc: &mut DocTabs,
        active: &mut Active,
    ) -> crate::Result<Done> {
        let what = refused(&command);
        self.or_undone(what, workspace, doc, |workspace, doc| {
            self.act(command, workspace, doc, active)
        })
    }

    /// Runs `act`, which changes the panes on the screen last. When it fails
    /// on a link that stands, the layout is the one before it.
    pub(super) fn or_undone(
        &self,
        what: &str,
        workspace: &mut Workspace,
        doc: &mut DocTabs,
        act: impl FnOnce(&mut Workspace, &mut DocTabs) -> crate::Result<Done>,
    ) -> crate::Result<Done> {
        let before = (workspace.clone(), doc.clone());
        match act(workspace, doc) {
            Err(error) if !self.backend.core().is_lost() => {
                tracing::warn!(%error, "{what}");
                (*workspace, *doc) = before;
                Ok(Done::Refused(format!("{what}: {error}")))
            }
            done => done,
        }
    }

    fn act(
        &self,
        command: Command,
        workspace: &mut Workspace,
        doc: &mut DocTabs,
        active: &mut Active,
    ) -> crate::Result<Done> {
        let (backend, size, column) = (self.backend, self.size, self.column);
        let panes = |doc| Panes {
            backend,
            doc,
            writer: self.writer,
            size,
            column,
            place: self.place,
        };
        match command {
            Command::NewTab => {
                *active = tab_commands::create(backend, workspace, size, column)?;
                Ok(Done::Changed)
            }
            Command::SelectTab(id) => {
                let next = tab_commands::select(backend, workspace, doc, &id, size, column)?;
                Ok(next.map_or(Done::Nothing, |next| {
                    *active = next;
                    Done::Changed
                }))
            }
            Command::SelectDocSpace(space) => {
                let before = shown(workspace);
                let (drawn_before, _) = &before;
                doc.select(space, workspace);
                // The row of the space on the screen: what is typed next is
                // for the pane on the screen, as after a tap on its tab.
                if before == shown(workspace) {
                    return Ok(Done::Nothing);
                }
                if *drawn_before != drawn(workspace) {
                    *active = Active::attach(backend, workspace, size, column)?;
                }
                Ok(Done::Changed)
            }
            Command::FocusAddress(address) => {
                let place = (address.as_str(), size, column);
                tab_commands::focus_address(backend, workspace, doc, active, place)
            }
            Command::Focus(index) if index < active.terminals.len() => {
                let saved = active_layout_mut(workspace).ok_or(crate::Error::CoreState)?;
                if saved.active == index {
                    return Ok(Done::Nothing);
                }
                active.focus(saved, index)?;
                Ok(Done::Changed)
            }
            Command::CloseTab(id) => {
                panes::close_tab(backend, workspace, active, (id.as_str(), size, column))
            }
            Command::Split => panes(doc).split(workspace, active, None),
            Command::SplitInDirection(vertical) => {
                panes(doc).split(workspace, active, Some(vertical))
            }
            Command::ToggleZoom => Ok(panes(doc).zoom(workspace)),
            Command::Orientation => Ok(panes(doc).turn(workspace)),
            Command::ResizePane(direction) => Ok(panes(doc).resize(workspace, direction)),
            Command::MoveDivider { path, index, at } => {
                Ok(panes(doc).drag(workspace, (&path, index, at)))
            }
            Command::ClosePane(address) => {
                if let Some(done) = panes(doc).close(workspace, active, &address) {
                    return Ok(done);
                }
                // The last pane: Close Tab.
                let Some(tab) = workspace.tabs.get(workspace.active) else {
                    return Ok(Done::Nothing);
                };
                let id = tab.id.clone();
                panes::close_tab(backend, workspace, active, (id.as_str(), size, column))
            }
            _ => Ok(Done::Nothing),
        }
    }
}

/// A document change whose panes the host refused. The reader hands a change
/// over once, so without this the iPad would show the layout before it until
/// somebody changes the document again. Each try can hold the worker for the
/// client's ten seconds, so they become rare.
#[derive(Default)]
pub(super) struct Again {
    tries: u32,
    at: Option<Instant>,
}

impl Again {
    /// Whether to take the change again now.
    pub(super) fn due(&mut self, now: Instant) -> bool {
        self.at.take_if(|at| *at <= now).is_some()
    }

    /// True for the first refusal, the one the user is told.
    pub(super) fn refused(&mut self, now: Instant) -> bool {
        self.at = Some(now + DOC_POLL * (1 << self.tries.min(6)));
        self.tries = self.tries.saturating_add(1);
        self.tries == 1
    }
}

type Shown = (Option<(String, Vec<String>)>, DocView);

/// The drawn tabs and panes, and the space and tab chosen.
fn shown(workspace: &Workspace) -> Shown {
    (drawn(workspace), workspace.doc_view.clone())
}

/// What the status line says before the host's reason.
pub(super) fn refused(command: &Command) -> &'static str {
    match command {
        Command::NewTab => "Could not open a Herdr 2 tab",
        Command::SelectTab(_) => "Could not show the Herdr 2 tab",
        Command::SelectDocSpace(_) => "Could not show the Herdr 2 space",
        Command::FocusAddress(_) | Command::Focus(_) => "Could not show the Herdr 2 pane",
        Command::Split | Command::SplitInDirection(_) => "Could not split the Herdr 2 pane",
        Command::CloseTab(_) => "Could not close Herdr 2 tab",
        Command::ClosePane(_) => "Could not close Herdr 2 pane",
        _ => "Could not change the Herdr 2 layout",
    }
}
