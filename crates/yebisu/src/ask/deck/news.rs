//! What became of the answers: which cards come back and why, what only a
//! line tells of, and what was decided without this device.
use super::{
    Deck, Flag, Key, Sent,
    items::{differences, question, title},
};
use crate::ask::{
    ledger::{DELIVERY, Entry, State},
    model::{Body, Card, RELEASE, Settled, Why},
    notice::Place,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

/// "Tonight", for questions that keep coming back.
const NIGHT_MS: u64 = 12 * 60 * 60 * 1000;
/// Answers remembered for it.
const MAX_REPEATS: usize = 4096;
const MAX_ELSEWHERE: usize = 256;
/// Characters of a question and of an answer in a note: it has to fit in two
/// lines.
const NOTE_CHARS: usize = 80;
const CHOICE_CHARS: usize = 40;

/// News of one answer, for the record on the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct News {
    pub(crate) host: String,
    pub(crate) entry: Entry,
    /// A note tells of it, and the owner has not read that yet.
    pub(crate) noted: bool,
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
    pub(crate) host: String,
    /// The mark of the answer it is about, when the record on the device has
    /// it: it says there when the note was read.
    pub(crate) answer_id: Option<String>,
    /// The question in one line; empty for an answer of an earlier run.
    pub(crate) title: String,
    /// The words of the choice.
    pub(crate) choice: String,
}

/// A question that no answer of this device decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Elsewhere {
    pub(crate) host: String,
    pub(crate) id: String,
    /// Empty when the question was never seen here.
    pub(crate) title: String,
    /// Who says to have answered; empty for the terminal.
    pub(crate) from: String,
    pub(crate) choice: String,
    pub(crate) at_ms: u64,
    /// It was noted since the deck opened.
    pub(crate) lately: bool,
}

/// An answer of this visit that is in a ledger and did not come back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Given {
    delivered: bool,
    no_effect: bool,
}

/// What was done since the deck opened, counted from the answers themselves:
/// one that comes back is in no count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) answered: usize,
    pub(crate) delivered: usize,
    pub(crate) elsewhere: usize,
    /// Answers that had no effect.
    pub(crate) problems: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Record {
    notes: Vec<Note>,
    elsewhere: Vec<Elsewhere>,
    /// Marks of this device's answers, of earlier runs too.
    own: BTreeSet<String>,
    /// Answers whose delivery was told.
    delivered: BTreeSet<u64>,
    /// When questions of each kind were answered.
    answered: BTreeMap<String, Vec<u64>>,
}

impl Record {
    pub(crate) fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The owner has read this one, the oldest, which was on the screen. The
    /// mark of its answer, for the record on the device.
    pub(crate) fn note_read(&mut self, read: &Note) -> Option<String> {
        if self.notes.first() != Some(read) {
            return None;
        }
        self.notes.remove(0).answer_id
    }

    /// Notes the record on the device does not have yet: each gets a mark of
    /// its own from `mark`, and the host it is about is handed back with it.
    pub(crate) fn unrecorded(
        &mut self,
        mut mark: impl FnMut() -> Option<String>,
    ) -> Vec<(String, String)> {
        let notes = self.notes.iter_mut();
        let new = notes.filter(|note| note.answer_id.is_none());
        let marked = new.filter_map(|note| {
            note.answer_id = mark();
            Some((note.host.clone(), note.answer_id.clone()?))
        });
        marked.collect()
    }

    /// The deck opened.
    pub(super) fn visit(&mut self) {
        for decided in &mut self.elsewhere {
            decided.lately = false;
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

    /// An answer of an earlier run that ended and that the owner was not
    /// told of.
    pub(crate) fn untold(&mut self, host: &str, answer_id: String, ending: Ending) {
        self.note(ending, host, None, "");
        if let Some(note) = self.notes.last_mut() {
            note.answer_id = Some(answer_id);
        }
    }

    pub(super) fn note(&mut self, ending: Ending, host: &str, card: Option<&Card>, choice: &str) {
        use crate::ask::text::line;
        self.notes.push(Note {
            ending,
            host: host.to_owned(),
            answer_id: None,
            title: card.map_or_else(String::new, |card| line(&title(card), NOTE_CHARS).text),
            choice: line(choice, CHOICE_CHARS).text,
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
    pub(crate) fn tally(&self) -> Tally {
        let given = self.given.values();
        let elsewhere = self.record.elsewhere.iter();
        Tally {
            answered: self.held.len() + self.given.len(),
            delivered: given.clone().filter(|given| given.delivered).count(),
            elsewhere: elsewhere
                .filter(|one| one.lately && !one.title.is_empty())
                .count(),
            problems: given.filter(|given| given.no_effect).count(),
        }
    }

    /// Takes in what became of the answers and marks the cards that come
    /// back.
    pub(super) fn settle(&mut self, now_ms: u64) -> Vec<News> {
        let mut news = Vec::new();
        let mut settled = Vec::new();
        for (host, state) in &mut self.hosts {
            for entry in &state.snapshot.answers {
                self.record.own.insert(entry.answer_id.clone());
                if entry.received && self.record.delivered.insert(entry.ticket) && !entry.told {
                    if let Some(given) = self.given.get_mut(&entry.ticket) {
                        given.delivered = true;
                    }
                    let sent = self.sent.get(&entry.ticket);
                    if let Some(repeat) = sent.and_then(|sent| sent.card.repeat.as_ref()) {
                        self.record.remember(&repeat.key, now_ms);
                    }
                    if entry.state == State::Received {
                        news.push(News {
                            host: host.clone(),
                            entry: entry.clone(),
                            noted: false,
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
                noted: false,
            }));
        }
        self.ended.clear();
        for mut ended in settled {
            self.ended.insert(ended.entry.ticket, ended.entry.state);
            self.record.delivered.remove(&ended.entry.ticket);
            let sent = self.sent.remove(&ended.entry.ticket);
            self.end(&mut ended, sent);
            news.push(ended);
        }
        news
    }

    /// The card waits for another answer, so this one does not count.
    pub(super) fn came_back(&mut self, key: Key, flag: Flag, sent: Option<Sent>) {
        self.flags.insert(key.clone(), flag);
        self.back.insert(key, sent);
    }

    fn end(&mut self, ended: &mut News, sent: Option<Sent>) {
        let (host, entry) = (ended.host.clone(), &ended.entry);
        let key = || Key::Question {
            host: host.clone(),
            id: entry.drawn.id.clone(),
            digest: entry.drawn.digest.clone(),
        };
        let back = match entry.state {
            State::NotSent(reason) => Some(Flag::NotSent(reason)),
            State::Returned => Some(Flag::Returned),
            State::TakenBack => Some(Flag::TakenBack),
            _ => None,
        };
        if let Some(flag) = back {
            self.given.remove(&entry.ticket);
            return self.came_back(key(), flag, sent);
        }
        let card = sent.as_ref().map(|sent| sent.card.as_ref());
        // What an earlier run was told by its key has no words here.
        let label = sent.as_ref().map_or("", |sent| sent.label.as_str());
        let notes = self.record.notes.len();
        match entry.state {
            State::Changed => {
                self.given.remove(&entry.ticket);
                let there = self.hosts.get(&host);
                let there = there.and_then(|host| host.open(&entry.drawn.id));
                match (there, card) {
                    (Some(there), Some(card)) => {
                        let flag = Flag::Changed {
                            parts: differences(card, there),
                            answered: true,
                        };
                        let key = question(&host, there);
                        self.came_back(key, flag, sent.clone());
                    }
                    // An answer of an earlier run: its card is just a card.
                    (Some(_), None) => {}
                    (None, _) => self.record.note(Ending::Gone, &host, card, label),
                }
                return;
            }
            State::Superseded(why) => {
                if let Some(given) = self.given.get_mut(&entry.ticket) {
                    given.no_effect = true;
                }
                let ending = Ending::Superseded(why);
                self.record.note(ending, &host, card, label);
            }
            State::Unseen if !entry.received => {
                self.record.note(Ending::Unseen, &host, card, label);
            }
            _ => {}
        }
        // The words went out with it.
        let question = (host, entry.drawn.id.clone());
        if let Some(kept) = self.words.get_mut(&question) {
            let reply = &entry.reply;
            let given = reply.answers.iter().map(|given| &given.text);
            let sent = reply.text.iter().chain(given).collect::<Vec<_>>();
            kept.retain(|_, words| !sent.contains(&&*words));
        }
        if self.record.notes.len() > notes {
            ended.noted = true;
            if let Some(note) = self.record.notes.last_mut() {
                note.answer_id = Some(ended.entry.answer_id.clone());
            }
        }
    }

    /// Notes the questions that no answer of this device decided: one line
    /// for each, for as long as it is true. Only what the helper took or the
    /// terminal decided is a decision; an answer that stands in its slot is
    /// none yet.
    pub(super) fn elsewhere(&mut self, now: Instant, now_ms: u64) {
        let mut untaken = BTreeMap::new();
        for (host, state) in &self.hosts {
            for slot in state.snapshot.slots.values() {
                let Some(id) = slot.id() else {
                    continue;
                };
                let key = (host.clone(), id.to_owned());
                let (settled, terminal) = match &slot.body {
                    Body::Answered(settled) if !own(&self.record.own, settled) => {
                        let since = self.untaken.get(&key).copied().unwrap_or(now);
                        untaken.insert(key.clone(), since);
                        (None, false)
                    }
                    // One that was given back to its terminal waits there.
                    Body::Received(settled) | Body::Applied(settled) => {
                        let decided = settled.choice.as_deref() != Some(RELEASE);
                        (decided.then_some(settled), false)
                    }
                    Body::Superseded(settled, Why::Terminal) => (Some(settled), true),
                    _ => (None, false),
                };
                // What the owner answered here has a note of its own.
                let settled = settled.filter(|settled| !own(&self.record.own, settled));
                let lines = &mut self.record.elsewhere;
                let at = lines
                    .iter()
                    .position(|one| one.host == *host && one.id == id);
                let Some(settled) = settled else {
                    if let Some(at) = at {
                        lines.remove(at);
                    }
                    continue;
                };
                let card = self.known.get(&key);
                let text = |text: &Option<String>| {
                    let text = text.clone().unwrap_or_default();
                    if terminal { String::new() } else { text }
                };
                let line = Elsewhere {
                    host: host.clone(),
                    id: id.to_owned(),
                    title: card.map_or_else(String::new, |card| title(card)),
                    from: text(&settled.from),
                    choice: text(&settled.choice),
                    at_ms: settled.at_ms.unwrap_or(now_ms),
                    lately: at.is_none_or(|at| lines[at].lately),
                };
                match at {
                    Some(at) => lines[at] = line,
                    None => {
                        if lines.len() >= MAX_ELSEWHERE {
                            lines.remove(0);
                        }
                        lines.push(line);
                    }
                }
            }
        }
        self.untaken = untaken;
    }

    /// Answers of other devices that stood in their slots of `host` for
    /// longer than a helper needs to take one: those questions still wait.
    pub(crate) fn untaken(&self, host: &str, now: Instant) -> usize {
        let old = |since: &Instant| now.saturating_duration_since(*since) >= DELIVERY;
        let untaken = self.untaken.iter();
        untaken
            .filter(|((on, _), since)| on == host && old(since))
            .count()
    }

    /// Answers for `host` that did not count, and whose cards cannot be shown
    /// while it is not read.
    pub(crate) fn unsent(&self, host: &str) -> usize {
        let back = self.back.keys().filter(|key| key.host() == host);
        back.filter(|key| !self.items.contains_key(key)).count()
    }

    /// Answers of an earlier run to `host` in its ledger that nobody knows
    /// the end of.
    pub(crate) fn earlier(&self, host: &str) -> usize {
        let state = self.hosts.get(host);
        let entries = state.into_iter().flat_map(|host| &host.snapshot.answers);
        let open = entries.filter(|entry| entry.is_earlier() && entry.state.on_the_way());
        open.count()
    }

    /// Answers to `host` that nobody confirmed and whose cards the owner put
    /// away.
    pub(crate) fn put_away(&self, host: &str) -> usize {
        let keys = self.dismissed.keys().filter(|key| key.host() == host);
        keys.filter(|key| matches!(key, Key::Undelivered { .. }))
            .count()
    }

    /// Terminals that wait in spaces of `host` the app does not show, and
    /// that no card and no notice is about.
    pub(crate) fn unshown(&self, host: &str, now: Instant) -> usize {
        let Some(state) = self.hosts.get(host) else {
            return 0;
        };
        let told = |place: &Place| {
            let records = state.agents.iter().flat_map(|agents| &agents.waiting);
            let mut records = records.map(|record| (&record.session, &record.terminal));
            self.has_card(host, state, place, now)
                || matches!(place, Place::Terminal { session, terminal }
                    if records.any(|record| record == (session, terminal)))
        };
        state.hidden.iter().filter(|place| !told(place)).count()
    }
}

fn own(own: &BTreeSet<String>, settled: &Settled) -> bool {
    settled
        .answer_id
        .as_ref()
        .is_some_and(|answer_id| own.contains(answer_id))
}
