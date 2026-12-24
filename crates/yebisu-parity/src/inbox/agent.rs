//! One agent from list to list: when its state changed, and which change is
//! news. News is about a stop: the agent stopped working, to wait or because
//! it finished. On hosts with turns the stop is the turn; elsewhere the stops
//! are counted here.
use super::{Group, Herdr, News, Report, Word};

/// One listed agent. Its report has clean texts (`store`).
#[derive(Clone, Debug)]
pub(super) struct Agent {
    pub(super) report: Report,
    /// When its state changed; 0 when that was before the first list.
    pub(super) since_ms: u64,
    /// The stop its state belongs to.
    stops: u64,
    /// The status of that stop is here and its turn is still to come.
    owed: bool,
    /// The last stop that was news, shown or watched.
    told: Option<u64>,
    /// What it was before it began to work, while it works.
    rested: Option<Rest>,
}

/// A calm agent just before it began to work.
#[derive(Clone, Copy, Debug)]
struct Rest {
    /// When the work began.
    until_ms: u64,
    since_ms: u64,
    unread: bool,
}

/// Work shorter than this is no turn: an agent that only loads its tools
/// again says so for some 75 ms. An answer takes longer.
const SHORTEST_TURN_MS: u64 = 1_000;

/// What counts as the same turn for a screen that stays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stamp {
    Turn(u64),
    Change(u64),
    Stop(u64),
}

impl Agent {
    /// The agent after `report`, and the banner that this change deserves.
    /// `unread` is `report`'s; `settled`: its host was listed before, so a
    /// new agent is news; `looking`: it is drawn in front of the person.
    pub(super) fn step(
        prev: Option<&Self>,
        report: Report,
        unread: bool,
        settled: bool,
        looking: bool,
        now_ms: u64,
    ) -> (Self, Option<News>) {
        let mut next = Self {
            stops: report.turn.unwrap_or(0),
            since_ms: if settled { now_ms } else { 0 },
            owed: false,
            told: None,
            rested: None,
            report,
        };
        let word = next.report.word;
        let news = match prev {
            None => (settled && word.needs_you()).then_some(News::NeedsYou),
            Some(prev) => next.follow(prev, unread, now_ms),
        };
        // At most one banner per stop, and none later for one that was watched.
        let news = news.filter(|_| next.told != Some(next.stops));
        if news.is_some() {
            next.told = Some(next.stops);
        }
        (next, news.filter(|_| !looking))
    }

    /// `report` ends work that was too short to be a turn: whether the agent
    /// was unread before it. The time of two lists at one instant is unknown.
    pub(super) fn blink(&self, report: &Report, now_ms: u64) -> Option<bool> {
        let rest = self.rested.filter(|_| report.word.calm())?;
        let worked = now_ms.saturating_sub(rest.until_ms);
        (1..SHORTEST_TURN_MS)
            .contains(&worked)
            .then_some(rest.unread)
    }

    /// Notes what the agent was when it begins to work.
    pub(super) fn note_rest(&mut self, prev: Option<&Self>, was_unread: bool, now_ms: u64) {
        self.rested = prev
            .filter(|_| self.report.word == Word::Working)
            .and_then(|prev| {
                prev.rested.or_else(|| {
                    prev.report.word.calm().then_some(Rest {
                        until_ms: now_ms,
                        since_ms: prev.since_ms,
                        unread: was_unread,
                    })
                })
            });
    }

    /// The agent goes on resting as before the short work: no news of it,
    /// and its row keeps its place.
    pub(super) fn rest_again(&mut self, prev: &Self) {
        if let Some(rest) = prev.rested {
            self.since_ms = rest.since_ms;
            self.told = Some(self.stops);
        }
    }

    fn follow(&mut self, prev: &Self, unread: bool, now_ms: u64) -> Option<News> {
        let (was, word) = (prev.report.word, self.report.word);
        let left = was == Word::Working && word != Word::Working;
        // `stopped`: this list has a stop's turn. `again`: it is a stop that
        // no status announced before.
        let (stopped, again) = match (prev.report.turn, self.report.turn) {
            (Some(before), Some(turn)) => {
                let rose = turn.saturating_sub(before);
                self.owed = rose == 0 && (left || prev.owed);
                self.stops = turn.saturating_add(u64::from(self.owed));
                self.told = prev.told;
                (rose > 0, rose > u64::from(prev.owed))
            }
            // Turns are new here: nothing to compare them with.
            (None, Some(_)) => (false, false),
            (_, None) => {
                let stopped = left || missed_stop(&prev.report, &self.report);
                self.stops = prev.stops.saturating_add(u64::from(stopped));
                self.told = prev.told;
                (stopped, stopped)
            }
        };
        // Done and Idle are one state: reading a row does not move it.
        let kind = |word: Word| (word.needs_you(), word.calm());
        if kind(was) == kind(word) && !again {
            self.since_ms = prev.since_ms;
        } else {
            self.since_ms = now_ms;
        }
        if word.needs_you() {
            (!was.needs_you() || again).then_some(News::NeedsYou)
        } else {
            (stopped && unread).then_some(News::Done)
        }
    }

    /// The turn, change or stop a look at the screen is good for.
    pub(super) fn stamp(&self) -> Stamp {
        match (self.report.key.herdr, self.report.turn) {
            (Herdr::One, _) => Stamp::Change(self.report.seq),
            (Herdr::Two, Some(turn)) => Stamp::Turn(turn),
            (Herdr::Two, None) => Stamp::Stop(self.stops),
        }
    }

    /// The turn its news belongs to, on hosts with turns.
    pub(super) fn turn(&self) -> Option<u64> {
        self.report.turn.map(|_| self.stops)
    }

    /// The row's group.
    pub(super) fn group(&self, unread: bool) -> Group {
        match self.report.word {
            Word::Blocked | Word::Error => Group::NeedsYou,
            Word::Working => Group::Working,
            _ if unread => Group::Done,
            _ => Group::Idle,
        }
    }

    /// Its message, or what it waits for while it is blocked.
    pub(super) fn detail(&self) -> Option<String> {
        self.report.message.clone().or_else(|| {
            let blocked = self.report.word == Word::Blocked;
            let blocker = self.report.blocker.filter(|_| blocked);
            blocker?.label().map(str::to_owned)
        })
    }
}

/// Without turns: whether the agent worked and stopped between two lists.
fn missed_stop(prev: &Report, next: &Report) -> bool {
    let (was, word) = (prev.word, next.word);
    (was.calm() && word.needs_you())
        || (was == Word::Blocked && word.calm())
        || (next.key.herdr == Herdr::One
            && if was == word {
                prev.seq != next.seq
            } else {
                word == Word::Done
            })
}
