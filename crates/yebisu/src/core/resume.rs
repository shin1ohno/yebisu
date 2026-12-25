//! Agents that a restart of the host ended (herdr-app #1568). herdr-core
//! brings a kept terminal back as a shell with the reason
//! `stopped_by_restart` and says nothing of what ran in it. The iPad
//! remembers the agent each terminal had and its folder, through a relaunch
//! too, and offers to go on; only the user's press types anything.
use super::running::runs_program;
use crate::shell::herdr2_frame::session::one_line;
use serde_json::{Value, json};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::collections::BTreeMap;

const RESTARTED: &str = "stopped_by_restart";
/// What a folder typed for the user may hold beside letters and digits. The
/// host names the folder and its shell is not known: a quote, a dollar sign
/// or a backslash at the end can end the quotes of one shell or another.
const PLAIN: &str = " -_./\\:@+,~";
/// The most agents remembered, and the longest folder: the layout file has
/// a byte bound.
const MOST: usize = 32;
const LONGEST: usize = 256;

/// The programs that go on with a folder's last conversation, and how.
const KNOWN: [(&str, &str); 3] = [
    ("claude", "claude --continue"),
    ("codex", "codex resume --last"),
    ("opencode", "opencode --continue"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Agent {
    app: String,
    folder: String,
    pid: Option<i32>,
}

/// The agent each terminal had when it was last listed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Agents(BTreeMap<String, Agent>);

/// An agent that ran in a terminal until the host restarted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) app: String,
    pub(crate) folder: String,
    /// What goes on with it, typed into the terminal's shell and shown whole
    /// before; `None` for a program yebisu does not know and for a folder
    /// that is not safe to type.
    pub(crate) command: Option<String>,
}

/// Where the program in front is, else where the terminal began.
fn folder(terminal: &Terminal) -> &str {
    let front = terminal.foreground.as_ref().map(|front| front.cwd.as_str());
    front
        .filter(|folder| !folder.is_empty())
        .unwrap_or(&terminal.cwd)
}

impl Agents {
    /// Takes a whole list: the agents that run now are remembered, one that
    /// ended by itself is forgotten, and one a restart ended is offered
    /// while its shell runs nothing else.
    pub(super) fn take(&mut self, terminals: &[Terminal]) -> BTreeMap<String, Offer> {
        let before = std::mem::take(&mut self.0);
        let mut offers = BTreeMap::new();
        let live = terminals.iter().filter(|t| t.state == TerminalState::Live);
        for terminal in live {
            let app = terminal.status.as_ref().map(|status| one_line(&status.app));
            let kept = match app.filter(|app| !app.is_empty()) {
                Some(app) => Some(Agent {
                    app,
                    folder: Some(folder(terminal))
                        .filter(|folder| folder.len() <= LONGEST)
                        .unwrap_or_default()
                        .to_owned(),
                    pid: terminal.pid,
                }),
                None => before
                    .get(&terminal.address)
                    .filter(|agent| {
                        let restarted = terminal.reason.as_deref() == Some(RESTARTED);
                        let idle = !runs_program(terminal);
                        restarted && idle && terminal.pid != agent.pid
                    })
                    .cloned()
                    .inspect(|agent| {
                        offers.insert(terminal.address.clone(), agent.offer(folder(terminal)));
                    }),
            };
            if let Some(kept) = kept.filter(|_| self.0.len() < MOST) {
                self.0.insert(terminal.address.clone(), kept);
            }
        }
        offers
    }

    /// Adds what an earlier connection remembered.
    pub(super) fn merge(&mut self, saved: &Self) {
        for (address, agent) in &saved.0 {
            if self.0.len() < MOST {
                let known = self.0.entry(address.clone());
                known.or_insert_with(|| agent.clone());
            }
        }
    }

    pub(super) fn forget(&mut self, address: &str) {
        self.0.remove(address);
    }

    pub(super) fn json(&self) -> Value {
        let agents = self.0.iter().map(|(address, agent)| {
            let kept = json!({"app": agent.app, "folder": agent.folder, "pid": agent.pid});
            (address.clone(), kept)
        });
        Value::Object(agents.collect())
    }

    /// `"agents"` of the layout file; what is not understood is left out.
    pub(super) fn read(value: &Value) -> Self {
        let agents = value["agents"].as_object().into_iter().flatten();
        let agents = agents.filter_map(|(address, kept)| {
            let agent = Agent {
                app: kept["app"].as_str().map(one_line)?,
                folder: kept["folder"].as_str()?.to_owned(),
                pid: kept["pid"].as_i64().and_then(|pid| pid.try_into().ok()),
            };
            Some((address.clone(), agent))
        });
        Self(agents.take(MOST).collect())
    }
}

impl Agent {
    /// The offer in a shell that is in `here`.
    fn offer(&self, here: &str) -> Offer {
        let known = KNOWN.iter().find(|(app, _)| *app == self.app);
        let plain = |c: char| c.is_alphanumeric() || PLAIN.contains(c);
        let typed = self.folder.chars().all(plain) && !self.folder.ends_with('\\');
        let command = known.and_then(|(_, command)| {
            if self.folder == here || self.folder.is_empty() {
                return Some((*command).to_owned());
            }
            let folder = super::line(std::slice::from_ref(&self.folder));
            typed.then(|| format!("cd -- {folder} && {command}"))
        });
        Offer {
            app: self.app.clone(),
            folder: one_line(&self.folder),
            command,
        }
    }
}

#[cfg(test)]
#[path = "resume_tests.rs"]
mod tests;
