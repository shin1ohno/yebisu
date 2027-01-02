//! Since when an agent waits, and until when: exactly, or with what is not
//! known about it.
//!
//! A host tells of a change as it happens, on the one subscription every
//! connection has, whichever screen is drawn. The list that the app reads
//! once a second says the same later; a change that only it told of happened
//! after the list before it was asked for. An answer of a host that left it before
//! an event did says what was true before that event, and is not believed.
//!
//! When a connection ends, nobody waits on that host as far as this app can
//! help it: the file says so, and who waits once the host is back.
use super::{
    Recorder,
    line::{End, Line, Ms, When},
    now,
};
use sheprd_core_client::{
    event::{Notice, TerminalChange},
    wire::{StatusState, Terminal},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
};

/// A question of an agent, as far as it can be told from its next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wait {
    pub(super) agent: u32,
    /// When it was told that it asks.
    pub(super) since: Ms,
}

/// An agent as far as its host has told of it.
#[derive(Clone, Copy, Debug)]
struct Known {
    number: u32,
    /// Since when it was told that it waits, when it does.
    waits: Option<Ms>,
    /// Its process, as the last list had it.
    pid: Option<i32>,
    /// When this was last said by an event, or first by a list.
    since: Ms,
}

impl Known {
    fn wait(&self) -> Option<Wait> {
        let agent = self.number;
        self.waits.map(|since| Wait { agent, since })
    }
}

/// The agents of one session of a host.
#[derive(Clone, Debug, Default)]
pub(super) struct Host {
    /// Which run of the host the addresses belong to.
    core: Option<String>,
    agents: BTreeMap<String, Known>,
    /// Terminals of the last list that are somebody else's agent (`listed`).
    others: BTreeSet<String>,
    /// The last time at which everything was as `agents` has it.
    told: Option<Ms>,
    /// It was connected in this file before, and then was not.
    back: bool,
    /// The connection that came last, and the last one that ended.
    link: u64,
    ended: Option<u64>,
}

impl Host {
    /// How well the moment of an event is known that comes at `at`.
    fn when(&self, at: Ms) -> When {
        match self.told {
            Some(told) if at - told > SILENT => When::After(told),
            _ => When::At,
        }
    }

    /// The same of a list that is here now.
    fn when_listed(&self) -> When {
        match self.told {
            Some(told) => When::After(told),
            None if self.back => When::Back,
            None => When::Before,
        }
    }

    /// For another file: its numbers are new, and nobody is known to wait.
    pub(super) fn anew(self) -> Self {
        Self {
            core: self.core,
            link: self.link,
            ended: self.ended,
            ..Self::default()
        }
    }
}

/// A host that was not heard of for this long may have told of a change as
/// late: the app was asleep, or the link stood still. Lists come every second.
const SILENT: Ms = 3_000;

/// The number of the connection that began last.
static LINKS: AtomicU64 = AtomicU64::new(0);
/// Of every host that is looked at instead (`Watch::looking`).
const LOOKED_AT: u64 = 0;

/// What a connection tells the recorder. It belongs to one session of one
/// host and outlives neither.
#[derive(Clone, Default)]
pub(crate) struct Watch {
    of: Option<(Recorder, (String, String))>,
    link: u64,
}

fn waits(state: Option<StatusState>) -> bool {
    state == Some(StatusState::Blocked)
}

impl Watch {
    /// For a connection that is about to begin.
    pub(crate) fn new(recorder: Recorder, host: &str, session: &str) -> Self {
        Self {
            of: Some((recorder, (host.to_owned(), session.to_owned()))),
            link: LINKS.fetch_add(1, Ordering::Relaxed) + 1,
        }
    }

    /// For one that the caller looks at again and again, each time with
    /// another of these.
    pub(super) fn looking(recorder: Recorder, host: &str, session: &str) -> Self {
        Self {
            of: Some((recorder, (host.to_owned(), session.to_owned()))),
            link: LOOKED_AT,
        }
    }

    /// The connection stands. Addresses of another run of the host are other
    /// terminals.
    pub(crate) fn connected(&self, core: &str) {
        self.with(|news, host, at| {
            if host.core.as_deref() != Some(core) {
                news.loses(host, at);
                *host = Host {
                    core: Some(core.to_owned()),
                    back: host.back,
                    ..Host::default()
                };
            }
            host.link = self.link;
            host.ended = None;
        });
    }

    /// The connection ended, however it did. From the last list on nobody
    /// could answer an agent of this host, until the next connection's first
    /// list; who waits then is told anew. When another one stands already,
    /// nothing was lost.
    pub(crate) fn lost(&self) {
        self.with(|news, host, at| {
            if host.link == self.link {
                news.loses(host, at);
                host.ended = Some(self.link);
            }
        });
    }

    fn with(&self, work: impl FnOnce(&mut News, &mut Host, Ms)) {
        let Some((recorder, name)) = &self.of else {
            return;
        };
        let mut state = recorder.state();
        let mut host = state.hosts.remove(name).unwrap_or_default();
        let at = now();
        let mut news = News {
            agents: state.agents,
            lines: Vec::new(),
        };
        work(&mut news, &mut host, at);
        state.hosts.insert(name.clone(), host);
        state.agents = news.agents;
        if recorder.is_on() {
            for (at, line) in news.lines {
                recorder.put(&mut state, at, line);
            }
        }
    }

    /// What the host told of itself. An answer that was under way when its
    /// connection ended comes too late.
    fn told(&self, work: impl FnOnce(&mut News, &mut Host, Ms)) {
        self.with(|news, host, at| {
            if host.ended != Some(self.link) {
                work(news, host, at);
            }
        });
    }

    /// The moment before a list is asked for; `listed` wants it.
    pub(crate) fn asks(&self) -> Option<Ms> {
        let (recorder, _) = self.of.as_ref()?;
        recorder.is_on().then(now)
    }

    /// A list of all terminals, asked for at `asked`. An agent can be in two
    /// places, and waits once: a viewer has the status of the agent it shows
    /// (`core/attach.rs`), and a host lists the agents of the machines it
    /// added, which may be hosts here too. The sidebar leaves out the same.
    pub(crate) fn listed(&self, asked: Option<Ms>, terminals: &[Terminal]) {
        let (Some(asked), Some((recorder, name))) = (asked, &self.of) else {
            return;
        };
        let views = crate::core::attach::views(terminals);
        let twins = recorder.processes(name);
        let is_other = |terminal: &&Terminal| {
            let twin = || {
                let (_, address) = crate::core::other_machine(&terminal.address)?;
                twins
                    .contains(&(address.to_owned(), terminal.pid?))
                    .then_some(())
            };
            views.contains_key(&terminal.address) || twin().is_some()
        };
        let (others, own): (Vec<_>, Vec<_>) = terminals.iter().partition(is_other);
        let agents = own.iter().filter_map(|terminal| {
            let state = terminal.status.as_ref()?.state;
            Some((terminal.address.as_str(), waits(Some(state))))
        });
        self.says(asked, agents.collect());
        self.told(|_, host, _| {
            host.others = others.into_iter().map(|t| t.address.clone()).collect();
            for terminal in own {
                if let Some(known) = host.agents.get_mut(&terminal.address) {
                    known.pid = terminal.pid;
                }
            }
        });
    }

    /// Every agent of the host and whether it waits, as it was after `asked`.
    pub(super) fn says(&self, asked: Ms, agents: BTreeMap<&str, bool>) {
        self.told(|news, host, at| {
            let when = host.when_listed();
            let gone: Vec<String> = host
                .agents
                .iter()
                .filter(|(address, known)| {
                    !agents.contains_key(address.as_str()) && known.since < asked
                })
                .map(|(address, _)| address.clone())
                .collect();
            for address in gone {
                news.leaves(host, &address, at, when);
            }
            for (address, waits) in agents {
                let known = host.agents.get(address);
                // An event since then knows better.
                if known.is_none_or(|known| known.since < asked) {
                    news.is(host, address, waits, at, when);
                }
            }
            host.told = Some(asked);
        });
    }

    /// What the host tells of by itself.
    pub(crate) fn heard(&self, notices: &[Notice]) {
        let is_on = self.of.as_ref().is_some_and(|(of, _)| of.is_on());
        if !is_on || notices.is_empty() {
            return;
        }
        for notice in notices {
            match notice {
                Notice::Event(event) => {
                    let address = event.terminal.as_str();
                    match &event.change {
                        TerminalChange::Status { status, .. } => {
                            let state = status.as_ref().map(|status| status.state);
                            self.told(|news, host, at| {
                                let known = host.agents.contains_key(address);
                                let other = host.others.contains(address);
                                if known || (state.is_some() && !other) {
                                    let when = host.when(at);
                                    news.is(host, address, waits(state), at, when);
                                }
                            });
                        }
                        TerminalChange::Removed
                        | TerminalChange::Finished(_)
                        | TerminalChange::Lost(_) => self.told(|news, host, at| {
                            let when = host.when(at);
                            news.leaves(host, address, at, when);
                        }),
                        _ => {}
                    }
                }
                // Events were lost: a list says what they made of it.
                Notice::Missed { terminals, .. } => self.listed(self.asks(), terminals),
                Notice::Doc { .. } | Notice::Heartbeat { .. } => {}
            }
        }
    }
}

/// What one message of a host changes.
struct News {
    /// The last number given.
    agents: u32,
    lines: Vec<(Ms, Line)>,
}

impl News {
    fn is(&mut self, host: &mut Host, address: &str, waits: bool, at: Ms, when: When) {
        let known = host.agents.get(address).copied();
        let number = known.map_or_else(
            || {
                self.agents += 1;
                self.agents
            },
            |known| known.number,
        );
        let waited = known.and_then(|known| known.waits);
        if waited.is_some() != waits {
            match &known {
                Some(known) if !waits => self.stops(known, at, when, End::On),
                _ => {
                    let agent = number;
                    self.lines.push((at, Line::Asks { agent, when }));
                }
            }
        }
        let changed = known.is_none() || waited.is_some() != waits || when == When::At;
        let since = known.filter(|_| !changed).map_or(at, |known| known.since);
        let waits = waits.then(|| waited.unwrap_or(at));
        let pid = known.and_then(|known| known.pid);
        host.agents.insert(
            address.to_owned(),
            Known {
                number,
                waits,
                pid,
                since,
            },
        );
    }

    fn leaves(&mut self, host: &mut Host, address: &str, at: Ms, when: When) {
        if let Some(known) = host.agents.remove(address) {
            self.stops(&known, at, when, End::Gone);
        }
    }

    /// The connection of `host` is no more: what it told last is not known to
    /// be so any longer. The numbers of its agents stay theirs.
    fn loses(&mut self, host: &mut Host, at: Ms) {
        let when = host.told.map_or(When::At, When::After);
        for known in host.agents.values_mut() {
            self.stops(known, at, when, End::Away);
            known.waits = None;
            // Whatever the next list says is newer.
            known.since = Ms::MIN;
        }
        host.back |= host.told.take().is_some();
    }

    fn stops(&mut self, known: &Known, at: Ms, when: When, end: End) {
        if let Some(since) = known.waits {
            let agent = known.number;
            let when = when.not_before(since);
            self.lines.push((at, Line::Stops { agent, when, end }));
        }
    }
}

impl Recorder {
    /// The number of an agent in the open file, and what it waits for.
    pub(super) fn agent(
        &self,
        host: &str,
        session: &str,
        address: &str,
    ) -> Option<(u32, Option<Wait>)> {
        let state = self.state();
        let host = state.hosts.get(&(host.to_owned(), session.to_owned()))?;
        let known = host.agents.get(address)?;
        Some((known.number, known.wait()))
    }

    /// Whether this is still asked.
    pub(super) fn waits(&self, wait: Wait) -> bool {
        let state = self.state();
        let mut agents = state.hosts.values().flat_map(|host| host.agents.values());
        agents.any(|known| known.wait() == Some(wait))
    }

    /// The agents of every other host, each by its address and its process: on
    /// a host that added theirs it is the same one.
    fn processes(&self, but: &(String, String)) -> BTreeSet<(String, i32)> {
        let state = self.state();
        let hosts = state.hosts.iter().filter(|(name, _)| *name != but);
        let agents = hosts.flat_map(|(_, host)| &host.agents);
        agents
            .filter_map(|(address, known)| Some((address.clone(), known.pid?)))
            .collect()
    }

    /// Of the hosts that are looked at, all but these are not connected.
    pub(super) fn lost_but(&self, connected: &BTreeSet<&str>, session: &str) {
        let state = self.state();
        let hosts = state.hosts.iter().filter(|((host, of), known)| {
            of == session && known.ended.is_none() && !connected.contains(host.as_str())
        });
        let lost: Vec<String> = hosts.map(|((host, _), _)| host.clone()).collect();
        drop(state);
        for host in lost {
            Watch::looking(self.clone(), &host, session).lost();
        }
    }

    /// The agents that wait, by host, session and address.
    pub(super) fn waiting(&self) -> Vec<(String, String, String, u32)> {
        let state = self.state();
        let hosts = state.hosts.iter();
        hosts
            .flat_map(|((host, session), of)| {
                let waiting = of.agents.iter().filter(|(_, known)| known.waits.is_some());
                waiting.map(|(address, known)| {
                    let name = (host.clone(), session.clone(), address.clone());
                    (name.0, name.1, name.2, known.number)
                })
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "waits_tests.rs"]
mod tests;
