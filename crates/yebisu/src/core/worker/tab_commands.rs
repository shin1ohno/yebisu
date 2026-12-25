//! Existing tab commands kept separate from the worker loop.
use super::{Active, DocTabs, ListedTerminal, Workspace, failure, label, new_tab, spawn_tab};
use crate::core::{
    Command, Observations, SessionInfo, TabInfo, folder, sort_sessions, store,
    tab_program::TabProgram,
};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::Size;
use sheprd_core_client::CoreBackend;
use sheprd_core_client::wire::TerminalState;
use std::path::Path;

/// What the new tab of `command` runs.
pub(super) fn program(command: &Command) -> TabProgram {
    match command {
        Command::RunTab(program) => program.clone(),
        _ => TabProgram::default(),
    }
}

/// A new tab, or `Err` with what the core said when it started no terminal:
/// the tabs are as they were then. A lost link is the outer error.
pub(super) fn create(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    (size, column): (Size, Option<ColumnMetrics>),
    program: &TabProgram,
) -> crate::Result<Result<Active, String>> {
    let folder = folder::in_use(backend, workspace, None);
    let tab = match spawn_tab(backend, folder.as_deref(), program) {
        Ok(tab) => tab,
        Err(error) if failure::one_request(&error) => return Ok(Err(failure::said(&error))),
        Err(error) => return Err(error),
    };
    let id = tab.id.clone();
    doc.opened(&id, workspace);
    workspace.tabs.push(tab);
    let place = workspace.tabs.len() - 1;
    workspace.active = place;
    let active = Active::attach(backend, workspace, size, column)?;
    if workspace.tabs.iter().any(|tab| tab.id == id) {
        return Ok(Ok(active));
    }
    // It ended before it was drawn: back to the tab it was opened from.
    drop(active);
    doc.closed(&id, place, workspace);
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
    doc: &mut DocTabs,
    active: &mut Active,
    address: &str,
    size: Size,
    column: Option<ColumnMetrics>,
) -> crate::Result<bool> {
    // Asked before anything moves: what is drawn stays attached otherwise.
    let available = if locate(workspace, address).is_some() || doc.holds(address) {
        Vec::new()
    } else {
        let listed = backend.core().list(false)?.terminals;
        if !listed.iter().any(|info| runs(info, address)) {
            return Ok(false);
        }
        listed
    };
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

fn runs(info: &ListedTerminal, address: &str) -> bool {
    info.address == address && info.state == TerminalState::Live
}

/// Why a look at an agent stays (`shell/peek.rs`).
pub(super) const BACK_ENDED: &str = "The earlier terminal has ended";

/// Drops the drawn tab of `address` alone, whose terminal runs on, and
/// focuses `back`, or the tab beside it when `back` has ended. The only tab
/// stays: there is nothing else to draw.
pub(super) fn leave(
    backend: &CoreBackend,
    (workspace, doc, active): (&mut Workspace, &mut DocTabs, &mut Active),
    (address, back): (&str, &str),
    (size, column): (Size, Option<ColumnMetrics>),
) -> crate::Result<bool> {
    let drawn = workspace.tabs.get(workspace.active);
    if !drawn.is_some_and(|tab| matches!(tab.layout.ids.as_slice(), [id] if id.as_str() == address))
    {
        return Ok(false);
    }
    let at = workspace.active;
    let tab = workspace.tabs.remove(at);
    // No tab is drawn, so the next one is attached whatever its place is.
    workspace.active = workspace.tabs.len();
    if focus_address(backend, workspace, doc, active, back, size, column)? {
        return Ok(true);
    }
    if workspace.tabs.is_empty() {
        workspace.active = 0;
        workspace.tabs.push(tab);
        return Ok(false);
    }
    workspace.active = at.min(workspace.tabs.len() - 1);
    *active = Active::attach(backend, workspace, size, column)?;
    doc.note_tab(workspace);
    Ok(true)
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
                    .map(crate::core::running::agents::seen)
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
            })
            .collect(),
    }
}
