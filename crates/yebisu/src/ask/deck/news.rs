//! What became of the answers: which cards come back and why, what only a
//! line tells of, and what was decided without this device.
use super::{
    Deck, Flag, Key, Sent,
    items::{differences, question, title},
};
use crate::ask::{
    ledger::{Entry, State},
    model::{Card, Settled, Slot, Why},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// "Tonight", for questions that keep coming back.
const NIGHT_MS: u64 = 12 * 60 * 60 * 1000;
/// Answers remembered for it.
const MAX_REPEATS: usize = 4096;
/// Notes kept for the owner to read; the oldest go first.
const MAX_NOTES: usize = 16;
const MAX_ELSEWHERE: usize = 256;
/// Characters of a question in a note: it has to fit in two lines.
const NOTE_CHARS: usize = 80;

/// News of one answer, for the record on the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct News {
    pub(crate) host: String,
    pub(crate) entry: Entry,
}

/// How an answer ended that no card tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    /// It had no effect.
    Superseded(Why),
    /// Nothing was sent: the question no longer waits.
    Gone,
    /// It was written, and the slot was used for something else before a
    /// receipt was seen.
    Unseen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) ending: Ending,
    /// The question in one line; empty when it is not known.
    pub(crate) title: String,
    /// The words of the choice.
    pub(crate) choice: String,
}

/// A question that no answer of this device decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Elsewhere {
    pub(crate) host: String,
    /// Empty when the question was never seen here.
    pub(crate) title: String,
    /// Who says to have answered; empty for the terminal.
    pub(crate) from: String,
    pub(crate) choice: String,
    pub(crate) at_ms: u64,
}

/// What was done since the deck opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) answered: usize,
    pub(crate) delivered: usize,
    pub(crate) elsewhere: usize,
    /// Answers that had no effect or whose end is not known.
    pub(crate) problems: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Record {
    pub(crate) tally: Tally,
    notes: Vec<Note>,
    elsewhere: Vec<Elsewhere>,
    /// Marks of this device's answers, of earlier runs too.
    own: BTreeSet<String>,
    /// Settled questions that were looked at already, by host and id.
    decided: BTreeSet<(String, String)>,
    /// Answers whose delivery was told.
    delivered: BTreeSet<u64>,
    /// When questions of each kind were answered.
    answered: BTreeMap<String, Vec<u64>>,
}

impl Record {
    pub(crate) fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The owner has read this one, the oldest, which was on the screen.
    pub(crate) fn note_read(&mut self, read: &Note) {
        if self.notes.first() == Some(read) {
            self.notes.remove(0);
        }
    }

    pub(crate) fn elsewhere(&self) -> &[Elsewhere] {
        &self.elsewhere
    }

    /// What the record on the device says of earlier runs: own marks, and
    /// kind and time of what was answered.
    pub(crate) fn earlier(
        &mut self,
        own: impl IntoIterator<Item = String>,
        repeats: impl IntoIterator<Item = (String, u64)>,
    ) {
        self.own.extend(own);
        for (key, at) in repeats {
            self.remember(&key, at);
        }
    }

    pub(super) fn note(&mut self, ending: Ending, card: Option<&Card>, choice: &str) {
        if self.notes.len() >= MAX_NOTES {
            self.notes.remove(0);
        }
        self.notes.push(Note {
            ending,
            title: card.map_or_else(String::new, |card| {
                crate::ask::text::line(&title(card), NOTE_CHARS).text
            }),
            choice: choice.to_owned(),
        });
    }

    fn remember(&mut self, key: &str, at: u64) {
        if self.answered.len() >= MAX_REPEATS && !self.answered.contains_key(key) {
            return;
        }
        let times = self.answered.entry(key.to_owned()).or_default();
        times.retain(|earlier| at.saturating_sub(*earlier) < NIGHT_MS);
        if times.len() < MAX_REPEATS {
            times.push(at);
        }
    }

    pub(super) fn answered_tonight(&self, key: &str, now_ms: u64) -> usize {
        self.answered.get(key).map_or(0, |at| {
            at.iter()
                .filter(|at| now_ms.saturating_sub(**at) < NIGHT_MS)
                .count()
        })
    }
}

impl Deck {
    /// Takes in what became of the answers and marks the cards that come
    /// back.
    pub(super) fn settle(&mut self, now_ms: u64) -> Vec<News> {
        let mut news = Vec::new();
        let mut settled = Vec::new();
        for (host, state) in &mut self.hosts {
            for entry in &state.snapshot.answers {
                self.record.own.insert(entry.answer_id.clone());
                if entry.received && self.record.delivered.insert(entry.ticket) && !entry.told {
                    self.record.tally.delivered += 1;
                    let sent = self.sent.get(&entry.ticket);
                    if let Some(repeat) = sent.and_then(|sent| sent.card.repeat.as_ref()) {
                        self.record.remember(&repeat.key, now_ms);
                    }
                    if entry.state == State::Received {
                        news.push(News {
                            host: host.clone(),
                            entry: entry.clone(),
                        });
                    }
                }
            }
            let ended = state
                .snapshot
                .answers
                .extract_if(.., |entry| entry.state.settled());
            settled.extend(ended.map(|entry| News {
                host: host.clone(),
                entry,
            }));
        }
        self.ended.clear();
        for ended in settled {
            self.ended.insert(ended.entry.ticket, ended.entry.state);
            self.record.delivered.remove(&ended.entry.ticket);
            let sent = self.sent.remove(&ended.entry.ticket);
            self.end(&ended, sent.as_ref());
            news.push(ended);
        }
        news
    }

    fn end(&mut self, ended: &News, sent: Option<&Sent>) {
        let entry = &ended.entry;
        let card = sent.map(|sent| sent.card.as_ref());
        let label = sent.map_or(entry.reply.choice.as_str(), |sent| &sent.label);
        let mut flag = |flag| {
            let key = Key::Question {
                host: ended.host.clone(),
                id: entry.drawn.id.clone(),
                digest: entry.drawn.digest.clone(),
            };
            self.flags.insert(key, flag);
        };
        match entry.state {
            State::NotSent(reason) => flag(Flag::NotSent(reason)),
            State::Returned => flag(Flag::Returned),
            State::TakenBack => flag(Flag::TakenBack),
            State::Changed => {
                let there = self
                    .hosts
                    .get(&ended.host)
                    .and_then(|host| host.open(&entry.drawn.id));
                match (there, card) {
                    (Some(there), Some(card)) => {
                        let flag = Flag::Changed {
                            parts: differences(card, there),
                            answered: true,
                        };
                        let key = question(&ended.host, there);
                        self.flags.insert(key, flag);
                    }
                    // An answer of an earlier run: its card is just a card.
                    (Some(_), None) => {}
                    (None, _) => self.record.note(Ending::Gone, card, label),
                }
            }
            State::Superseded(why) => {
                self.record.tally.problems += 1;
                self.record.note(Ending::Superseded(why), card, label);
            }
            State::Unseen if !entry.received => {
                self.record.tally.problems += 1;
                self.record.note(Ending::Unseen, card, label);
            }
            _ => return,
        }
        // The card waits for another answer, so this one does not count.
        let again = matches!(
            entry.state,
            State::NotSent(_) | State::Returned | State::TakenBack | State::Changed
        );
        if again {
            self.record.tally.answered = self.record.tally.answered.saturating_sub(1);
        }
    }

    /// Notes the questions that were settled by no answer of this device.
    pub(super) fn elsewhere(&mut self, now_ms: u64) {
        for (host, state) in &self.hosts {
            let settled = state
                .snapshot
                .slots
                .values()
                .filter_map(|slot: &Arc<Slot>| slot.settled());
            for settled in settled {
                let key = (host.clone(), settled.id.clone());
                if self.record.decided.contains(&key) || own(&self.record.own, settled) {
                    continue;
                }
                let card = self.known.get(&key);
                if self.record.elsewhere.len() >= MAX_ELSEWHERE {
                    self.record.elsewhere.remove(0);
                }
                self.record.elsewhere.push(Elsewhere {
                    host: host.clone(),
                    title: card.map_or_else(String::new, |card| title(card)),
                    from: settled.from.clone().unwrap_or_default(),
                    choice: settled.choice.clone().unwrap_or_default(),
                    at_ms: settled.at_ms.unwrap_or(now_ms),
                });
                self.record.tally.elsewhere += usize::from(card.is_some());
                self.record.decided.insert(key);
            }
        }
        let hosts = &self.hosts;
        self.record
            .decided
            .retain(|(host, id)| match hosts.get(host) {
                Some(state) if state.read() => state.settled(id).is_some(),
                _ => true,
            });
    }
}

fn own(own: &BTreeSet<String>, settled: &Settled) -> bool {
    settled
        .answer_id
        .as_ref()
        .is_some_and(|answer_id| own.contains(answer_id))
}
