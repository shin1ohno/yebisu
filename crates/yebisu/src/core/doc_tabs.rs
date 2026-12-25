//! The tabs a `default` session draws while it reads the `herdr-app`
//! document (issue #144, Design F): those of the selected document space,
//! or the iPad-only tabs, whose terminals are in no document block.
//!
//! The worker keeps one `Workspace` to draw from. While a document space is
//! drawn, its tabs are built from the document and the iPad-only tabs wait
//! here. The iPad file keeps the iPad-only tabs and the iPad's own choice of
//! space and tab (`doc_view`, decision 11), never document tabs.
use super::{
    DocCatalog, DocRows, SessionInfo,
    doc_recent::Recent,
    doc_rows, folder,
    herdr_doc::{Axis, Drawable, Intent, MigratedTab, SpaceView, TabView, View, new_id},
    herdr_doc_sync::{DocSnapshot, DocWriter, Read, WriteStats},
    herdr_doc_twins,
    openers::Openers,
    pane_tree::Node,
    seen::Seen,
    start::Start,
    status::StatusMailbox,
    store::{DocView, Saved, Tab, Workspace},
};
use crate::host_env::Variables;
use serde_json::{Value, json};
use sheprd_backend::{Spawn, TerminalId};
use sheprd_core_client::{CoreBackend, wire::Run};
use std::collections::{BTreeMap, HashSet};

mod adopt;
mod arrange;
mod migrated;
mod names;
mod reopen;
mod unplaced;
use migrated::migrated_tree;
pub(crate) use unplaced::UNPLACED;

/// Why New space is refused: the document cannot be written (Q6).
const NO_DOCUMENT: &str = "Can't read the herdr-app layout; New space needs it";
/// Why Rename Space or Rename Tab is refused: nothing can be written.
pub(crate) const NO_RENAME_DOCUMENT: &str = "Can't read the herdr-app layout; Rename needs it";
/// Why Close Space is refused: the document cannot be written (#231).
pub(crate) const NO_CLOSE_DOCUMENT: &str = "Can't read the herdr-app layout; Close needs it";
/// Why Reopen is refused: the document cannot be written (#1243).
const NO_DOCUMENT_TO_REOPEN: &str = "Can't read the herdr-app layout; Reopen needs it";
/// Why a rename of something the document no longer holds is refused.
pub(crate) const NOT_IN_DOCUMENT: &str = "It is no longer in the herdr-app layout";
/// Why a split is refused: the tree is not one yebisu draws (Design F).
const NOT_SPLITTABLE: &str = "This tab's herdr-app layout can't be split on the iPad";

enum Taken {
    Readable {
        view: View,
        live: HashSet<String>,
        busy: HashSet<String>,
        names: BTreeMap<String, String>,
    },
    Unreadable,
}

/// What the worker last took from the document.
#[derive(Default)]
pub(super) struct DocTabs {
    /// `None` before the first answer (and after failed reads only): the
    /// session then draws as if there were no document.
    taken: Option<Taken>,
    version: u64,
    /// The iPad-only tabs and their selection while a space is drawn.
    local: Option<(Vec<Tab>, usize)>,
    /// A terminal past a tab's first two that was focused: that tab draws
    /// it alone (Design F, "the rest by switching").
    shown: Option<(String, String)>,
    /// Terminals of other machines closed on this iPad while the machine did
    /// not answer: not drawn again on this connection until one is opened.
    closed_here: HashSet<String>,
    /// A space this iPad created, drawn as soon as a read has it.
    pending: Option<String>,
    stats: WriteStats,
    /// The intents whose outcome was already told.
    told: u64,
    /// The migration in flight: its new space, and the intents finished
    /// when it was queued (Design G).
    migrating: Option<(String, u64)>,
    /// Which tab each new tab was opened from.
    openers: Openers,
    /// A migration failed on this connection; the next one tries again.
    tried: bool,
    /// The spaces used before, for when the drawn one goes (#467).
    recent: Recent,
    /// The saved host, whose variables every new terminal gets (#1309).
    pub(super) host: String,
    /// The core's session, `default` for the one with the document.
    pub(super) session: String,
    /// They could not be read for a terminal started since the last notice.
    unread: bool,
    /// The last terminal given a tab beside its parent, and that tab.
    adopted: Option<(String, String)>,
    /// New spaces asked for so far, and the last one's id with its number.
    pub(super) asks: u64,
    asked: Option<(String, u64)>,
    /// Terminals given a tab here only because the document was not read.
    guessed: HashSet<String>,
    /// The terminals in no space, as one (`unplaced.rs`).
    unplaced: Option<SpaceView>,
    /// What the terminals of the last read say, with newer titles.
    seen: Seen,
    /// The status poll's own titles, and its count when they were taken.
    polled: (u64, Seen),
}

/// Why a terminal started without its host's variables.
const NO_VARIABLES: &str = "Started without this host's variables; they could not be read";

impl DocTabs {
    /// Takes a read. True when it changed what the session shows; the
    /// caller attaches again when `drawn` changed.
    pub(super) fn take(&mut self, snapshot: DocSnapshot, workspace: &mut Workspace) -> bool {
        self.taken = match snapshot.read {
            Read::Readable(view) => Some(Taken::Readable {
                view: herdr_doc_twins::merged(view),
                live: snapshot.live.into_iter().collect(),
                busy: snapshot.busy.into_iter().collect(),
                names: snapshot.names,
            }),
            Read::Unreadable => Some(Taken::Unreadable),
            // A failed read keeps what is drawn (writes are D4's to refuse).
            Read::Unavailable(_) => return false,
        };
        self.version = snapshot.version;
        self.stats = snapshot.stats;
        self.seen = snapshot.seen;
        self.seen.take_titles(&self.polled.1);
        let drawn = self.drop_guesses(workspace);
        self.prune(workspace);
        self.settle_migration(workspace);
        self.recover(&snapshot.stranded, workspace);
        self.set_unplaced(snapshot.unlabelled, workspace);
        self.follow_placed(drawn, workspace);
        // Its tab is in the document: asked again later, it is a new tab.
        let blocks = self.blocks();
        self.adopted.take_if(|(known, _)| blocks.contains(known));
        let pending = self.pending.take();
        let space = match pending.clone().filter(|id| self.space(id).is_some()) {
            Some(created) => Some(created),
            None => {
                self.pending = pending_again(pending, &self.taken);
                workspace.doc_view.space.clone()
            }
        };
        let space = match space.filter(|id| self.space(id).is_some()) {
            Some(space) => Some(space),
            None => self.next(workspace),
        };
        if let Some(Taken::Readable { view, .. }) = &self.taken {
            self.recent.see(view);
            let tabs = view.spaces.iter().flat_map(|space| &space.tabs);
            let known: HashSet<&str> = tabs.map(|tab| tab.id.as_str()).collect();
            workspace.doc_panes.retain(|tab| known.contains(tab));
        }
        self.draw(space, workspace);
        true
    }

    /// Whether the iPad's saved `default` tabs should move into the document
    /// now: it is readable, the tabs are there, and no migration ran before
    /// or is running (Design G, AC12).
    pub(super) fn migration_due(&self, workspace: &Workspace) -> bool {
        workspace.migrated.is_none()
            && self.migrating.is_none()
            && !self.tried
            && self.view().is_some()
            && self.local_tabs(workspace) > 0
    }

    /// Queues the one intent that moves every iPad-only tab into a new
    /// space "iPad" (decision 4), after `backup` kept the iPad file. The
    /// terminals keep no labels (Design G). Tried once per connection.
    pub(super) fn migrate(
        &mut self,
        writer: Option<&DocWriter>,
        workspace: &Workspace,
        backup: impl FnOnce() -> crate::Result<()>,
    ) -> crate::Result<()> {
        self.tried = true;
        let writer = writer.ok_or(crate::Error::CoreQueue)?;
        backup()?;
        let tabs = self
            .local(workspace)
            .iter()
            .map(|tab| {
                let panes = tab.layout.ids.iter().map(|terminal| {
                    Ok::<_, crate::Error>((id("p")?, terminal.as_str().to_owned()))
                });
                let tab_id = id("tb")?;
                let panes = panes.collect::<crate::Result<Vec<_>>>()?;
                // A tree deeper than a document may nest moves in flat.
                let tree = match tab.layout.tree.as_ref().filter(|tree| {
                    tab.layout.ids.len() > 1 && tree.depth() < super::herdr_doc_tree::MAX_DEPTH
                }) {
                    Some(tree) => Some(migrated_tree(tree, &tab_id, &panes)?),
                    None => None,
                };
                Ok(MigratedTab {
                    tab_id,
                    panes,
                    vertical: tab.layout.vertical,
                    tree,
                })
            })
            .collect::<crate::Result<Vec<_>>>()?;
        let space = id("sp")?;
        writer.send(Intent::Migrate {
            space_id: space.clone(),
            tabs,
        })?;
        self.migrating = Some((space, self.stats.finished));
        Ok(())
    }

    /// Records the migration once the document shows it: its space, or no
    /// iPad-only tab left (a migration that landed before). A migration
    /// that ended otherwise stays undone until the next connection.
    fn settle_migration(&mut self, workspace: &mut Workspace) {
        if workspace.migrated.is_some() || self.view().is_none() {
            return;
        }
        let none_left = self.local_tabs(workspace) == 0;
        match self.migrating.clone() {
            Some((space, _)) if self.space(&space).is_some() || none_left => {
                workspace.migrated = Some(self.version);
                self.pending = Some(space);
                self.migrating = None;
            }
            Some((_, before)) if self.stats.finished > before => {
                self.migrating = None;
                self.tried = true;
            }
            Some(_) => {}
            // Nothing saved to move: there is nothing to migrate later.
            None if none_left && !self.tried => workspace.migrated = Some(self.version),
            None => {}
        }
    }

    /// The host's variables and its shell for a new terminal. Unread ones stop nothing:
    /// the terminal starts without them, and `unread_variables` says so.
    pub(super) fn variables(&mut self) -> Variables {
        let variables = crate::host_env::load(&self.host).unwrap_or_else(|error| {
            tracing::warn!(%error, "Herdr 2 host variables");
            self.unread = true;
            Variables::default()
        });
        let shell = crate::host_shell::of(&self.host).unwrap_or_else(|error| {
            tracing::warn!(%error, "Herdr 2 host shell");
            String::new()
        });
        variables.with_shell(shell)
    }

    pub(super) fn unread_variables(&mut self) -> Option<String> {
        std::mem::take(&mut self.unread).then(|| NO_VARIABLES.to_owned())
    }

    /// The notice of an intent that was not saved, once per intent.
    /// The New space sheet hears of its own.
    pub(super) fn notice(&mut self, statuses: &StatusMailbox) -> Option<String> {
        if self.stats.finished == self.told {
            return None;
        }
        self.told = self.stats.finished;
        if let Some((space, reason)) = &self.stats.refused_space
            && let Some((_, ask)) = self.asked.take_if(|(asked, _)| asked == space)
        {
            self.pending.take_if(|pending| pending == space);
            statuses.refuse_space(ask, reason);
        }
        self.stats.notice.clone()
    }

    /// New tab in the drawn document space (Design C, `NewTab`), or in the
    /// one `start` names: a terminal with the official app's labels, then
    /// the intent. The tab is drawn when the document read after the write
    /// has it; in a space that is not drawn, nothing the user sees moves
    /// (herdr-app #1513).
    pub(super) fn new_tab(
        &mut self,
        backend: &CoreBackend,
        writer: Option<&DocWriter>,
        workspace: &mut Workspace,
        start: &Start,
    ) -> crate::Result<()> {
        let drawn = workspace.doc_view.space.clone();
        let drawn = drawn.filter(|_| self.local.is_some());
        let space = start.space.clone().or_else(|| drawn.clone());
        let space = space.ok_or(crate::Error::CoreState)?;
        let writer = writer.ok_or(crate::Error::CoreQueue)?;
        let (tab, pane) = (id("tb")?, id("p")?);
        let here = drawn.as_ref() == Some(&space);
        let folder = if here {
            self.folder(backend, workspace)
        } else {
            let known = self.space(&space);
            let known = known.ok_or_else(|| crate::Error::Ssh(NOT_IN_DOCUMENT.into()))?;
            Some(known.folder.clone()).filter(|folder| !folder.is_empty())
        };
        let env = self.variables();
        let terminal = run(backend, (&space, &tab), start.run(&env, folder.as_deref()))?;
        workspace.keep.started(&terminal.address);
        let intent = Intent::NewTab {
            space: space.clone(),
            tab_id: tab.clone(),
            pane_id: pane,
            terminal: terminal.address.clone(),
        };
        adopt::place(backend, writer, &terminal.address, intent)?;
        if here {
            self.opened(&tab, workspace);
            workspace.doc_view.tabs.insert(space, tab);
        }
        Ok(())
    }

    /// `tab` is opened from the drawn tab.
    pub(super) fn opened(&mut self, tab: &str, workspace: &Workspace) {
        let from = workspace.tabs.get(workspace.active);
        self.openers.note(tab, from.map(|from| from.id.as_str()));
    }

    /// The drawn tab `closed`, once at `index`, is gone from `workspace`:
    /// picks the tab in use, which the next read of the document keeps.
    pub(super) fn closed(&mut self, closed: &str, index: usize, workspace: &mut Workspace) {
        workspace.active = self.openers.after(closed, index, &workspace.tabs);
        let Some(space) = workspace.doc_view.space.as_ref() else {
            return;
        };
        if let (Some(chosen), Some(next)) = (
            workspace.doc_view.tabs.get_mut(space),
            workspace.tabs.get(workspace.active),
        ) && chosen == closed
        {
            chosen.clone_from(&next.id);
        }
    }

    /// Whether a tab of a document space, or an iPad-only one, holds
    /// `address`, and it ran when the document was last read.
    pub(super) fn holds(&self, address: &str) -> bool {
        let Some(Taken::Readable { live, .. }) = &self.taken else {
            return false;
        };
        live.contains(address) && (self.is_local(address) || self.blocks().contains(address))
    }

    /// Herdr 2's New space (decision 10): a document space whose folder is
    /// the new terminal's. Refused while the document cannot be written.
    pub(super) fn new_space(
        &mut self,
        backend: &CoreBackend,
        writer: Option<&DocWriter>,
        workspace: &mut Workspace,
        folder: Option<&str>,
    ) -> crate::Result<()> {
        self.asks += 1;
        let writer = writer
            .filter(|_| self.view().is_some())
            .ok_or_else(|| crate::Error::Ssh(NO_DOCUMENT.into()))?;
        let (space, tab, pane) = (id("sp")?, id("tb")?, id("p")?);
        let (start, env) = (Start::default(), self.variables());
        // Without a choice it starts where the user is (herdr-app #1604).
        let here = folder.is_none().then(|| self.folder(backend, workspace));
        let folder = folder.or(here.as_ref().and_then(|here| here.as_deref()));
        let terminal = run(backend, (&space, &tab), start.run(&env, folder))?;
        workspace.keep.started(&terminal.address);
        let intent = Intent::NewSpace {
            space_id: space.clone(),
            folder: terminal.cwd,
            tab_id: tab.clone(),
            pane_id: pane,
            terminal: terminal.address.clone(),
        };
        adopt::place(backend, writer, &terminal.address, intent)?;
        workspace.doc_view.tabs.insert(space.clone(), tab);
        self.asked = Some((space.clone(), self.asks));
        self.pending = Some(space);
        Ok(())
    }

    /// Rename Space or Rename Tab (#144 D3): the intent for a space or tab
    /// the last read holds. The name shows once a read after the write has
    /// it; "" is the automatic name.
    pub(super) fn rename(&self, writer: Option<&DocWriter>, intent: Intent) -> crate::Result<()> {
        let known = match &intent {
            Intent::RenameSpace { id, .. } => self.space(id).is_some(),
            Intent::RenameTab { id, .. } => self.view().is_some_and(|view| {
                view.spaces
                    .iter()
                    .any(|s| s.tabs.iter().any(|t| t.id == *id))
            }),
            _ => false,
        };
        let writer = writer
            .filter(|_| self.view().is_some())
            .ok_or_else(|| crate::Error::Ssh(NO_RENAME_DOCUMENT.into()))?;
        if !known {
            return Err(crate::Error::Ssh(NOT_IN_DOCUMENT.into()));
        }
        writer.send(intent)
    }

    /// Close Space (#231): the space leaves the document, then its live
    /// terminals end, in the official app's order (`window.rs`
    /// `space.close`: `remove_space`, then `close_terminals`). A terminal
    /// whose kill fails keeps running in no document block; the error says
    /// so. One of this core can come back as an iPad-only tab
    /// (`reconcile_live`), another machine's does not.
    pub(super) fn close_space(
        &self,
        backend: &CoreBackend,
        writer: Option<&DocWriter>,
        id: &str,
    ) -> crate::Result<()> {
        let writer = writer
            .filter(|_| self.view().is_some())
            .ok_or_else(|| crate::Error::Ssh(NO_CLOSE_DOCUMENT.into()))?;
        let space = self
            .space(id)
            .ok_or_else(|| crate::Error::Ssh(NOT_IN_DOCUMENT.into()))?;
        let Some(Taken::Readable { live, .. }) = &self.taken else {
            return Err(crate::Error::Ssh(NO_CLOSE_DOCUMENT.into()));
        };
        let mut ending = Vec::new();
        for address in space.tabs.iter().flat_map(|tab| &tab.terminals) {
            if live.contains(address) && !ending.contains(address) {
                ending.push(address.clone());
            }
        }
        writer.send(Intent::RemoveSpace { id: id.to_owned() })?;
        let mut failed = 0;
        for address in &ending {
            if let Err(error) = backend.core().kill(address) {
                tracing::warn!(%error, "Herdr 2 Close Space kill");
                failed += 1;
            }
        }
        if failed > 0 {
            return Err(crate::Error::Ssh(format!(
                "Could not end {failed} of the space's terminals"
            )));
        }
        Ok(())
    }

    /// The terminal a split starts: with the drawn tab's labels in a
    /// document space, whose tree must be terminals in rows and columns
    /// under a container (any number, any depth; Design F for the rest).
    pub(super) fn split_spawn(&self, workspace: &Workspace) -> crate::Result<Spawn> {
        if self.local.is_none() {
            return Ok(Spawn::default());
        }
        let (space, tab) = self.drawn_ids(workspace).ok_or(crate::Error::CoreState)?;
        let splittable = self
            .space(&space)
            .and_then(|view| view.tabs.iter().find(|doc| doc.id == tab))
            .is_some_and(|doc| {
                doc.drawable != Drawable::Not && doc.writable && self.shown.is_none()
            });
        if !splittable {
            return Err(crate::Error::Ssh(NOT_SPLITTABLE.into()));
        }
        let labels = labels(&space, &tab);
        Ok(Spawn {
            labels: labels
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            ..Spawn::default()
        })
    }

    /// The split's intent, once its terminal runs (Design C, `Split`):
    /// beside `target`, the focused pane, wherever it is in the tree.
    pub(super) fn split_written(
        &self,
        writer: Option<&DocWriter>,
        target: &TerminalId,
        new: &TerminalId,
        vertical: bool,
    ) -> crate::Result<()> {
        if self.local.is_none() {
            return Ok(());
        }
        writer.ok_or(crate::Error::CoreQueue)?.send(Intent::Split {
            terminal: target.as_str().to_owned(),
            axis: if vertical { Axis::Column } else { Axis::Row },
            new_pane: id("p")?,
            new_container: id("s")?,
            new_terminal: new.as_str().to_owned(),
        })
    }

    /// A Resize or Toggle split direction of a document tab, as an intent
    /// on the latest document; a local tab writes nothing.
    pub(super) fn layout_written(
        &self,
        writer: Option<&DocWriter>,
        intent: Intent,
    ) -> crate::Result<()> {
        if self.local.is_none() {
            return Ok(());
        }
        writer.ok_or(crate::Error::CoreQueue)?.send(intent)
    }

    fn drawn_ids(&self, workspace: &Workspace) -> Option<(String, String)> {
        let space = workspace.doc_view.space.clone()?;
        let tab = workspace.tabs.get(workspace.active)?.id.clone();
        Some((space, tab))
    }

    /// Draws document space `space`, or the iPad-only tabs for `None`.
    pub(super) fn select(&mut self, space: Option<String>, workspace: &mut Workspace) {
        self.shown = None;
        let space = space.filter(|id| self.space(id).is_some());
        self.draw(space, workspace);
    }

    /// `address` was closed here although its machine did not confirm it
    /// (`worker/failure.rs`): the document still names it.
    pub(super) fn closed_here(&mut self, address: &str) {
        if self.drawing_space() {
            self.closed_here.insert(address.to_owned());
        }
    }

    /// Whether a document space is drawn (`NewTab` and `Split` wait).
    pub(super) fn drawing_space(&self) -> bool {
        self.local.is_some()
    }

    /// Draws what holds `address` for a focus: its document space, or the
    /// iPad-only tabs, which a terminal in no tab also joins. True when the
    /// drawn tabs changed.
    pub(super) fn focus(&mut self, address: &str, workspace: &mut Workspace) -> bool {
        let before = drawn(workspace);
        self.reveal(address, workspace);
        let held = workspace
            .tabs
            .iter()
            .any(|tab| tab.layout.ids.iter().any(|id| id.as_str() == address));
        if !held && self.drawing_space() {
            self.select(None, workspace);
        }
        before != drawn(workspace)
    }

    /// The session's catalog row gets the document's spaces, and the drawn
    /// document tabs say which have no name of their own.
    /// It also writes `qa.state.herdr_doc`, so the QA field changes with
    /// the rows (a session that never read the document writes nothing).
    pub(super) fn fill(&self, info: &mut SessionInfo, workspace: &Workspace) {
        info.doc = self.catalog(workspace);
        if self.taken.is_some() {
            crate::qa_ax::core::doc(|| self.qa_value(workspace));
        }
        let Some(DocCatalog {
            state: DocRows::Readable(spaces),
            selected: Some(selected),
            unplaced,
            ..
        }) = &info.doc
        else {
            return;
        };
        let mut spaces = spaces.iter().chain(unplaced);
        if let Some(space) = spaces.find(|space| space.id == *selected) {
            for tab in &mut info.tabs {
                if let Some(doc) = space.tabs.iter().find(|doc| doc.id == tab.id) {
                    tab.auto_name = doc.auto_name;
                    tab.blocks.clone_from(&doc.blocks);
                }
            }
        }
    }

    /// Draws the space or the iPad-only tabs that hold `address`, if they
    /// are not drawn; true when the drawn tabs changed.
    pub(super) fn reveal(&mut self, address: &str, workspace: &mut Workspace) -> bool {
        let found = self.view().and_then(|view| {
            view.spaces.iter().find_map(|space| {
                let tab = space
                    .tabs
                    .iter()
                    .find(|tab| tab.terminals.iter().any(|t| t == address))?;
                Some((space.id.clone(), tab.id.clone()))
            })
        });
        let before = drawn(workspace);
        self.closed_here.remove(address);
        match found {
            Some((space, tab)) => {
                workspace.doc_view.tabs.insert(space.clone(), tab.clone());
                self.shown = self.shown.take().filter(|(_, shown)| shown == address);
                self.draw(Some(space.clone()), workspace);
                let drawn = workspace.tabs.iter().find(|t| t.id == tab);
                // A terminal its tab hides is drawn alone.
                if drawn.is_none_or(|t| !t.layout.ids.iter().any(|id| id.as_str() == address)) {
                    self.shown = Some((tab, address.to_owned()));
                    self.draw(Some(space), workspace);
                }
            }
            None if self.local.is_some() && self.is_local(address) => {
                self.select(None, workspace);
            }
            None => return false,
        }
        before != drawn(workspace)
    }

    fn is_local(&self, address: &str) -> bool {
        self.local.as_ref().is_some_and(|(tabs, _)| {
            tabs.iter()
                .any(|tab| tab.layout.ids.iter().any(|id| id.as_str() == address))
        })
    }

    /// Every terminal in a document block (R4: never an iPad-only tab).
    fn blocks(&self) -> HashSet<String> {
        self.view()
            .into_iter()
            .flat_map(|view| &view.spaces)
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| tab.terminals.iter().cloned())
            .collect()
    }

    /// What the iPad file keeps: the iPad-only tabs, not document tabs.
    pub(super) fn saved(&self, workspace: &Workspace) -> Workspace {
        let (tabs, active) = match &self.local {
            Some((tabs, active)) => (tabs.clone(), *active),
            None => (workspace.tabs.clone(), workspace.active),
        };
        let tabs = self.without_guesses(tabs);
        let mut doc_panes = workspace.doc_panes.clone();
        if self.local.is_some() {
            doc_panes.note(&workspace.tabs);
        }
        Workspace {
            created: workspace.created,
            tabs,
            active,
            doc_panes,
            agents: workspace.agents.clone(),
            doc_view: Self::saved_view(workspace),
            migrated: workspace.migrated,
            ..Workspace::default()
        }
    }

    /// Remembers the drawn tab of the drawn space.
    pub(super) fn note_tab(&mut self, workspace: &mut Workspace) {
        if self.shown.as_ref().map(|(tab, _)| tab)
            != workspace.tabs.get(workspace.active).map(|tab| &tab.id)
        {
            self.shown = None;
        }
        if let (true, Some(space), Some(tab)) = (
            self.local.is_some(),
            workspace.doc_view.space.clone(),
            workspace
                .tabs
                .get(workspace.active)
                .map(|tab| tab.id.clone()),
        ) {
            workspace.doc_view.tabs.insert(space, tab);
        }
    }

    /// The document part of the session's catalog row.
    pub(super) fn catalog(&self, workspace: &Workspace) -> Option<DocCatalog> {
        let state = match self.taken.as_ref()? {
            Taken::Unreadable => DocRows::Unreadable,
            Taken::Readable {
                view, names, busy, ..
            } => DocRows::Readable(
                view.spaces
                    .iter()
                    .filter(|space| !space.id.is_empty())
                    .map(|space| {
                        let said = (names, busy, &self.seen);
                        doc_rows::doc_space(space, said, |tab| self.lead(tab, workspace))
                    })
                    .collect(),
            ),
        };
        Some(DocCatalog {
            state,
            selected: workspace
                .doc_view
                .space
                .clone()
                .filter(|_| self.local.is_some()),
            unplaced: self.unplaced.as_ref().map(|space| {
                let said = (&BTreeMap::new(), &self.busy(), &self.seen);
                doc_rows::doc_space(space, said, |tab| self.lead(tab, workspace))
            }),
            local: self
                .local(workspace)
                .iter()
                .map(|tab| {
                    let ids = tab.layout.ids.iter();
                    ids.map(|id| id.as_str().to_owned()).collect()
                })
                .collect(),
            version: self.version,
        })
    }

    /// `qa.state.herdr_doc` (#144 Simulator QA). D4 adds the writes.
    pub(super) fn qa_value(&self, workspace: &Workspace) -> Value {
        let catalog = self.catalog(workspace);
        let (state, spaces) = match catalog.as_ref().map(|catalog| &catalog.state) {
            None => (Value::Null, Vec::new()),
            Some(DocRows::Unreadable) => (json!("unreadable"), Vec::new()),
            Some(DocRows::Readable(spaces)) => (
                json!("readable"),
                spaces
                    .iter()
                    .map(|s| json!({"id": s.id, "name": s.name, "tabs": s.tabs.len()}))
                    .collect(),
            ),
        };
        json!({"state": state, "version": self.version, "spaces": spaces,
            "selected": catalog.and_then(|catalog| catalog.selected),
            "local_tabs": self.local_tabs(workspace),
            "writes": self.stats.writes, "conflicts": self.stats.conflicts,
            "last": self.stats.last})
    }

    fn local<'a>(&'a self, workspace: &'a Workspace) -> &'a [Tab] {
        self.local
            .as_ref()
            .map_or(&workspace.tabs, |(tabs, _)| tabs)
    }

    fn local_tabs(&self, workspace: &Workspace) -> usize {
        self.local(workspace).len()
    }

    fn view(&self) -> Option<&View> {
        match self.taken.as_ref()? {
            Taken::Readable { view, .. } => Some(view),
            Taken::Unreadable => None,
        }
    }

    fn space(&self, id: &str) -> Option<&SpaceView> {
        let own = self.unplaced.as_ref().filter(|space| space.id == id);
        let mut spaces = self.view()?.spaces.iter();
        spaces.find(|space| space.id == id).or(own)
    }

    /// Whether `address` is in a tab the iPad may not change, of any space.
    pub(super) fn protects(&self, address: &str) -> bool {
        let spaces = self.view().map_or(&[][..], |view| &view.spaces);
        spaces.iter().flat_map(|space| &space.tabs).any(|tab| {
            (tab.drawable == Drawable::Not || !tab.writable)
                && tab.terminals.iter().any(|id| id == address)
        })
    }

    /// What to draw when the drawn space is gone, or the last iPad-only tab
    /// is (`Recent::after`); `first` when nothing was drawn before.
    fn next(&self, workspace: &Workspace) -> Option<String> {
        let local = self.local_tabs(workspace) > 0;
        let gone = workspace.doc_view.space.as_deref();
        self.view()
            .and_then(|view| self.recent.after(gone, view, local))
            .unwrap_or_else(|| self.first(workspace))
    }

    /// Owner answer D2-1 (4): the iPad-only tabs when there are any,
    /// otherwise the first document space.
    fn first(&self, workspace: &Workspace) -> Option<String> {
        if self.local_tabs(workspace) > 0 {
            return None;
        }
        let space = self
            .view()?
            .spaces
            .iter()
            .find(|space| !space.id.is_empty());
        space.map(|space| space.id.clone())
    }

    /// Drops document terminals from the iPad-only tabs.
    fn prune(&mut self, workspace: &mut Workspace) {
        let blocks = self.blocks();
        let (tabs, active) = match &mut self.local {
            Some((tabs, active)) => (tabs, active),
            None => (&mut workspace.tabs, &mut workspace.active),
        };
        for tab in tabs.iter_mut() {
            let focus = tab.layout.ids.get(tab.layout.active).cloned();
            tab.layout.retain(|id| !blocks.contains(id.as_str()));
            tab.layout.active = tab
                .layout
                .ids
                .iter()
                .position(|id| Some(id) == focus.as_ref())
                .unwrap_or(0);
        }
        tabs.retain(|tab| !tab.layout.ids.is_empty());
        *active = (*active).min(tabs.len().saturating_sub(1));
    }

    fn draw(&mut self, space: Option<String>, workspace: &mut Workspace) {
        let local = self.local_tabs(workspace) > 0;
        self.recent.drawn(space.as_ref(), local);
        if self.local.is_some() {
            workspace.doc_panes.note(&workspace.tabs);
        }
        let built = space.as_deref().and_then(|id| self.space(id)).map(|view| {
            let tabs = self.space_tabs(view, workspace);
            let chosen = workspace.doc_view.tabs.get(&view.id);
            // Nothing chosen yet: the drawn tab, wherever it moved to, or the
            // first tab the iPad can draw.
            let drawn = workspace.tabs.get(workspace.active).map(|tab| &tab.id);
            let place = |known: &dyn Fn(&Tab) -> bool| tabs.iter().position(known);
            let first = || {
                place(&|tab| Some(&tab.id) == drawn)
                    .or_else(|| place(&|tab| !tab.layout.ids.is_empty()))
            };
            let active = chosen
                .map(|id| self.shown_for(id, &tabs, &workspace.tabs))
                .or_else(first)
                .unwrap_or(0);
            // A drawn tab that is gone: the one shown for it is chosen now.
            // A tab not drawn yet (a new one) stays chosen.
            let gone = chosen.is_some_and(|id| {
                workspace.tabs.iter().any(|tab| tab.id == *id)
                    && !tabs.iter().any(|tab| tab.id == *id)
            });
            (tabs, active, gone)
        });
        match built {
            Some((tabs, active, gone)) => {
                if gone && let (Some(space), Some(tab)) = (&space, tabs.get(active)) {
                    let chosen = &mut workspace.doc_view.tabs;
                    chosen.insert(space.clone(), tab.id.clone());
                }
                if self.local.is_none() {
                    self.local = Some((std::mem::take(&mut workspace.tabs), workspace.active));
                }
                workspace.tabs = tabs;
                workspace.active = active;
                workspace.doc_view.space = space;
            }
            None => {
                if let Some((tabs, active)) = self.local.take() {
                    workspace.tabs = tabs;
                    workspace.active = active;
                }
                workspace.doc_view.space = None;
            }
        }
    }

    /// The place in `tabs` of the chosen tab `id`, or of the tab to show
    /// for it: when it was drawn (in `before`) and is gone, as after a
    /// close; when it is not drawn yet, the tab it was opened from.
    fn shown_for(&self, id: &str, tabs: &[Tab], before: &[Tab]) -> usize {
        let place = |tabs: &[Tab]| tabs.iter().position(|tab| tab.id == id);
        place(tabs)
            .or_else(|| place(before).map(|index| self.openers.after(id, index, tabs)))
            .or_else(|| self.openers.place(id, tabs))
            .unwrap_or(0)
    }

    /// A tab per document tab with a live terminal, or with panes only the
    /// computer shows (no terminal then, #1210): all its live terminals
    /// in depth-first order, as its own tree when that is terminals in rows
    /// and columns (N panes); any other tree is drawn one terminal at a time
    /// and protected from changes (Design F). The focus stays on its
    /// terminal when panes come or go around it (herdr-app #1392), and Zoom
    /// with it; so does the direction of a tree yebisu cannot draw.
    fn space_tabs(&self, view: &SpaceView, workspace: &Workspace) -> Vec<Tab> {
        let Some(Taken::Readable { live, .. }) = &self.taken else {
            return Vec::new();
        };
        view.tabs
            .iter()
            .enumerate()
            .filter_map(|(index, doc)| {
                let alive = |terminals: Vec<&String>| {
                    let ids = terminals.into_iter().cloned();
                    ids.filter_map(|address| TerminalId::new(address).ok())
                        .collect::<Vec<_>>()
                };
                let ids = match &self.shown {
                    Some((tab, address))
                        if *tab == doc.id
                            && live.contains(address)
                            && !self.closed_here.contains(address) =>
                    {
                        let mut own = doc.terminals.iter();
                        alive(own.find(|own| *own == address).into_iter().collect())
                    }
                    _ => alive(self.shown_terminals(doc).collect()),
                };
                // A tab of panes only the computer shows is still a tab.
                if doc.id.is_empty() || (ids.is_empty() && doc.blocks.others.is_empty()) {
                    return None;
                }
                let drawn = workspace.tabs.iter().find(|tab| tab.id == doc.id);
                let left = workspace.doc_panes.kept(&doc.id);
                let kept = drawn.map(|tab| &tab.layout).or(left.as_ref());
                let layout = drawn_layout(doc, ids, kept, live);
                let lead = layout.ids.get(layout.active).map(TerminalId::as_str);
                Some(Tab {
                    id: doc.id.clone(),
                    label: doc_rows::tab_name(doc, index, lead, &self.seen).0,
                    layout,
                })
            })
            .collect()
    }
}

/// The layout a document tab draws from its live terminals `ids`.
fn drawn_layout(
    doc: &TabView,
    ids: Vec<TerminalId>,
    kept: Option<&Saved>,
    live: &HashSet<String>,
) -> Saved {
    let tree = doc
        .tree
        .as_ref()
        .and_then(|tree| tree.retain(|terminal| live.contains(terminal)))
        .filter(|tree| {
            tree.terminals()
                .into_iter()
                .eq(ids.iter().map(TerminalId::as_str))
        });
    let vertical = match (doc.drawable, &tree) {
        (Drawable::Two { vertical }, _) => vertical,
        (_, Some(Node::Split { axis, .. })) => axis.vertical(),
        _ => kept.is_some_and(|saved| saved.vertical),
    };
    let protected = doc.drawable == Drawable::Not || !doc.writable;
    let focused = kept
        .and_then(|saved| saved.ids.get(saved.active))
        .and_then(|focused| ids.iter().position(|id| id == focused));
    // Its terminal left the tab: the pane now in its place.
    let nearest = || kept.map_or(0, |saved| saved.active.min(ids.len().saturating_sub(1)));
    Saved {
        active: focused.unwrap_or_else(nearest),
        zoomed: kept.is_some_and(|saved| saved.zoomed) && focused.is_some() && ids.len() > 1,
        tree: tree.filter(|_| !protected && ids.len() > 1),
        protected,
        ids,
        vertical,
        watched: None,
    }
}

/// A created space not in this read keeps waiting while the document is
/// readable; an unreadable one cannot have it.
fn pending_again(pending: Option<String>, taken: &Option<Taken>) -> Option<String> {
    pending.filter(|_| matches!(taken, Some(Taken::Readable { .. })))
}

fn id(prefix: &str) -> crate::Result<String> {
    new_id(prefix).map_err(|error| crate::Error::Ssh(error.to_string()))
}

/// The labels the official app gives its own terminals (Design C), so it
/// takes this one into the same space and tab even before the write lands.
fn labels<'a>(space: &'a str, tab: &'a str) -> BTreeMap<&'static str, &'a str> {
    BTreeMap::from([
        ("herdr.space", space),
        ("herdr.tab", tab),
        ("herdr.seen", "0"),
    ])
}

fn run<'a>(
    backend: &CoreBackend,
    (space, tab): (&'a str, &'a str),
    run: Run<'a>,
) -> crate::Result<sheprd_core_client::wire::Terminal> {
    let labels = labels(space, tab);
    folder::run(backend, &Run { labels, ..run })
}

/// The drawn tab's id and panes, to tell whether it must attach again.
pub(super) fn drawn(workspace: &Workspace) -> Option<(String, Vec<String>)> {
    let tab = workspace.tabs.get(workspace.active)?;
    let ids = tab.layout.ids.iter().map(|id| id.as_str().to_owned());
    Some((tab.id.clone(), ids.collect()))
}

/// How the drawn tab's panes share the frame: its tree, or one pane alone.
/// Panes that stay in the same order can still be given other sizes by
/// another app (herdr-app #1696).
pub(super) fn arranged(workspace: &Workspace) -> Option<(Option<Node>, bool, bool)> {
    let layout = &workspace.tabs.get(workspace.active)?.layout;
    Some((layout.layout(), layout.zoomed, layout.protected))
}
