//! Existing tab commands kept separate from the worker loop.
use super::{Active, DocTabs, ListedTerminal, Workspace, label, new_tab, panes::Done, spawn_tab};
use crate::core::{Observations, SessionInfo, TabInfo, sort_sessions, store};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::{Backend as _, Size, TerminalId};
use sheprd_core_client::CoreBackend;
use sheprd_core_client::wire::TerminalState;
use std::path::Path;

pub(super) fn create(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    size: Size,
    column: Option<ColumnMetrics>,
) -> crate::Result<Active> {
    let tab = spawn_tab(backend)?;
    let started = tab.layout.ids.clone();
    workspace.tabs.push(tab);
    workspace.active = workspace.tabs.len() - 1;
    Active::attach(backend, workspace, size, column).inspect_err(|_| {
        for id in &started {
            discard(backend, id);
        }
    })
}

/// Ends a terminal that was started for an act the host then refused: no tab
/// holds it, so nobody would find it again.
pub(super) fn discard(backend: &CoreBackend, id: &TerminalId) {
    if !backend.core().is_lost()
        && let Err(error) = backend.kill(id)
    {
        tracing::warn!(%error, "End a Herdr 2 terminal without a tab");
    }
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

pub(super) fn focus_address(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    doc: &mut DocTabs,
    active: &mut Active,
    (address, size, column): (&str, Size, Option<ColumnMetrics>),
) -> crate::Result<Done> {
    let switched = doc.focus(address, workspace);
    if let Some((tab, pane)) = locate(workspace, address) {
        let saved = &mut workspace.tabs[tab].layout;
        if switched || tab != workspace.active {
            saved.active = pane;
            workspace.active = tab;
            *active = Active::attach(backend, workspace, size, column)?;
        } else if saved.active == pane {
            return Ok(Done::Nothing);
        } else {
            active.focus(saved, pane)?;
        }
    } else {
        let available = backend.core().list(false)?.terminals;
        if !focus_existing_or_create(workspace, address, &available) {
            return Ok(Done::Nothing);
        }
        *active = Active::attach(backend, workspace, size, column)?;
    }
    doc.note_tab(workspace);
    Ok(Done::Changed)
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
    let Some(info) = available
        .iter()
        .find(|info| info.address == address && info.state == TerminalState::Live)
    else {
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
            })
            .collect(),
    }
}
