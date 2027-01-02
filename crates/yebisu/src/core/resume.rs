//! Agents a host restart ended (issues 288 and 1568).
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
//! Where the core says why, a reason other than its restart is none.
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

/// Why a kept terminal has a new shell, as the core says it.
const RESTARTED: &str = "stopped_by_restart";
/// The longest program name remembered.
const LONGEST_NAME: usize = 64;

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

    /// The agent of this program, or of this name in a report of its own.
    fn named(name: &str) -> Option<Self> {
        let name = match name {
            "claude-code" => "claude",
            name => name,
        };
        Self::ALL.into_iter().find(|agent| agent.name() == name)
    }
}

/// An agent that ran in a terminal until the host restarted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    /// The program's name.
    pub(crate) app: String,
    /// The folder it ran in, to be shown; empty when it is not known.
    pub(crate) folder: String,
}

impl Offer {
    /// What goes on with it, without the Return after it. `None` for a
    /// program yebisu does not know.
    pub(crate) fn command(&self) -> Option<&'static str> {
        Agent::named(&self.app).map(Agent::command)
    }

    /// The … menu's row, when there is something to type.
    pub(crate) fn label(&self) -> Option<&'static str> {
        Agent::named(&self.app).map(Agent::label)
    }
}

#[cfg(test)]
impl From<Agent> for Offer {
    fn from(agent: Agent) -> Self {
        Self {
            app: agent.name().to_owned(),
            folder: String::new(),
        }
    }
}

/// `app` as a program's plain name; anything else is no agent.
fn plain_name(app: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let known = Agent::named(app).map_or(app, |agent| agent.name());
    (!app.is_empty() && app.len() <= LONGEST_NAME && app.chars().all(plain)).then_some(known)
}

/// What a terminal's foreground says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Runs<'a> {
    Agent(&'a str),
    Shell,
    Other,
    /// No foreground is known: nothing is concluded.
    Unknown,
}

/// Reads the foreground, and what an agent reports of itself: a kept
/// terminal's own command line still names the agent it was started with after
/// a shell replaced it.
fn runs(terminal: &Terminal) -> Runs<'_> {
    let reported = terminal.status.as_ref();
    let reported = reported.and_then(|status| plain_name(&status.app));
    let Some(foreground) = &terminal.foreground else {
        let restarted = terminal.reason.as_deref() == Some(RESTARTED);
        return match reported {
            Some(app) => Runs::Agent(app),
            None if restarted && !running::runs_program(terminal) => Runs::Shell,
            None => Runs::Unknown,
        };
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
    match (agent, reported) {
        (Some(agent), _) => Runs::Agent(agent.name()),
        // A shell in front: the report is of a program that is gone.
        (None, _) if running::is_shell(program) => Runs::Shell,
        (None, Some(app)) => Runs::Agent(app),
        (None, None) if program.is_empty() => Runs::Unknown,
        (None, None) => Runs::Other,
    }
}

/// The folder the terminal's program works in; empty when it is not known. A
/// core that names no foreground says where the terminal began.
fn folder(terminal: &Terminal) -> String {
    let front = terminal.foreground.as_ref().map(|now| now.cwd.as_str());
    checked_folder(front.unwrap_or(&terminal.cwd))
}

/// `folder` as it is remembered: one that is no plain, bounded line is not
/// known.
fn checked_folder(folder: &str) -> String {
    let plain = folder.len() <= MAX_FOLDER && !folder.chars().any(char::is_control);
    if plain {
        folder.to_owned()
    } else {
        String::new()
    }
}

/// What the file keeps of one terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    app: String,
    pid: i32,
    folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    app: String,
    /// The terminal's process while the agent ran in it.
    pid: i32,
    /// Where the agent worked: its last conversation is that folder's. It is
    /// compared and shown, never typed.
    folder: String,
    /// Only its own report told of it: a list without one, and without a
    /// foreground, shows that it ended.
    reported: bool,
    /// The last list no longer showed it. A stopping server ends its programs
    /// one by one, so one list alone forgets nothing.
    doubted: bool,
}

impl Seen {
    fn kept(&self) -> Kept {
        Kept {
            app: self.app.clone(),
            pid: self.pid,
            folder: self.folder.clone(),
        }
    }
}

/// What the view shows, apart from the poll's own record so that the UI
/// thread never waits for a file.
#[derive(Debug, Default)]
struct Shown {
    offers: BTreeMap<String, Offer>,
    /// The offered terminals whose shell is in another folder than the agent
    /// was, with the agent's.
    away: BTreeMap<String, String>,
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

    /// The agent that ran in the terminal `address`.
    pub(crate) fn get(&self, address: &str) -> Option<Offer> {
        self.at(address, Instant::now())
    }

    fn at(&self, address: &str, now: Instant) -> Option<Offer> {
        let shown = self.lock();
        let listed = shown.listed?;
        let fresh = now.saturating_duration_since(listed) < FRESH;
        shown.offers.get(address).filter(|_| fresh).cloned()
    }

    /// The folder the agent of `address` worked in, when the shell there now
    /// is in another one: its command would continue something else.
    pub(crate) fn away(&self, address: &str) -> Option<String> {
        self.lock().away.get(address).cloned()
    }

    /// Every terminal with an offer, for the AGENTS rows.
    pub(crate) fn all(&self) -> BTreeMap<String, Offer> {
        let shown = self.lock();
        let listed = shown.listed.filter(|listed| listed.elapsed() < FRESH);
        listed.map_or_else(BTreeMap::new, |_| shown.offers.clone())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().offers.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn publish(&self, address: &str, offer: impl Into<Offer>) {
        let mut shown = self.lock();
        shown.offers.insert(address.to_owned(), offer.into());
        // It stays, however slowly the test draws.
        shown.listed = Some(Instant::now() + Duration::from_secs(600));
    }

    /// Accepts the offer of `address`: the caller types its command. Only
    /// the first call gets it.
    pub(crate) fn take(&self, address: &str) -> Option<Offer> {
        let mut shown = self.lock();
        let offer = shown.offers.remove(address)?;
        shown.taken.insert(address.to_owned());
        Some(offer)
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
/// The longest folder remembered, and all the folders of one file, in bytes:
/// the file stays far below what `store::load_resume` reads.
const MAX_FOLDER: usize = 512;
const MAX_FOLDERS: usize = 16 * 1024;

/// The status poll's record of agents, one per connection.
pub(crate) struct Watch {
    place: Place,
    offers: Offers,
    seen: BTreeMap<String, Seen>,
    /// The record as the file has it.
    saved: BTreeMap<String, Kept>,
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
            .map(|(address, kept)| {
                let seen = Seen {
                    app: kept.app.clone(),
                    pid: kept.pid,
                    folder: kept.folder.clone(),
                    reported: false,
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
        let mut away = BTreeMap::new();
        let mut listed = BTreeSet::new();
        for terminal in terminals {
            let Some(pid) = terminal.pid else { continue };
            let address = &terminal.address;
            listed.insert(address.as_str());
            let restarted = (terminal.reason.as_deref()).is_none_or(|why| why == RESTARTED);
            match (runs(terminal), self.seen.get_mut(address)) {
                (Runs::Agent(app), _) => {
                    if self.seen.len() < MAX_SEEN || self.seen.contains_key(address) {
                        let seen = Seen {
                            app: app.to_owned(),
                            pid,
                            folder: folder(terminal),
                            reported: terminal.foreground.is_none(),
                            doubted: false,
                        };
                        self.seen.insert(address.clone(), seen);
                    }
                }
                (Runs::Shell, Some(seen)) if seen.pid != pid && restarted => {
                    seen.doubted = false;
                    // A program that reports a status is no bare shell.
                    if terminal.status.is_none() {
                        let offer = Offer {
                            app: seen.app.clone(),
                            folder: seen.folder.clone(),
                        };
                        offers.insert(address.clone(), offer);
                        let here = folder(terminal);
                        if !here.is_empty() && !seen.folder.is_empty() && here != seen.folder {
                            away.insert(address.clone(), seen.folder.clone());
                        }
                    }
                }
                (Runs::Unknown, Some(seen)) if !seen.reported => {}
                // The agent ended by itself, or another program followed it.
                (Runs::Shell | Runs::Other | Runs::Unknown, Some(seen)) => {
                    if seen.doubted {
                        self.seen.remove(address);
                    } else {
                        seen.doubted = true;
                    }
                }
                (_, None) => {}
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
        shown.away = away;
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
            .map(|(address, seen)| (address.clone(), seen.kept()))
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
        let mut room = MAX_FOLDERS;
        let terminals = now
            .iter()
            .map(|(address, kept)| {
                let left = room.checked_sub(kept.folder.len());
                room = left.unwrap_or(room);
                let folder = left.map_or("", |_| kept.folder.as_str());
                let entry = json!({"agent": kept.app, "pid": kept.pid, "folder": folder});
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

fn read(value: &Value) -> BTreeMap<String, Kept> {
    let Some(terminals) = value["terminals"].as_object() else {
        return BTreeMap::new();
    };
    terminals
        .iter()
        .take(MAX_SEEN)
        .filter_map(|(address, entry)| {
            let app = plain_name(entry["agent"].as_str()?)?.to_owned();
            let pid = i32::try_from(entry["pid"].as_i64()?).ok()?;
            // A record of an older version has no folder.
            let folder = checked_folder(entry["folder"].as_str().unwrap_or_default());
            Some((address.clone(), Kept { app, pid, folder }))
        })
        .collect()
}

#[cfg(test)]
#[path = "resume_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "restarted_agents_tests.rs"]
mod restarted_agents_tests;
