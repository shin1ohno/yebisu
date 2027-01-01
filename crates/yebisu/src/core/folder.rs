//! The folder a new Herdr 2 terminal starts in: where the pane in use is
//! now, else where another terminal of its tab or space is, else the space's
//! folder. None known, or refused by herdr-core (the folder is gone), means
//! herdr-core's own default.
use super::{other_machine, seen::Seen};
use sheprd_backend::{Backend as _, Spawn, TerminalInfo};
use sheprd_core_client::{
    CoreBackend, Error as CoreError,
    wire::{Run, Terminal},
};

/// At most this many terminals are asked: each is a round trip.
const MOST: usize = 4;

/// The folder for a terminal opened from the first of `terminals` (the
/// others stand in for it, each once), in a space whose own folder is
/// `space`. `seen` knows where a program that hides its folder was before. A
/// new terminal runs on this core's machine, so a pane in use on another
/// machine means no folder.
pub(super) fn in_use(
    backend: &CoreBackend,
    terminals: &[&str],
    seen: &Seen,
    space: Option<&str>,
) -> Option<String> {
    if terminals
        .first()
        .is_some_and(|pane| other_machine(pane).is_some())
    {
        return None;
    }
    let mut asked = Vec::<&str>::new();
    for terminal in terminals {
        if asked.contains(terminal) || other_machine(terminal).is_some() {
            continue;
        }
        if asked.len() == MOST {
            break;
        }
        asked.push(terminal);
        let now = backend
            .core()
            .get(terminal)
            .inspect_err(|error| tracing::info!(%error, "Herdr 2 folder in use"));
        if let Some(folder) = now.ok().and_then(|now| of(now, seen)) {
            return Some(folder);
        }
    }
    space.filter(|folder| !folder.is_empty()).map(str::to_owned)
}

/// Where the program in the foreground is, else was, else where the terminal
/// began.
pub(super) fn of(terminal: Terminal, seen: &Seen) -> Option<String> {
    let before = seen.folder(&terminal.address).map(str::to_owned);
    let foreground = terminal.foreground.map(|foreground| foreground.cwd);
    foreground
        .filter(|folder| !folder.is_empty())
        .or(before)
        .or(Some(terminal.cwd).filter(|folder| !folder.is_empty()))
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
