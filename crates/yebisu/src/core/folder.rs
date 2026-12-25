//! The folder a new Herdr 2 terminal starts in: where the pane in use is
//! now, else its space's folder. Neither known, or refused by herdr-core
//! (the folder is gone), means herdr-core's own default.
use super::{other_machine, store::Workspace};
use sheprd_backend::{Backend as _, Spawn, TerminalInfo};
use sheprd_core_client::{
    CoreBackend, Error as CoreError,
    wire::{Run, Terminal},
};

/// The folder for a terminal opened from the drawn tab of `workspace`, in a
/// space whose own folder is `space`. A new terminal runs on this core's
/// machine, so a pane of another machine says nothing about it.
pub(super) fn in_use(
    backend: &CoreBackend,
    workspace: &Workspace,
    space: Option<&str>,
) -> Option<String> {
    let layout = workspace.tabs.get(workspace.active).map(|tab| &tab.layout);
    let pane = layout.and_then(|layout| layout.ids.get(layout.active));
    let space = space.filter(|folder| !folder.is_empty()).map(str::to_owned);
    let Some(pane) = pane else { return space };
    if other_machine(pane.as_str()).is_some() {
        return None;
    }
    let now = backend
        .core()
        .get(pane.as_str())
        .inspect_err(|error| tracing::info!(%error, "Herdr 2 folder in use"))
        .ok();
    now.and_then(of).or(space)
}

/// Where the program in the foreground is, else where the terminal began.
fn of(terminal: Terminal) -> Option<String> {
    let foreground = terminal.foreground.map(|foreground| foreground.cwd);
    foreground
        .into_iter()
        .chain([terminal.cwd])
        .find(|folder| !folder.is_empty())
}

/// `terminal.run`, again without the folder when herdr-core refuses it.
pub(super) fn run(backend: &CoreBackend, run: &Run<'_>) -> crate::Result<Terminal> {
    match backend.core().run(run) {
        Err(CoreError::Refused { .. }) if run.cwd.is_some() => Ok(backend.core().run(&Run {
            cwd: None,
            ..run.clone()
        })?),
        result => Ok(result?),
    }
}

/// `run` for a split, which starts its terminal through `Backend::spawn`.
pub(super) fn spawn(backend: &CoreBackend, spawn: &Spawn) -> crate::Result<TerminalInfo> {
    match backend.spawn(spawn) {
        Err(CoreError::Refused { .. }) if spawn.cwd.is_some() => Ok(backend.spawn(&Spawn {
            cwd: None,
            ..spawn.clone()
        })?),
        result => Ok(result?),
    }
}
