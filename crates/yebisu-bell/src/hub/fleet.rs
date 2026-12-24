//! What all origins reported, without tasks or clocks of its own.

use super::HubEvent;
use crate::{
    Error, Result,
    origin::{OriginEvent, OriginHandle},
};
use std::collections::VecDeque;
use yebisu_bell_core::{
    card::{Card, MAX_NAME},
    desk::{Closed, MAX_OPEN, Outcome},
    fleet::{Agent, Host, MAX_AGENTS, MAX_HOSTS, Recent, State},
    id::{DeviceId, Epoch, HostId, QuestionId, RequestId},
    text,
};

/// Ended questions a device can still learn about.
const RECENT: usize = 32;
/// The longest agent identifier; it is part of a request path.
pub(crate) const MAX_AGENT_ID: usize = 256;

#[derive(Debug)]
struct Member {
    host: HostId,
    /// Counts connections, so events of a replaced one are recognised.
    connection: u64,
    handle: Option<OriginHandle>,
    /// What it reported last; `None` before its first snapshot.
    view: Option<View>,
}

#[derive(Debug)]
struct View {
    name: String,
    epoch: Epoch,
    reachable: bool,
    /// Open questions, oldest first.
    cards: Vec<Card>,
    agents: Vec<Agent>,
}

#[derive(Debug, Default)]
pub(super) struct Fleet {
    members: Vec<Member>,
    /// Newest first.
    recent: VecDeque<Recent>,
    connections: u64,
}

impl Fleet {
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
        });
        Ok(connection)
    }

    /// Returns whether `connection` was still the current one.
    pub(super) fn disconnect(&mut self, host: &HostId, connection: u64) -> bool {
        let Some(member) = self.member(host, connection) else {
            return false;
        };
        member.handle = None;
        if let Some(view) = &mut member.view {
            view.reachable = false;
        }
        true
    }

    pub(super) fn remove(&mut self, host: &HostId) {
        self.members.retain(|member| &member.host != host);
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
    /// or the host sent what no origin sends.
    pub(super) fn apply(
        &mut self,
        host: &HostId,
        connection: u64,
        event: OriginEvent,
        now_ms: u64,
    ) -> Option<Vec<HubEvent>> {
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
                    .map(|card| HubEvent::Asked(Box::new(card.clone())));
                let mut events: Vec<HubEvent> = asked.collect();
                member.view = Some(View {
                    name: text::cut(&text::clean_line(&name), MAX_NAME).0,
                    epoch,
                    reachable: true,
                    cards,
                    agents,
                });
                for question in ended {
                    events.push(self.ended(*host, question, Closed::Withdrawn, None, now_ms));
                }
                Some(events)
            }
            OriginEvent::Asked(card) => {
                if !genuine(&card, host) || foreign(std::slice::from_ref(&*card)) {
                    return None;
                }
                let view = self.member(host, connection)?.view.as_mut()?;
                if view
                    .cards
                    .iter()
                    .any(|known| known.question == card.question)
                {
                    return Some(Vec::new());
                }
                if view.cards.len() >= MAX_OPEN {
                    return None;
                }
                view.cards.push((*card).clone());
                Some(vec![HubEvent::Asked(card)])
            }
            OriginEvent::Closed {
                question,
                reason,
                by,
            } => {
                let view = self.member(host, connection)?.view.as_mut()?;
                let before = view.cards.len();
                view.cards.retain(|card| card.question != question);
                if view.cards.len() == before {
                    return Some(Vec::new());
                }
                Some(vec![self.ended(*host, question, reason, by, now_ms)])
            }
            OriginEvent::Agents(agents) => {
                let agents = plain(agents)?;
                self.member(host, connection)?.view.as_mut()?.agents = agents;
                Some(Vec::new())
            }
        }
    }

    fn ended(
        &mut self,
        host: HostId,
        question: QuestionId,
        reason: Closed,
        by: Option<(DeviceId, RequestId)>,
        now_ms: u64,
    ) -> HubEvent {
        let outcome = match (reason, by) {
            (Closed::Answered, Some(_)) => Outcome::Applied,
            (Closed::AnsweredAtTerminal, Some(_)) => Outcome::Lost,
            (Closed::Withdrawn, Some(_)) => Outcome::Unknown,
            (reason, _) => Outcome::Closed(reason),
        };
        self.recent.push_front(Recent {
            question,
            host,
            request: by.map(|(_, request)| request),
            outcome,
            at_ms: now_ms,
        });
        self.recent.truncate(RECENT);
        HubEvent::Closed {
            host,
            question,
            reason,
            by,
        }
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
