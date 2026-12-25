//! What installing did, and what is in the settings right now.

use serde::Serialize;
use std::{fmt, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "result")]
pub enum Outcome {
    Unchanged,
    /// `backup` is where the file as it was before the first change now is.
    Changed {
        backup: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Installed,
    Missing,
    /// There is an entry of this program, but another one than now belongs there.
    Outdated,
}

/// What is in the file right now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    pub settings: PathBuf,
    pub events: Vec<(&'static str, State)>,
    /// Entries of this program under events it does not use (any more).
    pub strays: usize,
    pub program: PathBuf,
    /// False: the entries do nothing, silently.
    pub program_found: bool,
    /// The owner switched off all hooks in this file.
    pub hooks_disabled: bool,
}

impl Status {
    pub fn complete(&self) -> bool {
        self.strays == 0
            && self
                .events
                .iter()
                .all(|(_, state)| *state == State::Installed)
    }

    /// Whether questions can arrive this way.
    pub fn working(&self) -> bool {
        self.complete() && self.program_found && !self.hooks_disabled
    }
}

impl fmt::Display for Status {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(out, "settings  {}", self.settings.display())?;
        let found = if self.program_found { "" } else { " (missing)" };
        writeln!(out, "program   {}{found}", self.program.display())?;
        for (event, state) in &self.events {
            let state = match state {
                State::Installed => "installed",
                State::Missing => "missing",
                State::Outdated => "outdated",
            };
            writeln!(out, "{state:<9} {event}")?;
        }
        if self.strays > 0 {
            writeln!(out, "outdated  {} entries under other events", self.strays)?;
        }
        if self.hooks_disabled {
            writeln!(out, "All hooks are switched off by disableAllHooks.")?;
        }
        Ok(())
    }
}
