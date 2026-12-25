//! What all origins reported, without tasks or clocks of its own.

use super::{HubEvent, links::LinkLines};
use crate::{
    Error, Result,
    origin::{OriginEvent, OriginHandle},
};
use std::{collections::VecDeque, time::Duration};
use yebisu_bell_core::{
    card::{Card, MAX_NAME},
    desk::{Closed, MAX_OPEN, Outcome},
    fleet::{Agent, Host, MAX_AGENTS, MAX_HOSTS, Recent, State},
    id::{DeviceId, Epoch, HostId, QuestionId, RequestId},
    text,
};

/// Ended questions a device can still learn about.
const RECENT: usize = 32;
/// The longest a linked host may keep a question from the devices; the same limit
/// as for the setting of this host.
const LONGEST_HOLD: Duration = Duration::from_secs(10 * 60);
/// The longest agent identifier; it is part of a request path.
pub(crate) const MAX_AGENT_ID: usize = 256;

#[derive(Debug)]
pub(super) struct Member {
    pub(super) host: HostId,
    /// Counts connections, so events of a replaced one are recognised.
    connection: u64,
    handle: Option<OriginHandle>,
    /// What it reported last; `None` before its first snapshot.
    pub(super) view: Option<View>,
    /// Devices of this hub whose answers it does not accept.
    pub(super) refuses: Vec<DeviceId>,
    /// What the last line about its link says.
    noted_up: bool,
}

#[derive(Debug)]
pub(super) struct View {
    pub(super) name: String,
    epoch: Epoch,
    reachable: bool,
    /// Open questions, oldest first.
    cards: Vec<Card>,
    agents: Vec<Agent>,
}

/// Every change is made whole while the hub holds its lock. What others must
/// hear of it is put into a queue at the same moment, so it is told in the order
/// in which it happened, however many connections report at once.
#[derive(Debug)]
pub(super) struct Fleet {
    /// This host. It has no link.
    home: HostId,
    pub(super) members: Vec<Member>,
    /// Newest first.
    recent: VecDeque<Recent>,
    connections: u64,
    /// For the push side. Each connection waits until its own news are told, so
    /// this holds one event of each host at most, and what the owner unlinked.
    news: VecDeque<HubEvent>,
    pub(super) links: LinkLines,
}

impl Fleet {
    pub(super) fn new(home: HostId) -> Self {
        Self {
            home,
            members: Vec::new(),
            recent: VecDeque::new(),
            connections: 0,
            news: VecDeque::new(),
            links: LinkLines::default(),
        }
    }

    pub(super) fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    pub(super) fn next_news(&mut self) -> Option<HubEvent> {
        self.news.pop_front()
    }

    /// Notes that a link came up or went down, when that is news. The trial
    /// report takes the last line of a host as its present state, so each `up`
    /// needs its `down`, whichever connection saw it. Without room for the line
    /// the next change of that link tries again.
    fn note_link(&mut self, host: &HostId) {
        let Some(member) = self.members.iter_mut().find(|member| &member.host == host) else {
            return;
        };
        let up = member.view.as_ref().is_some_and(|view| view.reachable);
        if up != member.noted_up && host != &self.home && self.links.push(*host, up) {
            member.noted_up = up;
        }
    }

    pub(super) fn connect(&mut self, handle: OriginHandle) -> Result<u64> {
        self.connections += 1;
        let connection = self.connections;
        let host = handle.host;
        if let Some(member) = self.members.iter_mut().find(|member| member.host == host) {
            member.connection = connection;
            member.handle = Some(handle);
            if let Some(view) = &mut member.view {
                // Old until its snapshot says otherwise.
                view.reachable = false;
            }
            self.note_link(&host);
            return Ok(connection);
        }
        if self.members.len() >= MAX_HOSTS {
            return Err(Error::Refused("too many linked hosts"));
        }
        self.members.push(Member {
            host,
            connection,
            handle: Some(handle),
            view: None,
            refuses: Vec::new(),
            noted_up: false,
        });
        Ok(connection)
    }

    /// Does nothing when another connection has replaced this one.
    pub(super) fn disconnect(&mut self, host: &HostId, connection: u64) {
        let Some(member) = self.member(host, connection) else {
            return;
        };
        member.handle = None;
        if let Some(view) = &mut member.view {
            view.reachable = false;
        }
        self.note_link(host);
    }

    /// Forgets a host. Its questions end here: nobody will ever say more of them.
    pub(super) fn remove(&mut self, host: &HostId, now_ms: u64) {
        let Some(at) = self.members.iter().position(|member| &member.host == host) else {
            return;
        };
        let member = self.members.remove(at);
        for card in member.view.into_iter().flat_map(|view| view.cards) {
            self.ended(*host, card.question, Closed::Withdrawn, None, false, now_ms);
        }
        if member.noted_up {
            self.links.push(*host, false);
        }
    }

    pub(super) fn knows(&self, host: &HostId) -> bool {
        self.members.iter().any(|member| &member.host == host)
    }

    fn member(&mut self, host: &HostId, connection: u64) -> Option<&mut Member> {
        self.members
            .iter_mut()
            .find(|member| &member.host == host && member.connection == connection)
    }

    pub(super) fn handle(&self, host: &HostId) -> Option<OriginHandle> {
        self.members
            .iter()
            .find(|member| &member.host == host)?
            .handle
            .clone()
    }

    /// Takes one event in. `None` means that the connection is over: replaced,
    /// or the host sent what no origin sends. Such a host is cut off, not half
    /// believed.
    pub(super) fn apply(
        &mut self,
        host: &HostId,
        connection: u64,
        event: OriginEvent,
        now_ms: u64,
    ) -> Option<()> {
        let foreign = |cards: &[Card]| {
            self.members
                .iter()
                .filter(|member| &member.host != host)
                .filter_map(|member| member.view.as_ref())
                .flat_map(|view| &view.cards)
                .any(|theirs| cards.iter().any(|card| card.question == theirs.question))
        };
        match event {
            OriginEvent::Snapshot {
                name,
                epoch,
                cards,
                agents,
            } => {
                let twice = |(index, card): (usize, &Card)| {
                    cards[..index]
                        .iter()
                        .any(|old| old.question == card.question)
                };
                if cards.len() > MAX_OPEN
                    || !cards.iter().all(|card| genuine(card, host))
                    || cards.iter().enumerate().any(twice)
                    || foreign(&cards)
                {
                    return None;
                }
                let agents = plain(agents)?;
                let member = self.member(host, connection)?;
                let before = member
                    .view
                    .take()
                    .map(|view| view.cards)
                    .unwrap_or_default();
                // Its questions that ended while nobody was listening: nobody
                // knows how, so they are gone, not answered.
                let ended: Vec<QuestionId> = before
                    .iter()
                    .map(|card| card.question)
                    .filter(|question| cards.iter().all(|card| &card.question != question))
                    .collect();
                let asked = cards
                    .iter()
                    .filter(|card| before.iter().all(|old| old.question != card.question))
                    .map(|card| HubEvent::asked(card.clone()));
                let asked: Vec<HubEvent> = asked.collect();
                member.view = Some(View {
                    name: text::cut(&text::clean_line(&name), MAX_NAME).0,
                    epoch,
                    reachable: true,
                    cards,
                    agents,
                });
                self.news.extend(asked);
                for question in ended {
                    self.ended(*host, question, Closed::Withdrawn, None, false, now_ms);
                }
                self.note_link(host);
            }
            OriginEvent::Asked { card, held_ms } => {
                if !genuine(&card, host) || foreign(std::slice::from_ref(&*card)) {
                    return None;
                }
                let view = self.member(host, connection)?.view.as_mut()?;
                let known = |known: &Card| known.question == card.question;
                if !view.cards.iter().any(known) {
                    if view.cards.len() >= MAX_OPEN {
                        return None;
                    }
                    view.cards.push((*card).clone());
                    let held = Duration::from_millis(held_ms).min(LONGEST_HOLD);
                    self.news.push_back(HubEvent::Asked { card, held });
                }
            }
            OriginEvent::Closed {
                question,
                reason,
                by,
                started,
            } => {
                let view = self.member(host, connection)?.view.as_mut()?;
                let before = view.cards.len();
                view.cards.retain(|card| card.question != question);
                if view.cards.len() < before {
                    self.ended(*host, question, reason, by, started, now_ms);
                }
            }
            OriginEvent::Agents(agents) => {
                let agents = plain(agents)?;
                self.member(host, connection)?.view.as_mut()?.agents = agents;
            }
        }
        Some(())
    }

    fn ended(
        &mut self,
        host: HostId,
        question: QuestionId,
        reason: Closed,
        by: Option<(DeviceId, RequestId)>,
        started: bool,
        now_ms: u64,
    ) {
        self.recent.push_front(Recent {
            question,
            host,
            request: by.map(|(_, request)| request),
            outcome: outcome(reason, by.is_some(), started),
            at_ms: now_ms,
        });
        self.recent.truncate(RECENT);
        self.news.push_back(HubEvent::Closed {
            host,
            question,
            reason,
            by,
        });
    }

    pub(super) fn question(&self, question: &QuestionId) -> Result<(Card, OriginHandle)> {
        let (member, card) = self
            .members
            .iter()
            .filter_map(|member| {
                let cards = &member.view.as_ref()?.cards;
                Some((
                    member,
                    cards.iter().find(|card| &card.question == question)?,
                ))
            })
            .next()
            .ok_or(Error::NotFound("open question"))?;
        let handle = member.handle.clone().ok_or(Error::HostUnreachable)?;
        Ok((card.clone(), handle))
    }

    /// The way to an agent whose terminal may be opened.
    pub(super) fn terminal(&self, agent: &str, host: Option<HostId>) -> Result<OriginHandle> {
        let mut found = self
            .members
            .iter()
            .filter(|member| host.is_none_or(|host| member.host == host))
            .filter_map(|member| {
                let agents = &member.view.as_ref()?.agents;
                Some((member, agents.iter().find(|known| known.id == agent)?))
            });
        let (member, known) = found.next().ok_or(Error::NotFound("agent"))?;
        if found.next().is_some() {
            return Err(Error::Refused("several hosts have an agent of this name"));
        }
        if !known.terminal {
            return Err(Error::Unsupported("this agent has no terminal to open"));
        }
        member.handle.clone().ok_or(Error::HostUnreachable)
    }

    /// Everything a device needs, except the revision and the time.
    pub(super) fn state(&self) -> State {
        let views = || {
            self.members
                .iter()
                .filter_map(|member| Some((member.host, member.view.as_ref()?)))
        };
        let mut cards: Vec<Card> = views().flat_map(|(_, view)| view.cards.clone()).collect();
        cards.sort_by_key(|card| (card.asked_ms, card.question));
        State {
            v: 1,
            rev: 0,
            now_ms: 0,
            cards,
            hosts: views()
                .map(|(host, view)| Host {
                    host,
                    name: view.name.clone(),
                    epoch: view.epoch,
                    reachable: view.reachable,
                    agents: view.agents.clone(),
                })
                .collect(),
            recent: self.recent.iter().cloned().collect(),
        }
    }
}

/// What the press that ended a question came to, or why none did.
fn outcome(reason: Closed, pressed: bool, started: bool) -> Outcome {
    match reason {
        Closed::Answered if pressed && started => Outcome::Started,
        Closed::Answered if pressed => Outcome::Applied,
        Closed::AnsweredAtTerminal if pressed => Outcome::Lost,
        Closed::Withdrawn if pressed => Outcome::Unknown,
        reason => Outcome::Closed(reason),
    }
}

/// A host speaks for itself only, and its cards must be what they claim.
fn genuine(card: &Card, host: &HostId) -> bool {
    &card.host == host && card.check().is_ok()
}

/// Agents as they may be shown; `None` when there are too many or one cannot be
/// named in a request.
fn plain(mut agents: Vec<Agent>) -> Option<Vec<Agent>> {
    let named = |agent: &Agent| {
        !agent.id.is_empty()
            && agent.id.len() <= MAX_AGENT_ID
            && !agent.id.chars().any(char::is_control)
    };
    if agents.len() > MAX_AGENTS || !agents.iter().all(named) {
        return None;
    }
    for agent in &mut agents {
        agent.name = text::cut(&text::clean_line(&agent.name), MAX_NAME).0;
        agent.place = text::cut(&text::clean_line(&agent.place), MAX_NAME).0;
    }
    Some(agents)
}
