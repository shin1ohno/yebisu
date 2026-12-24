//! The end of a long command in a Herdr 2 terminal (herdr-app #749).
//!
//! The core tells no exit; the list yebisu reads every second names each
//! terminal's foreground program. One that was there and then gave way to
//! the shell has ended. Only two lists of one connection are compared, so a
//! reconnect never tells of an old command, and a terminal with an agent's
//! status is left to the agent's own news.
use super::{
    Session,
    running::{is_shell, program_name},
    status::StatusMailbox,
};
use sheprd_core_client::wire::{Foreground, Terminal, TerminalState};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::PoisonError,
    time::{Duration, Instant},
};

/// A command shorter than this is one the person waits for.
pub(crate) const LONG: Duration = Duration::from_secs(10);
/// Most ended commands kept until the app reads them.
const MOST: usize = 32;

/// A long command that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finished {
    pub(crate) address: String,
    /// The program's name: host text.
    pub(crate) program: String,
}

/// Whether the terminal's own shell waits for a command. A script that a
/// shell runs is a command: it has another process and an argument.
fn at_prompt(terminal: &Terminal, foreground: &Foreground, name: &str) -> bool {
    let options_only = |argv: &[String]| {
        let mut rest = argv.iter().skip(1);
        rest.all(|arg| arg.starts_with('-') && arg != "-c")
    };
    is_shell(name) && (terminal.pid == Some(foreground.pid) || options_only(&foreground.argv))
}

/// What runs in each terminal, since when.
#[derive(Default)]
pub(crate) struct Commands {
    running: BTreeMap<String, (String, Instant)>,
    ended: VecDeque<Finished>,
}

impl Commands {
    /// Takes one list, read at `now`.
    pub(super) fn observe(&mut self, terminals: &[Terminal], now: Instant) {
        let before = std::mem::take(&mut self.running);
        for terminal in terminals {
            if terminal.state != TerminalState::Live || terminal.status.is_some() {
                continue;
            }
            let was = before.get(&terminal.address);
            let foreground = terminal.foreground.as_ref();
            let Some((foreground, name)) = foreground.and_then(|f| Some((f, program_name(f)?)))
            else {
                // The core did not say this time.
                if let Some(was) = was {
                    self.running.insert(terminal.address.clone(), was.clone());
                }
                continue;
            };
            if !at_prompt(terminal, foreground, name) {
                // A step of the same command keeps its start.
                let since = was.map_or(now, |(_, since)| *since);
                let entry = (name.to_owned(), since);
                self.running.insert(terminal.address.clone(), entry);
            } else if let Some((program, since)) = was
                && now.saturating_duration_since(*since) >= LONG
            {
                if self.ended.len() >= MOST {
                    self.ended.pop_front();
                }
                self.ended.push_back(Finished {
                    address: terminal.address.clone(),
                    program: program.clone(),
                });
            }
        }
    }

    pub(super) fn take(&mut self) -> Vec<Finished> {
        self.ended.drain(..).collect()
    }
}

impl StatusMailbox {
    pub(super) fn note_commands(&self, terminals: &[Terminal]) {
        let mut commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        commands.observe(terminals, Instant::now());
    }

    pub(super) fn forget_commands(&self) {
        *self.commands.lock().unwrap_or_else(PoisonError::into_inner) = Commands::default();
    }

    #[cfg(test)]
    pub(crate) fn publish_command(&self, address: &str, program: &str) {
        let mut commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        commands.ended.push_back(Finished {
            address: address.into(),
            program: program.into(),
        });
    }
}

impl Session {
    /// The long commands that ended since the last call; none while the
    /// poll writes them, which the next call gets.
    pub(crate) fn take_finished(&self) -> Vec<Finished> {
        let commands = self.statuses.commands.try_lock();
        commands.map_or_else(|_| Vec::new(), |mut commands| commands.take())
    }
}

#[cfg(test)]
#[path = "finished_tests.rs"]
mod tests;
