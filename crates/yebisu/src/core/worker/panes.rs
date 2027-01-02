//! The pane commands of the tab in use, for any number of panes: split,
//! close, zoom, turn and resize (Option C of the N-pane plan). Kept out of
//! `worker.rs` to keep it under the 1,000-line rule.
//!
//! A tab's panes are `Saved::ids` in tree order, and the attached terminals
//! and screens of `Active` follow that order: every change here moves all
//! three together. A document tab writes its change as an intent on the
//! latest `herdr-app` document; its drawn tabs come back from the next read.
use super::{
    active::Active,
    active_layout_mut,
    failure::{self, Unended},
    viewer::Viewer,
};
use crate::core::{
    Command,
    doc_tabs::DocTabs,
    ended, folder,
    herdr_doc::Intent,
    herdr_doc_sync::DocWriter,
    keep,
    observer::Attached,
    pane_tree::{self, Axis, Direction, Node},
    screen::{self, Screen},
    store::{Saved, Workspace},
};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::{Backend as _, Role, Size, Terminal as _};
use sheprd_core_client::CoreBackend;

/// Why a change of a document layout yebisu cannot edit is refused.
pub(crate) const PROTECTED: &str = "This tab's herdr-app layout can't be changed on the iPad";
/// Why a split is refused before it starts a terminal: the iPad's layout
/// file would pass its byte bound (`store::fits`).
pub(crate) const FULL: &str = "The iPad's layout file is full; close a pane or a tab first";
/// Why a close ends nothing: it would end panes the person did not see.
const HIDING: &str = "This tab hides panes that would end too; choose Close again";
/// Why a split shows no new pane: its shell started and ended.
const ENDED: &str = "The new terminal ended at once";
/// Why a resize is refused while the tab's panes do not share the column.
pub(crate) const ONE_SHOWN: &str = "Only one pane is shown; widen the window to resize";
const NO_LINE: &str = "No line to move in that direction";
const LINE_STOPS: &str = "This line can't move further";
const LINE_CHANGED: &str = "This line changed; try again";
/// Cells a Resize step moves a line.
const STEP: u16 = 2;

/// What a pane command did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Done {
    /// Nothing to change (no such pane, no line on that side).
    Nothing,
    /// The layout changed: a new epoch, saved.
    Changed,
    /// The user is told why nothing changed.
    Refused(String),
    /// The layout changed, and the user is told what did not.
    Partly(String),
}

/// What every pane command needs from the worker.
pub(super) struct Panes<'a> {
    pub(super) backend: &'a CoreBackend,
    pub(super) doc: &'a mut DocTabs,
    pub(super) writer: Option<&'a DocWriter>,
    pub(super) size: Size,
    pub(super) column: Option<ColumnMetrics>,
    /// The host and session whose layout file the iPad keeps.
    pub(super) place: (&'a str, &'a str),
}

impl Panes<'_> {
    /// Carries out a pane command. Closing the last pane is Close Tab,
    /// which tells `error` what did not end.
    pub(super) fn carry_out(
        mut self,
        command: Command,
        workspace: &mut Workspace,
        active: &mut Active,
        error: &mut Option<String>,
    ) -> crate::Result<Done> {
        // Whoever lays the tab out here works here, so it takes the size.
        // Zoom only changes what this iPad draws.
        if !matches!(
            command,
            Command::ToggleZoom
                | Command::MoveTab(..)
                | Command::Reopen
                | Command::ClosePane(_)
                | Command::CloseTerminal(_)
        ) {
            keep::take(self.backend, workspace, active, (self.size, self.column))?;
        }
        Ok(match command {
            Command::SplitInDirection(vertical) => self.split(workspace, active, Some(vertical))?,
            Command::Split => self.split(workspace, active, None)?,
            Command::ToggleZoom => self.zoom(workspace),
            Command::Orientation => self.turn(workspace)?,
            Command::ResizePane(direction) => self.resize(workspace, direction),
            Command::MoveDivider { path, index, at } => self.drag(workspace, (&path, index, at)),
            Command::Move { what, beside, side } => {
                self.move_beside(workspace, active, &what, (&beside, side))?
            }
            Command::MoveTab(id, forward) => self.move_tab(workspace, (&id, forward)),
            Command::Reopen => self.reopen(workspace, active)?,
            Command::CloseTerminal(address) if !drawn(workspace, &address) => {
                self.close_elsewhere(workspace, &address)
            }
            Command::ClosePane(address) | Command::CloseTerminal(address) => {
                match self.close(workspace, active, &address)? {
                    Some(done) => done,
                    // The last pane: Close Tab.
                    None => {
                        let Some(tab) = workspace.tabs.get(workspace.active) else {
                            return Ok(Done::Nothing);
                        };
                        let id = tab.id.clone();
                        // Nobody was asked about what it hides.
                        let place = ((id.as_str(), &[][..]), self.size, self.column);
                        if close_tab(self.backend, workspace, self.doc, active, place, error)? {
                            Done::Changed
                        } else {
                            Done::Nothing
                        }
                    }
                }
            }
            _ => Done::Nothing,
        })
    }

    /// Split right/down (`Some(vertical)`) or Split along the focused pane's
    /// own split (`None`): a new terminal beside the focused pane, focused.
    /// There is no pane-count limit and no refusal for a full viewport: a
    /// tab with more panes than fit is drawn one pane at a time.
    pub(super) fn split(
        &mut self,
        workspace: &mut Workspace,
        active: &mut Active,
        direction: Option<bool>,
    ) -> crate::Result<Done> {
        // A document tab splits with its labels, or not at all.
        let mut spawn = match self.doc.split_spawn(workspace) {
            Ok(spawn) => spawn,
            Err(error) => return Ok(Done::Refused(error.to_string())),
        };
        let Some(saved) = active_layout_mut(workspace) else {
            return Ok(Done::Nothing);
        };
        if saved.protected {
            return Ok(Done::Refused(PROTECTED.into()));
        }
        let Some(target) = saved.ids.get(saved.active).cloned() else {
            return Ok(Done::Nothing);
        };
        if !self.doc.drawing_space() && !self.room_for_one_more(workspace) {
            return Ok(Done::Refused(FULL.into()));
        }
        let env = self.doc.variables();
        spawn.argv = env.shell().to_vec();
        let env = env.pairs().into_iter();
        spawn.env = env.map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        spawn.cwd = self.doc.folder(self.backend, workspace).map(Into::into);
        let Some(saved) = active_layout_mut(workspace) else {
            return Ok(Done::Nothing);
        };
        let axis = match direction {
            Some(vertical) => Axis::from_vertical(vertical),
            None => saved
                .layout()
                .and_then(|tree| tree.parent_axis(target.as_str()))
                .unwrap_or(Axis::from_vertical(saved.vertical)),
        };
        let info = match folder::spawn(self.backend, &spawn) {
            Ok(info) => info,
            Err(error) if failure::one_request(&error) => {
                return Ok(Done::Refused(failure::said(&error)));
            }
            Err(error) => return Err(error),
        };
        let mut next = saved.clone();
        if !next.split(info.id.clone(), axis) {
            return Ok(Done::Refused("Herdr 2 could not place the new pane".into()));
        }
        let sizes = screen::sizes(self.size, &next, self.column)?;
        let initial = sizes
            .get(next.active)
            .copied()
            .flatten()
            .unwrap_or(self.size);
        let pane = match Attached::attach(
            self.backend,
            &info.id,
            (initial, Role::Active),
            &active.pictures,
        ) {
            Ok(terminal) => (Viewer::new(terminal), Screen::default()),
            Err(error) if ended::finished(&error) => return Ok(Done::Refused(ENDED.into())),
            Err(error) if failure::one_pane(info.id.as_str(), &error) => {
                (Viewer::absent(), Screen::absent(info.id.as_str(), initial))
            }
            Err(error) => return Err(error.into()),
        };
        let written = self
            .doc
            .split_written(self.writer, &target, &info.id, axis.vertical());
        *saved = next;
        active.insert(saved.active, pane, initial);
        Ok(match written {
            Ok(()) => Done::Changed,
            // The pane runs; the document did not take it (yet).
            Err(error) => {
                tracing::warn!(%error, "Herdr 2 split intent");
                Done::Partly(error.to_string())
            }
        })
    }

    /// Whether the layout file still fits with one more pane, of a longer
    /// id than any core gives, beside the focused one.
    fn room_for_one_more(&self, workspace: &Workspace) -> bool {
        let mut trial = self.doc.saved(workspace);
        let Ok(id) = sheprd_backend::TerminalId::new("x".repeat(64)) else {
            return true;
        };
        if let Some(tab) = trial.tabs.get_mut(trial.active) {
            tab.layout.split(id, Axis::Row);
        }
        crate::core::store::fits(self.place.0, self.place.1, &trial)
    }

    /// Close Pane, confirmed by the user: the terminal ends, then its pane
    /// leaves the tree and its neighbours take its room; the pane before it
    /// takes the focus. A failed kill keeps the pane, unless its terminal
    /// is another machine's (`failure::unended`). The tab's last pane
    /// is the tab's close (`None`: the caller closes the tab).
    pub(super) fn close(
        &mut self,
        workspace: &mut Workspace,
        active: &mut Active,
        address: &str,
    ) -> crate::Result<Option<Done>> {
        let Some(saved) = active_layout_mut(workspace) else {
            return Ok(Some(Done::Nothing));
        };
        let Some(index) = saved.ids.iter().position(|id| id.as_str() == address) else {
            return Ok(Some(Done::Nothing));
        };
        if saved.protected {
            return Ok(Some(Done::Refused(PROTECTED.into())));
        }
        if saved.ids.len() == 1 {
            return Ok(None);
        }
        let pane = saved.ids[index].clone();
        let mut closing =
            (self.doc).closing(self.backend, workspace, workspace.active, Some(&pane));
        let mut told = None;
        match self.backend.kill(&pane) {
            Ok(_) => self.doc.left(address),
            Err(error) => match failure::unended(address, &error) {
                Unended::Gone => self.doc.left(address),
                Unended::ClosedHere(text) => {
                    self.doc.closed_here(address);
                    // It may still run: nothing to start again.
                    closing = None;
                    told = Some(text);
                }
                Unended::Kept => {
                    return Ok(Some(Done::Refused(format!(
                        "Could not close Herdr 2 pane: {}",
                        failure::said(&error)
                    ))));
                }
            },
        }
        self.doc.keep_closed(closing);
        let Some(saved) = active_layout_mut(workspace) else {
            return Ok(Some(Done::Nothing));
        };
        let before = saved.ids.get(saved.active).cloned();
        active.remove(index);
        ended::remove_pane(saved, index);
        if saved.ids.get(saved.active) != before.as_ref()
            && let (Some(screen), Some(terminal)) = (
                active.screens.get(saved.active),
                active.terminals.get_mut(saved.active),
            )
            && !screen.ended
        {
            terminal.focus(true)?;
        }
        Ok(Some(told.map_or(Done::Changed, Done::Partly)))
    }

    /// Close Terminal for one that is not in the tab in use: it ends, and
    /// leaves the tab that lists it. A document space that is not drawn
    /// loses its pane when the next reads find it ended (`ended_spaces.rs`).
    pub(super) fn close_elsewhere(&mut self, workspace: &mut Workspace, address: &str) -> Done {
        let Ok(id) = sheprd_backend::TerminalId::new(address.to_owned()) else {
            return Done::Nothing;
        };
        let protected = workspace
            .tabs
            .iter()
            .any(|tab| tab.layout.protected && tab.layout.ids.contains(&id));
        if protected || self.doc.protects(address) {
            return Done::Refused(PROTECTED.into());
        }
        let mut tabs = workspace.tabs.iter();
        let tab = tabs.position(|tab| tab.layout.ids.contains(&id));
        let closing = tab.and_then(|tab| {
            let backend = self.backend;
            self.doc.closing(backend, workspace, tab, Some(&id))
        });
        if let Err(error) = self.backend.kill(&id) {
            return Done::Refused(format!("Could not close Herdr 2 terminal: {error}"));
        }
        self.doc.left(address);
        self.doc.keep_closed(closing);
        if ended::remove_terminal(workspace, &id) {
            Done::Changed
        } else {
            Done::Nothing
        }
    }

    /// Reopen (herdr-app #1243): what was closed last comes back.
    pub(super) fn reopen(
        &mut self,
        workspace: &mut Workspace,
        active: &mut Active,
    ) -> crate::Result<Done> {
        match self.doc.reopen(self.backend, self.writer, workspace) {
            // Drawn once the document has it.
            Ok(false) => Ok(Done::Nothing),
            Ok(true) => {
                *active = Active::attach(self.backend, workspace, self.size, self.column)?;
                Ok(Done::Changed)
            }
            Err(error) => Ok(Done::Refused(error.to_string())),
        }
    }

    /// Move Tab Left or Right (herdr-app #1003).
    pub(super) fn move_tab(&self, workspace: &mut Workspace, to: (&str, bool)) -> Done {
        match self.doc.move_tab(self.writer, workspace, to) {
            Ok(false) => Done::Nothing,
            Ok(true) => Done::Changed,
            Err(error) => Done::Refused(error.to_string()),
        }
    }

    /// Zoom: the focused pane alone, or the tree back. A client view state
    /// of the tab: the tree, the other panes and their sizes stay.
    pub(super) fn zoom(&self, workspace: &mut Workspace) -> Done {
        match active_layout_mut(workspace) {
            Some(saved) if saved.ids.len() > 1 => {
                saved.zoomed ^= true;
                Done::Changed
            }
            _ => Done::Nothing,
        }
    }

    /// Toggle split direction: the split nearest the focused pane turns (a
    /// lone pane turns its next split's direction).
    pub(super) fn turn(&self, workspace: &mut Workspace) -> crate::Result<Done> {
        let Some(saved) = active_layout_mut(workspace) else {
            return Ok(Done::Nothing);
        };
        if saved.protected {
            return Ok(Done::Refused(PROTECTED.into()));
        }
        let Some((path, axis)) = saved.turn() else {
            return Ok(Done::Changed);
        };
        let container = saved
            .tree
            .as_ref()
            .and_then(|tree| tree.split_id(&path))
            .map(str::to_owned);
        Ok(self.write(container.map(|container| Intent::SetAxis { container, axis })))
    }

    /// A Resize step: the focused pane's line on `direction`'s side moves.
    pub(super) fn resize(&self, workspace: &mut Workspace, direction: Direction) -> Done {
        let axis = match direction {
            Direction::Left | Direction::Right => Axis::Row,
            Direction::Up | Direction::Down => Axis::Column,
        };
        let done = self.reshape(workspace, |saved, tree, layout, least| {
            let least = match axis {
                Axis::Row => least.0,
                Axis::Column => least.1,
            };
            pane_tree::step(tree, layout, saved.active, direction, STEP, least).ok_or_else(|| {
                let of_pane = |line: &pane_tree::Divider| {
                    line.axis == axis
                        && (line.before.contains(&saved.active)
                            || line.after.contains(&saved.active))
                };
                let any = layout.dividers.iter().any(of_pane);
                Done::Refused(if any { LINE_STOPS } else { NO_LINE }.into())
            })
        });
        match done {
            Done::Nothing => Done::Refused(LINE_STOPS.into()),
            done => done,
        }
    }

    /// Resize mode's drag of one line to frame cell `at`.
    pub(super) fn drag(
        &self,
        workspace: &mut Workspace,
        (path, index, at): (&[usize], usize, u16),
    ) -> Done {
        self.reshape(workspace, |_, tree, layout, least| {
            let divider = layout
                .dividers
                .iter()
                .find(|divider| divider.path == path && divider.index == index)
                .ok_or_else(|| Done::Refused(LINE_CHANGED.into()))?;
            let least = match divider.axis {
                Axis::Row => least.0,
                Axis::Column => least.1,
            };
            // Let go where it was: nothing to say.
            let weights = pane_tree::drag(tree, layout, divider, at, least).ok_or(Done::Nothing)?;
            Ok((path.to_vec(), weights))
        })
    }

    /// Applies new weights that `change` finds for the drawn tree. Only a
    /// tiled tab resizes: a pane alone has no line to move, and the user is
    /// told so (herdr-app #1593).
    fn reshape(
        &self,
        workspace: &mut Workspace,
        change: impl FnOnce(
            &Saved,
            &Node,
            &pane_tree::Layout,
            (u16, u16),
        ) -> Result<(Vec<usize>, Vec<f64>), Done>,
    ) -> Done {
        let Some(saved) = active_layout_mut(workspace) else {
            return Done::Nothing;
        };
        if saved.protected {
            return Done::Refused(PROTECTED.into());
        }
        let arranged = screen::arrange(self.size, saved, self.column);
        let Some(mut tree) = saved.layout().filter(|_| saved.ids.len() > 1) else {
            return Done::Refused(NO_LINE.into());
        };
        if arranged.single {
            return Done::Refused(ONE_SHOWN.into());
        }
        let least = self.column.map_or((1, 1), |column| column.minimum_cells());
        let least = (least.0.max(screen::LEAST_COLUMNS), least.1);
        let (path, weights) = match change(saved, &tree, &arranged.layout, least) {
            Ok(change) => change,
            Err(done) => return done,
        };
        if !tree.set_weights(&path, &weights) {
            return Done::Nothing;
        }
        let mut next = saved.clone();
        next.tree = Some(tree.clone());
        if screen::arrange(self.size, &next, self.column).layout.rects == arranged.layout.rects {
            // No cell moves: nothing to save or to write.
            return Done::Nothing;
        }
        let container = tree.split_id(&path).map(str::to_owned);
        saved.tree = Some(tree);
        self.write(container.map(|container| Intent::SetWeights { container, weights }))
    }

    /// Sends a layout intent for a document tab; a local tab has none.
    fn write(&self, intent: Option<Intent>) -> Done {
        match intent.map(|intent| self.doc.layout_written(self.writer, intent)) {
            Some(Err(error)) => Done::Partly(error.to_string()),
            _ => Done::Changed,
        }
    }
}

/// Whether the terminal `address` is a pane of the tab in use.
pub(super) fn drawn(workspace: &Workspace, address: &str) -> bool {
    workspace
        .tabs
        .get(workspace.active)
        .is_some_and(|tab| tab.layout.ids.iter().any(|id| id.as_str() == address))
}

/// Close Tab: every pane's terminal ends; a pane whose kill fails stays,
/// unless its terminal is another machine's (`failure::unended`).
/// The panes the tab hides end with it, but only those `asked` about: with
/// another one nothing ends.
/// True when the layout changed (the caller saves it).
pub(super) fn close_tab(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    active: &mut Active,
    ((id, asked), size, column): ((&str, &[String]), Size, Option<ColumnMetrics>),
    error: &mut Option<String>,
) -> crate::Result<bool> {
    let Some(index) = workspace.tabs.iter().position(|tab| tab.id == id) else {
        return Ok(false);
    };
    let undrawn = doc.undrawn(&workspace.tabs[index]);
    if undrawn.iter().any(|pane| !asked.contains(pane)) {
        *error = Some(HIDING.into());
        return Ok(false);
    }
    let was_active = index == workspace.active;
    let closing = doc.closing(backend, workspace, index, None);
    // Those that may still run on a machine that did not answer.
    let mut elsewhere = Vec::new();
    // Ends one terminal; true when its pane stays.
    let mut stays = |pane: &str| match backend.core().kill(pane) {
        Ok(_) => {
            doc.left(pane);
            false
        }
        Err(refused) => match failure::unended(pane, &refused) {
            Unended::Gone => {
                doc.left(pane);
                false
            }
            Unended::ClosedHere(text) => {
                doc.closed_here(pane);
                elsewhere.push(pane.to_owned());
                *error = Some(text);
                false
            }
            Unended::Kept => {
                *error = Some(format!(
                    "Could not close Herdr 2 tab: {}",
                    failure::said(&refused)
                ));
                true
            }
        },
    };
    // The panes the tab holds without drawing them end with it.
    for pane in &undrawn {
        stays(pane);
    }
    let saved = &mut workspace.tabs[index].layout;
    let count = saved.ids.len();
    let focused = saved.ids.get(saved.active).cloned();
    saved.retain(|pane| stays(pane.as_str()));
    if count == 0 {
        // Only its mods' panes: nothing the iPad could end.
        *error = Some(PROTECTED.into());
    }
    if saved.ids.len() == count {
        return Ok(false);
    }
    if saved.ids.is_empty() {
        doc.keep_closed(closing.map(|mut closing| {
            let ended = |id: &str| elsewhere.iter().all(|pane| pane != id);
            closing.panes.retain(|(id, _)| ended(id.as_str()));
            closing
        }));
        workspace.tabs.remove(index);
        if index < workspace.active {
            workspace.active -= 1;
        } else if index == workspace.active {
            doc.closed(id, index, workspace);
        }
    } else {
        saved.active = saved
            .ids
            .iter()
            .position(|pane| Some(pane) == focused.as_ref())
            .unwrap_or(0);
    }
    if was_active {
        *active = Active::attach(backend, workspace, size, column)?;
    }
    Ok(true)
}
