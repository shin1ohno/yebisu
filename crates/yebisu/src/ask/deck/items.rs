//! The cards that wait: what each is, and how the last readings become
//! them.
use super::{Deck, Host};
use crate::ask::{
    ledger::{Drawn, NotSent, State},
    model::{Body, Card, Recommendation},
    notice::Blocked,
    parse::Refusal,
};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// A terminal must report `blocked` this long before it becomes a notice:
/// the helper opens its card a moment after the agent's own report.
const SETTLE: Duration = Duration::from_secs(2);
/// A document that names no time of its own.
pub(super) const NO_TIME: u64 = u64::MAX;

/// A card. A question that says something else is another card.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Question {
        host: String,
        id: String,
        digest: String,
    },
    Unreadable {
        host: String,
        slot: u8,
    },
    /// An answer of ours that was written, or may have been, and that
    /// nobody confirmed.
    Undelivered {
        host: String,
        ticket: u64,
    },
    Notice {
        host: String,
        session: String,
        terminal: String,
    },
}

impl Key {
    pub(crate) fn host(&self) -> &str {
        match self {
            Self::Question { host, .. }
            | Self::Unreadable { host, .. }
            | Self::Undelivered { host, .. }
            | Self::Notice { host, .. } => host,
        }
    }
}

/// What differs between the question that was answered and the one that is
/// there now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Title,
    Command,
    Files,
    Details,
    Options,
    Choices,
    Context,
    Folder,
    Other,
}

/// Why a card came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Flag {
    /// The same question says something else now. `answered`: the owner had
    /// answered the earlier words, and nothing was sent.
    Changed {
        parts: Vec<Part>,
        answered: bool,
    },
    NotSent(NotSent),
    /// The answer arrived, and the helper asks again.
    Returned,
    /// The owner took the answer back.
    TakenBack,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    Question {
        card: Arc<Card>,
        drawn: Drawn,
        recommendation: Option<Arc<Recommendation>>,
    },
    Unreadable {
        version: u64,
        reason: Refusal,
    },
    Undelivered {
        card: Option<Arc<Card>>,
        state: State,
        /// The label of the choice that was sent.
        choice: String,
        can_take_back: bool,
    },
    Notice(Blocked),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) key: Key,
    /// When it began to wait, in milliseconds since 1970.
    pub(crate) since_ms: u64,
    pub(crate) flag: Option<Flag>,
    pub(crate) content: Content,
}

impl Item {
    pub(crate) fn host(&self) -> &str {
        self.key.host()
    }

    pub(crate) fn card(&self) -> Option<&Arc<Card>> {
        match &self.content {
            Content::Question { card, .. } => Some(card),
            Content::Undelivered { card, .. } => card.as_ref(),
            Content::Unreadable { .. } | Content::Notice(_) => None,
        }
    }

    pub(crate) fn drawn(&self) -> Option<&Drawn> {
        match &self.content {
            Content::Question { drawn, .. } => Some(drawn),
            _ => None,
        }
    }

    pub(crate) fn recommendation(&self) -> Option<&Arc<Recommendation>> {
        match &self.content {
            Content::Question { recommendation, .. } => recommendation.as_ref(),
            _ => None,
        }
    }

    /// The session and terminal that ask, when they are certain.
    pub(crate) fn terminal(&self) -> Option<(&str, &str)> {
        if let Content::Notice(blocked) = &self.content {
            return Some((&blocked.session, &blocked.terminal));
        }
        let (session, terminal) = self.card()?.terminal.as_ref()?;
        Some((session, terminal))
    }
}

impl Deck {
    pub(super) fn questions(&self, host: &str, state: &Host, items: &mut Vec<Item>) {
        let Some(boot) = &state.snapshot.boot else {
            return;
        };
        for (&number, slot) in &state.snapshot.slots {
            match &slot.body {
                Body::Open(card) => {
                    // Queued just now, or known from the ledger.
                    let on_its_way = self.sent.values().any(|sent| sent.card.id == card.id)
                        || state
                            .snapshot
                            .answers
                            .iter()
                            .any(|entry| entry.drawn.id == card.id && !entry.state.settled());
                    if on_its_way {
                        continue;
                    }
                    items.push(Item {
                        key: question(host, card),
                        since_ms: card.created_ms,
                        flag: None,
                        content: Content::Question {
                            card: card.clone(),
                            drawn: Drawn {
                                host: host.to_owned(),
                                boot: boot.clone(),
                                slot: number,
                                version: slot.version,
                                id: card.id.clone(),
                                digest: card.digest.clone(),
                            },
                            recommendation: state
                                .snapshot
                                .recommendations
                                .get(&number)
                                .filter(|recommendation| recommendation.is_for(card))
                                .cloned(),
                        },
                    });
                }
                Body::Unreadable(reason) => items.push(Item {
                    key: Key::Unreadable {
                        host: host.to_owned(),
                        slot: number,
                    },
                    since_ms: NO_TIME,
                    flag: None,
                    content: Content::Unreadable {
                        version: slot.version,
                        reason: *reason,
                    },
                }),
                _ => {}
            }
        }
    }

    pub(super) fn undelivered(&self, host: &str, state: &Host, items: &mut Vec<Item>) {
        for entry in &state.snapshot.answers {
            // An answer of an earlier run is about to be settled by a fence.
            let told = match entry.state {
                State::Late => true,
                State::Unknown => !entry.is_earlier(),
                _ => false,
            };
            if !told {
                continue;
            }
            let sent = self.sent.get(&entry.ticket);
            items.push(Item {
                key: Key::Undelivered {
                    host: host.to_owned(),
                    ticket: entry.ticket,
                },
                since_ms: sent.map_or(NO_TIME, |sent| sent.card.created_ms),
                flag: None,
                content: Content::Undelivered {
                    card: sent.map(|sent| sent.card.clone()),
                    state: entry.state,
                    choice: sent.map_or_else(|| entry.reply.choice.clone(), |s| s.label.clone()),
                    can_take_back: entry.can_take_back(),
                },
            });
        }
    }

    /// Terminals that wait and have no open card, once each: the same
    /// terminal is also in the list of a host that added its machine
    /// (`box/t7`).
    pub(super) fn notices(&mut self, now: Instant, now_ms: u64, items: &mut Vec<Item>) {
        let mut waiting = BTreeMap::new();
        for (host, state) in &self.hosts {
            for blocked in state.blocked.iter().chain(&state.snapshot.blocked) {
                if self.has_card(host, state, blocked) || self.listed_at_home(blocked) {
                    continue;
                }
                let key = Key::Notice {
                    host: host.clone(),
                    session: blocked.session.clone(),
                    terminal: blocked.terminal.clone(),
                };
                let since = self.waiting.get(&key).copied().unwrap_or((now, now_ms));
                if waiting.insert(key.clone(), since).is_none()
                    && now.saturating_duration_since(since.0) >= SETTLE
                {
                    items.push(Item {
                        key,
                        since_ms: since.1,
                        flag: None,
                        content: Content::Notice(blocked.clone()),
                    });
                }
            }
        }
        self.waiting = waiting;
    }

    /// Whether the question of `blocked` is a card, or was answered and not
    /// yet taken by the helper.
    fn has_card(&self, host: &str, state: &Host, blocked: &Blocked) -> bool {
        let here = |card: &Arc<Card>| {
            card.terminal.as_ref().is_some_and(|(session, terminal)| {
                *session == blocked.session && *terminal == blocked.terminal
            })
        };
        state.snapshot.slots.values().any(|slot| match &slot.body {
            Body::Open(card) => here(card),
            Body::Answered(settled) => self
                .known
                .get(&(host.to_owned(), settled.id.clone()))
                .is_some_and(here),
            _ => false,
        })
    }

    /// Whether `blocked`, a terminal of another machine, is one that a
    /// connected host lists as its own.
    fn listed_at_home(&self, blocked: &Blocked) -> bool {
        let Some((_, address)) = crate::core::other_machine(&blocked.terminal) else {
            return false;
        };
        blocked.pid.is_some()
            && self
                .hosts
                .values()
                .flat_map(|host| host.blocked.iter().chain(&host.snapshot.blocked))
                .any(|own| own.terminal == address && own.pid == blocked.pid)
    }
}

/// The card of `card` on `host`.
pub(super) fn question(host: &str, card: &Card) -> Key {
    Key::Question {
        host: host.to_owned(),
        id: card.id.clone(),
        digest: card.digest.clone(),
    }
}

/// A card's name in one line.
pub(crate) fn title(card: &Card) -> String {
    let first = |text: &str| text.lines().next().unwrap_or_default().trim().to_owned();
    let command = first(&card.question.command);
    if !command.is_empty() {
        return command;
    }
    match card.question.files.first() {
        Some(file) => file.path.clone(),
        None => card
            .question
            .asks
            .first()
            .map_or_else(|| card.question.title.clone(), |ask| first(&ask.question)),
    }
}

/// What the owner should look at again; empty when the words are the same.
pub(crate) fn differences(old: &Card, new: &Card) -> Vec<Part> {
    if old.digest == new.digest {
        return Vec::new();
    }
    let (a, b) = (&old.question, &new.question);
    let mut parts = [
        (Part::Title, a.title != b.title),
        (Part::Command, a.command != b.command),
        (Part::Files, a.files != b.files),
        (
            Part::Details,
            a.body != b.body || a.agent_note != b.agent_note,
        ),
        (Part::Options, a.asks != b.asks),
        (Part::Choices, old.choices != new.choices),
        (Part::Context, a.context != b.context),
        (Part::Folder, old.cwd != new.cwd),
    ]
    .into_iter()
    .filter_map(|(part, differs)| differs.then_some(part))
    .collect::<Vec<_>>();
    if parts.is_empty() {
        parts.push(Part::Other);
    }
    parts
}
