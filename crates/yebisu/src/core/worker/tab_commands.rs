//! Existing tab commands kept separate from the worker loop.
use super::{Active, DocTabs, ListedTerminal, Workspace, label, new_tab, spawn_tab};
use crate::shell::single_pane::ColumnMetrics;
use sheprd_backend::Size;
use sheprd_core_client::CoreBackend;
use sheprd_core_client::wire::TerminalState;

pub(super) fn create(
    backend: &CoreBackend,
    workspace: &mut Workspace,
    size: Size,
    column: Option<ColumnMetrics>,
) -> crate::Result<Active> {
    workspace.tabs.push(spawn_tab(backend)?);
    workspace.active = workspace.tabs.len() - 1;
    Active::attach(backend, workspace, size, column)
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
    address: &str,
    size: Size,
    column: Option<ColumnMetrics>,
) -> crate::Result<bool> {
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
        let available = backend.core().list(false)?.terminals;
        if !focus_existing_or_create(workspace, address, &available) {
            return Ok(false);
        }
        *active = Active::attach(backend, workspace, size, column)?;
    }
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
            .ids
            .retain(|id| available.iter().any(|info| info.address == id.as_str()));
        tab.layout.active = tab
            .layout
            .ids
            .iter()
            .position(|id| Some(id) == focus.as_ref())
            .map_or(0, |value| value);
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
        .map_or(0, |value| value);
}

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
