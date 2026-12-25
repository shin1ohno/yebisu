//! Agents that ended with their host (herdr-app issue 429). When the machine
//! or its core starts again, a kept terminal comes back as a shell in its
//! folder, with no sign of the agent that ran in it. yebisu remembers which
//! one it was, also on disk, and can type the command that resumes it: the
//! same session when its command line named one, else the agent's own list to
//! choose from, never "the last one". It never presses Return.
use super::super::{running::agents, store};
use crate::shell::sidebar::agent_icon::AgentIcon;
use serde_json::{Value, json};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{collections::BTreeMap, path::PathBuf};

/// Most terminals remembered in one session.
const MOST: usize = 256;
/// The longest folder and session id kept, in bytes.
const LONGEST: usize = 1024;

/// An agent as it ran in a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Agent {
    pub(crate) kind: AgentIcon,
    pub(crate) folder: String,
    pub(crate) session: Option<String>,
    /// The terminal's own process, which is another one after a restart.
    pid: i32,
}

impl Agent {
    fn of(terminal: &Terminal) -> Option<Self> {
        let (kind, argv) = agents::running(terminal)?;
        Some(Self {
            kind,
            folder: terminal.cwd.clone(),
            session: session(kind, &argv),
            pid: terminal.pid?,
        })
        .filter(|agent| agent.folder.len() <= LONGEST)
    }

    /// The command line that resumes it; `None` for an agent whose way to do
    /// that is not known here.
    pub(crate) fn resume(&self) -> Option<String> {
        let id = self.session.as_deref();
        Some(match (self.kind, id) {
            (AgentIcon::Claude, Some(id)) => format!("claude --resume {id}"),
            (AgentIcon::Claude, None) => "claude --resume".into(),
            (AgentIcon::Codex, Some(id)) => format!("codex resume {id}"),
            (AgentIcon::Codex, None) => "codex resume".into(),
            (AgentIcon::Pi, Some(id)) => format!("pi --session {id}"),
            (AgentIcon::Pi, None) => "pi --resume".into(),
            _ => return None,
        })
    }

    fn write(&self) -> Value {
        json!({"kind": self.kind.label(), "folder": self.folder, "session": self.session,
            "pid": self.pid})
    }

    fn read(value: &Value) -> Option<Self> {
        let kind = AgentIcon::from_identity(value["kind"].as_str());
        let session = value["session"].as_str().map(str::to_owned);
        Some(Self {
            kind,
            folder: value["folder"].as_str()?.to_owned(),
            session: session.filter(|id| plain(id)),
            pid: i32::try_from(value["pid"].as_i64()?).ok()?,
        })
    }
}

/// The session that the command line `argv` of `kind` names.
fn session(kind: AgentIcon, argv: &[String]) -> Option<String> {
    let options: &[&str] = match kind {
        AgentIcon::Claude => &["--resume", "-r", "--session-id"],
        AgentIcon::Codex => &["resume"],
        AgentIcon::Pi => &["--session"],
        _ => return None,
    };
    let mut args = argv.iter().skip(1).map(String::as_str);
    while let Some(arg) = args.next() {
        let inline = arg.split_once('=');
        let id = match inline {
            Some((option, id)) if options.contains(&option) => Some(id),
            None if options.contains(&arg) => args.next(),
            _ => continue,
        };
        return id.filter(|id| plain(id)).map(str::to_owned);
    }
    None
}

/// Whether `id` is a word that a shell takes as it is. The host sent it, and
/// it is typed into a shell.
fn plain(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= LONGEST
        && !id.starts_with(['-', '~'])
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// Where a session's memory is on disk: the store's root, the host and the
/// core's id, which a restart keeps.
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub(super) root: Option<PathBuf>,
    pub(super) host: String,
    pub(super) core: String,
}

#[derive(Debug, Default)]
pub(super) struct Memory {
    place: Option<Place>,
    running: BTreeMap<String, Agent>,
    lost: BTreeMap<String, Agent>,
}

impl Memory {
    /// What was remembered before, from the disk. Blocking.
    pub(super) fn load(place: Place) -> Self {
        let file = store::load_agents(place.root.as_deref(), &place.host)
            .inspect_err(|error| tracing::warn!(%error, "Read the remembered agents"))
            .unwrap_or_default();
        let part = |name: &str| {
            file[&place.core][name]
                .as_object()
                .into_iter()
                .flatten()
                .take(MOST)
                .filter_map(|(address, agent)| Some((address.clone(), Agent::read(agent)?)))
                .collect()
        };
        Self {
            running: part("running"),
            lost: part("lost"),
            place: Some(place),
        }
    }

    /// Takes one list. A terminal that is missing from it may be on its way
    /// back, so nothing is forgotten for that. Blocking when it changed.
    pub(super) fn note(&mut self, terminals: &[Terminal]) {
        let mut changed = false;
        for terminal in terminals {
            if terminal.state != TerminalState::Live {
                continue;
            }
            let address = &terminal.address;
            if let Some(agent) = Agent::of(terminal) {
                changed |= self.lost.remove(address).is_some();
                if self.running.get(address) != Some(&agent) {
                    self.running.insert(address.clone(), agent);
                    changed = true;
                }
            } else if terminal.foreground.is_some()
                && let Some(agent) = self.running.remove(address)
            {
                changed = true;
                // The same process: the person ended the agent, not the host.
                if terminal.pid.is_some_and(|pid| pid != agent.pid) && terminal.cwd == agent.folder
                {
                    self.lost.insert(address.clone(), agent);
                }
            }
        }
        for part in [&mut self.running, &mut self.lost] {
            while part.len() > MOST {
                part.pop_first();
            }
        }
        if changed {
            self.save();
        }
    }

    /// The agent to offer in the terminal `address`.
    pub(super) fn lost(&self, address: &str) -> Option<Agent> {
        self.lost.get(address).cloned()
    }

    fn save(&self) {
        let Some(place) = &self.place else {
            return;
        };
        let part = |agents: &BTreeMap<String, Agent>| {
            let agents = agents.iter();
            let agents = agents.map(|(address, agent)| (address.clone(), agent.write()));
            Value::Object(agents.collect())
        };
        let value = json!({"running": part(&self.running), "lost": part(&self.lost)});
        let saved = store::save_agents(place.root.as_deref(), &place.host, &place.core, value);
        if let Err(error) = saved {
            tracing::warn!(%error, "Remember the agents of a host");
        }
    }
}
