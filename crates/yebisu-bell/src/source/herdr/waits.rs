//! Decides when to ask, free of IO: which agents wait, since when, who asks
//! for them, and whether a question on the screen is still the same.

use super::{
    Settings,
    question::{Mark, Question, Seen},
};
use crate::{
    herdr::directory,
    source::{AgentKey, Channel, Episode, Observed, SourceEvent, SourceName},
};
use std::{collections::HashMap, time::Duration};
use yebisu_bell_core::{
    desk::Closed,
    fleet::{AgentState, MAX_AGENTS},
};

const SOURCE: SourceName = SourceName::Herdr;
/// A changed screen counts as a new question once it stood still this long. A
/// clock on the screen changes sooner.
const STILL_MS: u64 = 1_200;
/// Questions that may follow another within one wait of the server's. Each is a
/// notice on every device, and a screen that changes by itself must end this.
const FOLLOWING: u32 = 3;
/// First looks repeated when they find no screen, or an agent that does not
/// wait although the list says so. After that it is asked about anyway.
const REPEATS: u8 = 3;
const REPEAT_MS: u64 = 300;
/// How long a new agent is taken for one that another source is looking for.
const SEARCH_MS: u64 = 6_000;

#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    pub(super) grace_ms: u64,
    pub(super) look_ms: u64,
    pub(super) lifetime_ms: u64,
}

impl Timing {
    pub(super) fn of(settings: &Settings) -> Self {
        let ms = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        Self {
            grace_ms: ms(settings.grace),
            look_ms: ms(settings.look),
            lifetime_ms: ms(settings.lifetime),
        }
    }
}

/// One look at a screen, under way.
#[derive(Clone, Debug)]
pub(super) struct Look {
    pub(super) key: AgentKey,
    /// The question already asked, when its text is known.
    pub(super) known: Option<Mark>,
    /// Tells a result for a wait that has ended meanwhile.
    ticket: u64,
}

#[derive(Debug)]
enum Phase {
    /// Another source may still claim the agent.
    Grace {
        until: u64,
    },
    /// Another source asks.
    Claimed,
    /// Its screen is being read for the first time.
    Reading {
        ticket: u64,
    },
    Asked(Asked),
}

#[derive(Debug)]
struct Asked {
    episode: Episode,
    /// Nothing while its text could not be read.
    mark: Option<Mark>,
    next: u64,
    ticket: Option<u64>,
    /// Another question on the screen, and since when.
    other: Option<(Mark, u64)>,
}

#[derive(Debug)]
struct Wait {
    name: String,
    place: String,
    turn: u64,
    reports: u64,
    seen_ms: u64,
    repeats: u8,
    /// Questions that followed another without the server noticing.
    followed: u32,
    phase: Phase,
}

#[derive(Debug)]
pub(super) struct Waits {
    timing: Timing,
    waits: HashMap<AgentKey, Wait>,
    listed: Option<Vec<Observed>>,
    /// Episodes and tickets so far.
    count: u64,
}

impl Waits {
    pub(super) fn new(timing: Timing) -> Self {
        Self {
            timing,
            waits: HashMap::new(),
            listed: None,
            count: 0,
        }
    }

    /// Takes the complete list of agents and what other sources claim.
    pub(super) fn update(
        &mut self,
        agents: &[directory::Seen],
        claimed: impl Fn(&AgentKey) -> bool,
        now: u64,
    ) -> Vec<SourceEvent> {
        let mut events = Vec::new();
        let by_key: HashMap<&AgentKey, &directory::Seen> =
            agents.iter().map(|agent| (&agent.key, agent)).collect();
        self.waits.retain(|key, wait| {
            let agent = by_key.get(key);
            let how = match agent {
                None => Closed::Withdrawn,
                Some(agent) if agent.state != AgentState::Waiting || agent.turn != wait.turn => {
                    Closed::AnsweredAtTerminal
                }
                Some(agent) => {
                    if agent.reports != wait.reports {
                        wait.reports = agent.reports;
                        wait.look_at_once(now);
                    }
                    return true;
                }
            };
            if let Phase::Asked(asked) = &wait.phase {
                events.push(ended(asked.episode, how));
                if agent.is_some_and(|agent| agent.state == AgentState::Working) {
                    events.push(SourceEvent::Resumed {
                        source: SOURCE,
                        episode: asked.episode,
                        seen_mono_ms: now,
                    });
                }
            }
            false
        });
        for agent in agents {
            if agent.state == AgentState::Waiting {
                let until = now + self.timing.grace_ms;
                self.waits.entry(agent.key.clone()).or_insert_with(|| Wait {
                    name: agent.name.clone(),
                    place: agent.place.clone(),
                    turn: agent.turn,
                    reports: agent.reports,
                    seen_ms: now,
                    repeats: 0,
                    followed: 0,
                    phase: Phase::Grace { until },
                });
            }
        }
        for (key, wait) in &mut self.waits {
            match (claimed(key), &wait.phase) {
                (true, Phase::Claimed) => {}
                (true, phase) => {
                    if let Phase::Asked(asked) = phase {
                        events.push(ended(asked.episode, Closed::Withdrawn));
                    }
                    wait.phase = Phase::Claimed;
                }
                // The other source is done, but the agent still waits: its
                // state may only be late, or the terminal asks on.
                (false, Phase::Claimed) => {
                    wait.phase = Phase::Grace {
                        until: now + self.timing.grace_ms,
                    };
                }
                (false, _) => {}
            }
        }
        events.extend(self.list(agents));
        events
    }

    /// The list of agents, when it changed.
    fn list(&mut self, agents: &[directory::Seen]) -> Option<SourceEvent> {
        let mut list: Vec<Observed> = agents
            .iter()
            .map(|agent| Observed {
                key: agent.key.clone(),
                name: agent.name.clone(),
                place: agent.place.clone(),
                state: agent.state,
                terminal: true,
            })
            .collect();
        if list.len() > MAX_AGENTS {
            // The ones that wait are the ones that matter.
            list.sort_by_key(|agent| agent.state != AgentState::Waiting);
            list.truncate(MAX_AGENTS);
        }
        if self.listed.as_ref() == Some(&list) {
            return None;
        }
        self.listed = Some(list.clone());
        Some(SourceEvent::Agents {
            source: SOURCE,
            agents: list,
        })
    }

    /// When [`Waits::start_looks`] has something to do next.
    pub(super) fn due(&self) -> Option<u64> {
        self.waits
            .values()
            .filter_map(|wait| match &wait.phase {
                Phase::Grace { until } => Some(*until),
                Phase::Asked(asked) if asked.ticket.is_none() => Some(asked.next),
                Phase::Claimed | Phase::Reading { .. } | Phase::Asked(_) => None,
            })
            .min()
    }

    /// The screens to read now. While a claimed terminal is being looked for, a
    /// new one may be the same under another name.
    pub(super) fn start_looks(&mut self, now: u64, searching: bool) -> Vec<Look> {
        let mut looks = Vec::new();
        for (key, wait) in &mut self.waits {
            let ticket = self.count + 1;
            let may_be_known = searching && now.saturating_sub(wait.seen_ms) < SEARCH_MS;
            let known = match &mut wait.phase {
                Phase::Grace { until } if *until <= now && may_be_known => {
                    *until = now + REPEAT_MS;
                    continue;
                }
                Phase::Grace { until } if *until <= now => {
                    wait.phase = Phase::Reading { ticket };
                    None
                }
                Phase::Asked(asked) if asked.ticket.is_none() && asked.next <= now => {
                    asked.ticket = Some(ticket);
                    asked.mark.clone()
                }
                _ => continue,
            };
            self.count = ticket;
            looks.push(Look {
                key: key.clone(),
                known,
                ticket,
            });
        }
        looks
    }

    /// Takes what a look found.
    pub(super) fn looked(&mut self, look: &Look, seen: Seen, now: u64) -> Vec<SourceEvent> {
        let Some(wait) = self.waits.get_mut(&look.key) else {
            return Vec::new();
        };
        let followed = wait.followed;
        match &mut wait.phase {
            Phase::Reading { ticket } if *ticket == look.ticket => {
                let poor = matches!(seen, Seen::Doubtful(_) | Seen::Nothing);
                if poor && wait.repeats < REPEATS {
                    wait.repeats += 1;
                    wait.phase = Phase::Grace {
                        until: now + REPEAT_MS,
                    };
                    return Vec::new();
                }
                let question = match seen {
                    Seen::Question(question) | Seen::Doubtful(question) => question,
                    // The person must hear of it even without the text.
                    Seen::Nothing | Seen::Same => Question::unread(),
                };
                let since = wait.seen_ms;
                self.ask(&look.key, question, since, now)
                    .into_iter()
                    .collect()
            }
            Phase::Asked(asked) if asked.ticket == Some(look.ticket) => {
                asked.ticket = None;
                asked.next = now + self.timing.look_ms;
                let (Seen::Question(question), true) = (seen, followed < FOLLOWING) else {
                    asked.other = None;
                    return Vec::new();
                };
                if asked.mark.is_none() {
                    // It was asked without its text. The devices know that the
                    // agent waits, and a second notice would say no more.
                    asked.mark = question.mark;
                    return Vec::new();
                }
                let since = match (&asked.other, &question.mark) {
                    (Some((other, since)), Some(mark)) if other.same(mark) => *since,
                    (_, mark) => {
                        asked.other = mark.clone().map(|mark| (mark, now));
                        now
                    }
                };
                // Every question that followed unnoticed doubles the patience,
                // so a screen that changes by itself soon stops asking.
                if now - since < STILL_MS << followed {
                    return Vec::new();
                }
                // Nobody saw an answer, only that something else is shown.
                let first = ended(asked.episode, Closed::Withdrawn);
                wait.followed += 1;
                std::iter::once(first)
                    .chain(self.ask(&look.key, question, since, now))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn ask(
        &mut self,
        key: &AgentKey,
        question: Question,
        seen_mono_ms: u64,
        now: u64,
    ) -> Option<SourceEvent> {
        let wait = self.waits.get_mut(key)?;
        self.count += 1;
        let episode = Episode(self.count);
        wait.phase = Phase::Asked(Asked {
            episode,
            mark: question.mark.clone(),
            next: now + self.timing.look_ms,
            ticket: None,
            other: None,
        });
        Some(SourceEvent::Asked {
            source: SOURCE,
            episode,
            agent: Some(key.clone()),
            ask: Box::new(question.into_ask(&wait.name, &wait.place)),
            channel: Channel::TerminalOnly,
            seen_mono_ms,
            lifetime_ms: self.timing.lifetime_ms,
            // Neither server says when its terminal was used last.
            attended: false,
            repeats: None,
        })
    }
}

impl Wait {
    fn look_at_once(&mut self, now: u64) {
        if let Phase::Asked(asked) = &mut self.phase {
            asked.next = now;
        }
    }
}

const fn ended(episode: Episode, how: Closed) -> SourceEvent {
    SourceEvent::Ended {
        source: SOURCE,
        episode,
        how,
    }
}

#[cfg(test)]
#[path = "waits_tests.rs"]
mod tests;
