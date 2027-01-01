//! Existing tab commands kept separate from the worker loop.
use super::{Active, DocTabs, ListedTerminal, Workspace, failure, label, new_tab, spawn_tab};
use crate::core::{
    Command, Observations, SessionInfo, TabInfo, herdr_doc::Intent, herdr_doc_sync::DocWriter,
    sort_sessions, start::Start, status::StatusMailbox, store,
};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::Size;
use sheprd_core_client::CoreBackend;
use sheprd_core_client::wire::TerminalState;
use std::path::Path;

/// New space, Rename Space, Close Space or Rename Tab: a change of the
/// `herdr-app` document, drawn once a read after the write has it. `listing`
/// keeps why a New space was refused, for the sheet that asked.
pub(super) fn in_document(
    command: Command,
    backend: &CoreBackend,
    (doc, writer): (&mut DocTabs, Option<&DocWriter>),
    listing: &StatusMailbox,
    workspace: &mut Workspace,
) -> crate::Result<()> {
    let (ticket, folder) = match command {
        Command::NewDocSpace(ticket) => (ticket, None),
        Command::NewDocSpaceIn(ticket, folder) => (ticket, Some(folder)),
        Command::RenameSpace { id, name } => {
            return doc.rename(writer, Intent::RenameSpace { id, name });
        }
        Command::CloseDocSpace(id) => return doc.close_space(backend, writer, &id),
        Command::RenameTab { id, name } => {
            return doc.rename(writer, Intent::RenameTab { id, name });
        }
        _ => return Ok(()),
    };
    doc.new_space(ticket, backend, writer, workspace, folder.as_deref())
        .inspect_err(|error| listing.refuse_space(doc.asks, &error.to_string()))
}

/// Starts the terminal of a new tab, which is the active one then, without
/// attaching it: its id, or what the core said when it started none.
pub(super) fn start(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    start: &Start,
) -> crate::Result<Result<String, String>> {
    let folder = doc.folder(backend, workspace);
    let tab = match spawn_tab(backend, folder.as_deref(), start, &doc.variables()) {
        Ok(tab) => tab,
        Err(error) if failure::one_request(&error) => return Ok(Err(failure::said(&error))),
        Err(error) => return Err(error),
    };
    // Beside a terminal in no space, a new tab is one of the iPad's own.
    if doc.drawing_space() {
        doc.select(None, workspace);
    }
    let id = tab.id.clone();
    doc.opened(&id, workspace);
    workspace.tabs.push(tab);
    workspace.active = workspace.tabs.len() - 1;
    Ok(Ok(id))
}

/// A new tab, or `Err` with what the core said when it started no terminal:
/// the tabs are as they were then. A lost link is the outer error.
pub(super) fn create(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    (size, column): (Size, Option<ColumnMetrics>),
    with: &Start,
) -> crate::Result<Result<Active, String>> {
    let unplaced = doc.drawing_space();
    let id = match start(backend, workspace, doc, with)? {
        Ok(id) => id,
        Err(said) => return Ok(Err(said)),
    };
    let place = workspace.active;
    let active = Active::attach(backend, workspace, size, column)?;
    if workspace.tabs.iter().any(|tab| tab.id == id) {
        return Ok(Ok(active));
    }
    // It ended before it was drawn: back to the tab it was opened from.
    drop(active);
    doc.closed(&id, place, workspace);
    if unplaced {
        doc.select(Some(crate::core::UNPLACED.into()), workspace);
    }
    Active::attach(backend, workspace, size, column).map(Ok)
}

pub(super) fn select(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    id: &str,
    size: Size,
    column: Option<ColumnMetrics>,
) -> crate::Result<Option<Active>> {
    let Some(index) = workspace.tabs.iter().position(|tab| tab.id == id) else {
        return Ok(None);
    };
    if index == workspace.active {
        return Ok(None);
    }
    workspace.active = index;
    doc.note_tab(workspace);
    Ok(Some(Active::attach(backend, workspace, size, column)?))
}

/// Draws `address` in its tab, or in a new tab of the iPad's own. False,
/// with the drawn tab as it was, when the terminal does not run any more.
pub(super) fn focus_address(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    (doc, writer): (&mut DocTabs, Option<&DocWriter>),
    active: &mut Active,
    address: &str,
    size: Size,
    column: Option<ColumnMetrics>,
) -> crate::Result<bool> {
    // Asked before anything moves: what is drawn stays attached otherwise.
    let placed = !doc.is_unplaced(address);
    let available = if placed && (locate(workspace, address).is_some() || doc.holds(address)) {
        Vec::new()
    } else {
        let listed = backend.core().list(false)?.terminals;
        if !listed.iter().any(|info| runs(info, address)) {
            return Ok(false);
        }
        listed
    };
    // In no tab: one beside the terminal that started it, when that has one.
    if !available.is_empty() && doc.adopt(writer, address, &available, workspace) {
        *active = Active::attach(backend, workspace, size, column)?;
        return Ok(true);
    }
    let switched = doc.focus(address, workspace);
    if let Some((tab, pane)) = locate(workspace, address) {
        if switched || tab != workspace.active {
            workspace.active = tab;
            workspace.tabs[tab].layout.active = pane;
            *active = Active::attach(backend, workspace, size, column)?;
        } else {
            let saved = &mut workspace.tabs[tab].layout;
            active.focus(saved, pane)?;
        }
    } else {
        // What was drawn has moved away: attach what is drawn now either way.
        if !focus_existing_or_create(workspace, address, &available) && !switched {
            return Ok(false);
        }
        *active = Active::attach(backend, workspace, size, column)?;
    }
    doc.note_tab(workspace);
    Ok(true)
}

/// `focus_address` for a session that starts on `address`, before anything
/// is attached.
pub(super) fn focus_first(
    workspace: &mut Workspace,
    (doc, writer): (&mut DocTabs, Option<&DocWriter>),
    address: &str,
    available: &[ListedTerminal],
) -> crate::Result<()> {
    if (doc.is_unplaced(address) || locate(workspace, address).is_none() && !doc.holds(address))
        && available.iter().any(|info| runs(info, address))
        && doc.adopt(writer, address, available, workspace)
    {
        return Ok(());
    }
    doc.focus(address, workspace);
    if !focus_existing_or_create(workspace, address, available) {
        return Err(crate::Error::Ssh(super::TERMINAL_GONE.into()));
    }
    Ok(())
}

fn runs(info: &ListedTerminal, address: &str) -> bool {
    info.address == address && info.state == TerminalState::Live
}

pub(super) fn reconcile(workspace: &mut Workspace, available: &[ListedTerminal]) {
    let active = workspace
        .tabs
        .get(workspace.active)
        .map(|tab| tab.id.clone());
    for tab in &mut workspace.tabs {
        let focus = tab.layout.ids.get(tab.layout.active).cloned();
        tab.layout
            .retain(|id| available.iter().any(|info| info.address == id.as_str()));
        tab.layout.active = tab
            .layout
            .ids
            .iter()
            .position(|id| Some(id) == focus.as_ref())
            .unwrap_or(0);
        if let Some(info) = available.iter().find(|info| {
            tab.layout
                .ids
                .first()
                .is_some_and(|id| id.as_str() == info.address)
        }) {
            tab.label = label(info);
        }
    }
    workspace.tabs.retain(|tab| !tab.layout.ids.is_empty());
    workspace.active = workspace
        .tabs
        .iter()
        .position(|tab| Some(&tab.id) == active.as_ref())
        .unwrap_or(0);
}

/// `reconcile`, then a tab for each live terminal of this core that has
/// none. Another machine's terminal gets a tab only when one is opened.
pub(super) fn reconcile_live(workspace: &mut Workspace, available: &[ListedTerminal]) {
    reconcile(workspace, available);
    let mut seen = workspace
        .tabs
        .iter()
        .flat_map(|tab| tab.layout.ids.iter().map(|id| id.as_str().to_owned()))
        .collect::<std::collections::HashSet<_>>();
    for info in available {
        if info.state == TerminalState::Live
            && !seen.contains(&info.address)
            && crate::core::other_machine(&info.address).is_none()
            && let Ok(mut tab) = new_tab(info)
        {
            // The first pane of a surviving split may have exited. Never reuse
            // the split's stored tab id for an independently discovered pane.
            while workspace.tabs.iter().any(|existing| existing.id == tab.id) {
                tab.id.push('+');
            }
            seen.insert(info.address.clone());
            workspace.tabs.push(tab);
        }
    }
}

/// `reconcile_live` for a session that starts. While the document could not
/// be read (`unread`), nothing says which terminals are in no space on
/// purpose: the tabs made here are a guess the first answer settles.
pub(super) fn reconcile_first(
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    available: &[ListedTerminal],
    unread: bool,
) {
    reconcile(workspace, available);
    let known = workspace.tabs.len();
    reconcile_live(workspace, available);
    if unread {
        let new = workspace.tabs.iter().skip(known);
        let new = new.flat_map(|tab| tab.layout.ids.iter().map(|id| id.as_str().to_owned()));
        doc.guess(new.collect());
    }
}

fn locate(workspace: &Workspace, address: &str) -> Option<(usize, usize)> {
    workspace.tabs.iter().enumerate().find_map(|(tab, value)| {
        value
            .layout
            .ids
            .iter()
            .position(|id| id.as_str() == address)
            .map(|pane| (tab, pane))
    })
}

pub(super) fn focus_existing_or_create(
    workspace: &mut Workspace,
    address: &str,
    available: &[ListedTerminal],
) -> bool {
    if let Some((tab, pane)) = locate(workspace, address) {
        workspace.active = tab;
        workspace.tabs[tab].layout.active = pane;
        return true;
    }
    let Some(info) = available.iter().find(|info| runs(info, address)) else {
        if available.iter().any(|info| info.address == address) {
            tracing::warn!(%address, "Herdr 2 terminal is no longer running");
        }
        return false;
    };
    let Ok(tab) = new_tab(info) else { return false };
    // If the status poll saw a terminal disappear between list and attach,
    // the worker reports the backend error and keeps the old saved layout.
    workspace.tabs.push(tab);
    workspace.active = workspace.tabs.len() - 1;
    true
}

pub(in crate::core) fn catalog_sessions(
    root: Option<&Path>,
    host: &str,
    mut observed: Observations,
) -> crate::Result<Vec<SessionInfo>> {
    let mut names = store::sessions(root, host)?;
    names.extend(observed.keys().cloned());
    names.sort();
    names.dedup();
    let mut rows = names
        .into_iter()
        .map(|name| {
            let mut saved = store::load_workspace(root, host, &name)
                .inspect_err(|error| tracing::warn!(%error, %name, "Read Herdr 2 layout"))
                .unwrap_or_default();
            if let Some(Some(row)) = observed.remove(&name) {
                reconcile_live(&mut saved, &row.terminals);
                let statuses = row
                    .terminals
                    .iter()
                    .filter(|terminal| terminal.state == TerminalState::Live)
                    .map(crate::shell::herdr2_frame::CoreStatus::from)
                    .collect();
                let mut session = session_info(name, &saved, true, statuses);
                session.core_id = Some(row.core_id);
                session
            } else {
                session_info(name, &saved, false, Vec::new())
            }
        })
        .collect::<Vec<_>>();
    sort_sessions(&mut rows);
    Ok(rows)
}

pub(super) fn session_info(
    name: String,
    workspace: &Workspace,
    confirmed: bool,
    statuses: Vec<crate::shell::herdr2_frame::CoreStatus>,
) -> SessionInfo {
    SessionInfo {
        name,
        confirmed,
        core_id: None,
        statuses,
        created: workspace.created,
        doc: None,
        tabs: workspace
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| TabInfo {
                id: tab.id.clone(),
                label: tab.label.clone(),
                panes: tab
                    .layout
                    .ids
                    .iter()
                    .map(|id| id.as_str().to_owned())
                    .collect(),
                active: index == workspace.active,
                focused_pane: tab.layout.active,
                vertical: tab.layout.vertical,
                auto_name: false,
                tree: tab.layout.tree.clone(),
                zoomed: tab.layout.zoomed,
                protected: tab.layout.protected,
                blocks: Default::default(),
            })
            .collect(),
    }
}
