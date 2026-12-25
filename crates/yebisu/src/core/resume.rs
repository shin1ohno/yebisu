//! Agents a host restart ended (issue 288).
//!
//! herdr-core keeps a terminal over a restart, but its program is gone and a
//! new shell runs in its place, so the tab looks alive and does nothing. The
//! status poll sees each terminal's foreground program and process: yebisu
//! remembers which one ran an agent, and when the same terminal comes back
//! under another process with only a shell in it, it offers to continue the
//! agent. It never types by itself, and what it types comes from `Agent`,
//! never from the host.
//!
//! herdr-core's hello names no server process and no boot, so the evidence is
//! the terminal's own process: only a new shell in the terminal changes it.
use super::{running, store};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// How long a list says what a terminal runs. The next one comes a second
/// later; while lists fail or hang, nobody knows that the shell still waits.
const FRESH: Duration = Duration::from_secs(5);

/// The agents that can continue their last conversation in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Agent {
    Claude,
    Codex,
    Copilot,
    OpenCode,
}

impl Agent {
    const ALL: [Self; 4] = [Self::Claude, Self::Codex, Self::Copilot, Self::OpenCode];

    /// The program's name, which is also the stored one.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
            Self::OpenCode => "opencode",
        }
    }

    /// What an accepted offer types, without the Return after it.
    pub(crate) const fn command(self) -> &'static str {
        match self {
            Self::Claude => "claude --continue",
            Self::Codex => "codex resume --last",
            Self::Copilot => "copilot --continue",
            Self::OpenCode => "opencode --continue",
        }
    }

    /// The … menu's row.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Resume claude",
            Self::Codex => "Resume codex",
            Self::Copilot => "Resume copilot",
            Self::OpenCode => "Resume opencode",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.name() == name)
    }
}

/// What a terminal's foreground says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Runs {
    Agent(Agent),
    Shell,
    Other,
    /// No foreground is known: nothing is concluded.
    Unknown,
}

/// Reads the foreground only: a kept terminal's own command line still names
/// the agent it was started with after a shell replaced it.
fn runs(terminal: &Terminal) -> Runs {
    let Some(foreground) = &terminal.foreground else {
        return Runs::Unknown;
    };
    let program = foreground.argv.first().unwrap_or(&foreground.name);
    // An agent written in JavaScript can show its runtime first.
    let script = ["node", "bun"]
        .contains(&running::base(program))
        .then(|| foreground.argv.get(1))
        .flatten();
    let agent = [Some(program), Some(&foreground.name), script]
        .into_iter()
        .flatten()
        .find_map(|name| Agent::named(running::base(name)));
    match agent {
        Some(agent) => Runs::Agent(agent),
        None if program.is_empty() => Runs::Unknown,
        None if running::is_shell(program) => Runs::Shell,
        None => Runs::Other,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    agent: Agent,
    /// The terminal's process while the agent ran in it.
    pid: i32,
    /// The last list no longer showed it. A stopping server ends its programs
    /// one by one, so one list alone forgets nothing.
    doubted: bool,
}

/// What the view shows, apart from the poll's own record so that the UI
/// thread never waits for a file.
#[derive(Debug, Default)]
struct Shown {
    offers: BTreeMap<String, Agent>,
    /// When the list that showed them came.
    listed: Option<Instant>,
    /// Accepted since the last list: not offered again while it starts.
    taken: BTreeSet<String>,
}

#[derive(Clone, Default)]
pub(crate) struct Offers(Arc<Mutex<Shown>>);

impl Offers {
    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The agent the terminal `address` can continue.
    pub(crate) fn get(&self, address: &str) -> Option<Agent> {
        self.at(address, Instant::now())
    }

    fn at(&self, address: &str, now: Instant) -> Option<Agent> {
        let shown = self.lock();
        let listed = shown.listed?;
        let fresh = now.saturating_duration_since(listed) < FRESH;
        shown.offers.get(address).copied().filter(|_| fresh)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().offers.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn publish(&self, address: &str, agent: Agent) {
        let mut shown = self.lock();
        shown.offers.insert(address.to_owned(), agent);
        // It stays, however slowly the test draws.
        shown.listed = Some(Instant::now() + Duration::from_secs(600));
    }

    /// Accepts the offer of `address`: the caller types its command. Only
    /// the first call gets it.
    pub(crate) fn take(&self, address: &str) -> Option<Agent> {
        let mut shown = self.lock();
        let agent = shown.offers.remove(address)?;
        shown.taken.insert(address.to_owned());
        Some(agent)
    }
}

/// Where one connection's record lies.
pub(crate) struct Place {
    pub(crate) root: Option<PathBuf>,
    pub(crate) host: String,
    pub(crate) session: String,
    /// herdr-core's permanent id: another core's terminals are others.
    pub(crate) core: String,
    /// The session stopped: nothing is written after that.
    pub(crate) stop: Arc<AtomicBool>,
}

/// More terminals than this are not remembered.
const MAX_SEEN: usize = 256;

/// The status poll's record of agents, one per connection.
pub(crate) struct Watch {
    place: Place,
    offers: Offers,
    seen: BTreeMap<String, Seen>,
    /// The record as the file has it.
    saved: BTreeMap<String, (Agent, i32)>,
}

impl Watch {
    /// Reads the last connection's record; blocking, for the poll thread.
    pub(crate) fn open(place: Place, offers: Offers) -> Self {
        let saved = store::load_resume(place.root.as_deref(), &place.host, &place.session)
            .filter(|value| value["core"] == place.core.as_str())
            .map(|value| read(&value))
            .unwrap_or_default();
        let seen = saved
            .iter()
            .map(|(address, &(agent, pid))| {
                let seen = Seen {
                    agent,
                    pid,
                    doubted: false,
                };
                (address.clone(), seen)
            })
            .collect();
        Self {
            place,
            offers,
            seen,
            saved,
        }
    }

    /// Takes one list of the live terminals.
    pub(crate) fn observe(&mut self, terminals: &[Terminal]) {
        for address in std::mem::take(&mut self.offers.lock().taken) {
            self.seen.remove(&address);
        }
        let mut offers = BTreeMap::new();
        let mut listed = BTreeSet::new();
        for terminal in terminals {
            let Some(pid) = terminal.pid else { continue };
            let address = &terminal.address;
            listed.insert(address.as_str());
            match (runs(terminal), self.seen.get_mut(address)) {
                (Runs::Agent(agent), _) => {
                    if self.seen.len() < MAX_SEEN || self.seen.contains_key(address) {
                        let seen = Seen {
                            agent,
                            pid,
                            doubted: false,
                        };
                        self.seen.insert(address.clone(), seen);
                    }
                }
                (Runs::Shell, Some(seen)) if seen.pid != pid => {
                    seen.doubted = false;
                    offers.insert(address.clone(), seen.agent);
                }
                // The agent ended by itself, or another program followed it.
                (Runs::Shell | Runs::Other, Some(seen)) => {
                    if seen.doubted {
                        self.seen.remove(address);
                    } else {
                        seen.doubted = true;
                    }
                }
                (Runs::Unknown, _) | (_, None) => {}
            }
        }
        self.seen.retain(|address, seen| {
            let gone = !listed.contains(address.as_str());
            let forget = gone && seen.doubted;
            seen.doubted |= gone;
            !forget
        });
        let mut shown = self.offers.lock();
        // Accepted while this list was read.
        offers.retain(|address, _| !shown.taken.contains(address));
        shown.offers = offers;
        shown.listed = Some(Instant::now());
        drop(shown);
        self.save();
    }

    /// Writes the record when it changed. While another connection holds the
    /// store, or after a failure, the next list tries again.
    fn save(&mut self) {
        let now = self
            .seen
            .iter()
            .map(|(address, seen)| (address.clone(), (seen.agent, seen.pid)))
            .collect::<BTreeMap<_, _>>();
        if now == self.saved {
            return;
        }
        let Ok(_storage) = store::LOCK.try_lock() else {
            return;
        };
        if self.place.stop.load(Ordering::Acquire) {
            return;
        }
        let terminals = now
            .iter()
            .map(|(address, (agent, pid))| {
                let entry = json!({"agent": agent.name(), "pid": pid});
                (address.clone(), entry)
            })
            .collect::<serde_json::Map<_, _>>();
        let value = json!({"core": self.place.core, "terminals": terminals});
        let Place {
            root,
            host,
            session,
            ..
        } = &self.place;
        match store::save_resume(root.as_deref(), host, session, &value) {
            Ok(()) => self.saved = now,
            Err(error) => tracing::warn!(%error, "Herdr 2 agent record"),
        }
    }
}

fn read(value: &Value) -> BTreeMap<String, (Agent, i32)> {
    let Some(terminals) = value["terminals"].as_object() else {
        return BTreeMap::new();
    };
    terminals
        .iter()
        .take(MAX_SEEN)
        .filter_map(|(address, entry)| {
            let agent = Agent::named(entry["agent"].as_str()?)?;
            let pid = i32::try_from(entry["pid"].as_i64()?).ok()?;
            Some((address.clone(), (agent, pid)))
        })
        .collect()
}

#[cfg(test)]
#[path = "resume_tests.rs"]
mod tests;
