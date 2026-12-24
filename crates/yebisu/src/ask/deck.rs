//! Which card is on the screen, in what order they come, and what comes back
//! (docs/answer-deck.md, docs/answer-deck-screen.md). No GPUI type and no
//! clock of its own, so every rule is tested directly; `shell/deck.rs` draws
//! it.
//!
//! While the deck is open its order is frozen (`order.rs`) and the card on
//! the screen (`Front`) is a copy: news about it can only take its buttons
//! away, never put another card in its place. An answer is held for `HOLD`
//! before it goes to the ledger, so it can be undone, and a question that
//! changes in that time gets nothing.
mod draft;
mod items;
mod news;
mod order;
pub(crate) mod press;

pub(crate) use draft::{Draft, Target};
pub(crate) use items::{Content, Flag, Item, Key, Part, title};
pub(crate) use news::{Elsewhere, Ending, News, Note, Tally};

use super::{
    book::Snapshot,
    ledger::{Drawn, NotSent},
    model::{Card, Settled},
    notice::Blocked,
};
use items::{NO_TIME, differences, question};
use order::Order;
use press::Answer;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// How long an answer can be undone before it is sent.
pub(crate) const HOLD: Duration = Duration::from_secs(2);
/// Return does nothing this long after a recommendation arrived.
const QUIET: Duration = Duration::from_millis(800);

/// Why nothing can be answered on the card that is still on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Void {
    /// The question says something else now; that is a card of its own.
    Changed,
    /// It was decided at the terminal or by another device.
    Elsewhere,
    /// It no longer waits.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    Live,
    /// Its host is being read again.
    Checking,
    Void(Void),
}

/// The card on the screen.
#[derive(Clone, Debug)]
pub(crate) struct Front {
    pub(crate) item: Item,
    pub(crate) standing: Standing,
    /// When it was first painted as it is now.
    since: Option<Instant>,
    /// Return stays dead until then.
    quiet: Option<Instant>,
}

/// Which edges of a row were on the screen: a row taller than the pane is
/// seen when both were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Edges {
    top: bool,
    bottom: bool,
}

/// How a card was looked at, kept while it waits.
#[derive(Clone, Debug, Default)]
struct Viewed {
    before: Duration,
    seen: Vec<Edges>,
}

/// What a card showed when it was answered, kept until the answer settles.
#[derive(Clone, Debug)]
struct Sent {
    card: Arc<Card>,
    label: String,
}

/// An answer that can still be undone.
#[derive(Clone, Debug)]
struct Held {
    key: Key,
    answer: Answer,
    at: Instant,
}

/// One host as the deck last read it.
#[derive(Clone, Debug, Default)]
struct Host {
    snapshot: Snapshot,
    /// The waiting terminals of the sessions the app shows.
    blocked: Vec<Blocked>,
}

impl Host {
    /// Only then is a missing card no card.
    fn read(&self) -> bool {
        self.snapshot.boot.is_some() && self.snapshot.loaded
    }

    /// The open question `id`, whatever it says.
    fn open(&self, id: &str) -> Option<&Arc<Card>> {
        self.snapshot
            .slots
            .values()
            .filter_map(|slot| slot.card())
            .find(|card| card.id == id)
    }

    fn settled(&self, id: &str) -> Option<&Settled> {
        self.snapshot
            .slots
            .values()
            .filter_map(|slot| slot.settled())
            .find(|settled| settled.id == id)
    }
}

/// What a frame of the deck is drawn from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    front: Option<(Item, Standing)>,
    waiting: usize,
    held: usize,
    on_the_way: usize,
    notes: usize,
    tally: Tally,
}

#[derive(Default)]
pub(crate) struct Deck {
    hosts: BTreeMap<String, Host>,
    /// Every card that waits, the one on the screen included while it is
    /// live.
    items: BTreeMap<Key, Item>,
    order: Order,
    open: bool,
    /// A card was shown since the deck opened.
    begun: bool,
    front: Option<Front>,
    held: Vec<Held>,
    viewed: BTreeMap<Key, Viewed>,
    flags: BTreeMap<Key, Flag>,
    sent: BTreeMap<u64, Sent>,
    /// Questions seen open, by host and id: for the words of what is decided
    /// elsewhere, and for the terminals they wait in.
    known: BTreeMap<(String, String), Arc<Card>>,
    dismissed: BTreeSet<Key>,
    /// When a terminal was first seen waiting without a card.
    waiting: BTreeMap<Key, (Instant, u64)>,
    /// When a card whose document names no time was first seen.
    seen: BTreeMap<Key, u64>,
    record: news::Record,
    draft: Draft,
    armed: Option<press::Armed>,
}

impl Deck {
    /// The newest reading of `host`.
    pub(crate) fn read(&mut self, host: &str, snapshot: Snapshot) {
        for card in snapshot.slots.values().filter_map(|slot| slot.card()) {
            self.known
                .insert((host.to_owned(), card.id.clone()), card.clone());
        }
        self.hosts.entry(host.to_owned()).or_default().snapshot = snapshot;
    }

    /// The waiting terminals the app's own sessions of `host` list.
    pub(crate) fn blocked(&mut self, host: &str, blocked: Vec<Blocked>) {
        self.hosts.entry(host.to_owned()).or_default().blocked = blocked;
    }

    /// Forgets hosts that are neither connected nor waited on.
    pub(crate) fn keep(&mut self, keep: impl Fn(&str) -> bool) {
        self.hosts.retain(|host, _| keep(host));
    }

    /// The deck comes on the screen: its order is fixed from now on, and it
    /// begins where it was left if that card still waits.
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.begun = false;
        self.record.tally = Tally::default();
        let items = self.items.values().collect::<Vec<_>>();
        self.order.arrange(&items);
        let left = self.front.take().map(|front| front.item.key);
        let next = left
            .filter(|key| self.items.contains_key(key))
            .or_else(|| self.order.first(&self.items));
        self.show(next);
    }

    /// The deck left the screen. The caller sends the answers it returns at
    /// once: nobody can undo them any more.
    pub(crate) fn close(&mut self, now: Instant) -> Vec<Answer> {
        self.leave(now);
        self.open = false;
        self.draft = Draft::default();
        self.release_held()
    }

    pub(crate) fn front(&self) -> Option<&Front> {
        self.front.as_ref()
    }

    pub(crate) fn current(&self) -> Option<&Item> {
        self.front.as_ref().map(|front| &front.item)
    }

    /// Cards and terminals that wait for the owner.
    pub(crate) fn waiting(&self) -> usize {
        self.items.len()
    }

    #[cfg(test)]
    pub(crate) fn items(&self) -> impl Iterator<Item = &Item> {
        self.items.values()
    }

    /// The cards that wait, in the order they come.
    #[cfg(test)]
    pub(crate) fn walk(&self) -> Vec<Key> {
        let keys = self.order.keys();
        keys.filter(|key| self.items.contains_key(key))
            .cloned()
            .collect()
    }

    /// The place of the card on the screen, from 1, and how many there are,
    /// those answered in this visit included.
    pub(crate) fn position(&self) -> (usize, usize) {
        let done = self.record.tally.answered;
        let front = self.front.as_ref().map(|front| &front.item.key);
        let mut place = 0;
        let mut count = 0;
        for key in self.order.keys() {
            if self.items.contains_key(key) || Some(key) == front {
                count += 1;
                if Some(key) == front {
                    place = count;
                }
            }
        }
        (done + place, done + count)
    }

    /// What a frame of the deck is drawn from: another value, another frame.
    pub(crate) fn shown(&self) -> Shown {
        Shown {
            front: self
                .front
                .as_ref()
                .map(|front| (front.item.clone(), front.standing)),
            waiting: self.items.len(),
            held: self.held.len(),
            on_the_way: self.on_the_way(),
            notes: self.record.notes().len(),
            tally: self.record.tally,
        }
    }

    /// Answers that can still be undone.
    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) fn held(&self) -> usize {
        self.held.len()
    }

    /// The label and the project of the newest one.
    pub(crate) fn last_held(&self) -> Option<(&str, &str)> {
        let answer = &self.held.last()?.answer;
        Some((&answer.label, answer.card.project_name()))
    }

    /// Answers nobody has confirmed yet.
    pub(crate) fn on_the_way(&self) -> usize {
        let entries = || self.hosts.values().flat_map(|host| &host.snapshot.answers);
        // Those that no reading of a ledger shows yet are, too.
        let queued = self
            .sent
            .keys()
            .filter(|ticket| entries().all(|entry| entry.ticket != **ticket));
        entries().filter(|entry| entry.state.on_the_way()).count() + queued.count()
    }

    /// Builds the cards again from the last readings. Returns the answers
    /// that were delivered or settled since; the caller records them and
    /// takes the settled ones out of their host's ledger.
    pub(crate) fn sync(&mut self, now: Instant, now_ms: u64) -> Vec<News> {
        let news = self.settle(now_ms);
        self.elsewhere(now_ms);
        let mut items = Vec::new();
        for (host, state) in &self.hosts {
            self.questions(host, state, &mut items);
            self.undelivered(host, state, &mut items);
        }
        self.notices(now, now_ms, &mut items);
        self.check_held(&items);
        items.retain(|item| {
            !self.dismissed.contains(&item.key) && self.held.iter().all(|h| h.key != item.key)
        });
        for item in &mut items {
            if item.since_ms == NO_TIME {
                item.since_ms = *self.seen.entry(item.key.clone()).or_insert(now_ms);
            }
            item.since_ms = item.since_ms.min(now_ms);
        }
        let items = items
            .into_iter()
            .map(|item| (item.key.clone(), item))
            .collect::<BTreeMap<_, _>>();
        let before = std::mem::replace(&mut self.items, items);
        self.follow(now);
        for (key, item) in &mut self.items {
            item.flag = self.flags.get(key).cloned();
        }
        if let Some(front) = &mut self.front {
            front.item.flag = self.flags.get(&front.item.key).cloned();
        }
        self.sort(&before);
        self.forget();
        news
    }

    /// Takes new cards into the order and those that are gone out of it.
    fn sort(&mut self, before: &BTreeMap<Key, Item>) {
        if !self.open {
            let items = self.items.values().collect::<Vec<_>>();
            self.order.arrange(&items);
            if let Some(front) = &self.front
                && !self.items.contains_key(&front.item.key)
            {
                self.front = None;
            }
            return;
        }
        let front = self.front.as_ref().map(|front| front.item.key.clone());
        let hosts = &self.hosts;
        self.order.retain(|key| {
            self.items.contains_key(key)
                || Some(key) == front.as_ref()
                // Its host is read again: it keeps its place.
                || hosts.get(key.host()).is_some_and(|host| !host.read())
        });
        if !self.begun {
            // Nothing was shown yet: the hosts were still being read.
            let items = self.items.values().collect::<Vec<_>>();
            self.order.arrange(&items);
            self.show(self.order.first(&self.items));
            return;
        }
        let mut new = self
            .items
            .values()
            .filter(|item| !before.contains_key(&item.key) && !self.order.contains(&item.key))
            .collect::<Vec<_>>();
        new.sort_by_key(|item| item.since_ms);
        for item in new {
            let back = item.flag.is_some() || matches!(item.key, Key::Undelivered { .. });
            self.order.add(item, back, front.as_ref());
        }
    }

    /// What the last reading means for the card on the screen: the same
    /// words at another version or on another connection are the same card,
    /// and everything else takes the buttons away.
    fn follow(&mut self, now: Instant) {
        let Some(front) = &mut self.front else {
            return;
        };
        let key = front.item.key.clone();
        let Some(item) = self.items.get(&key) else {
            let host = self.hosts.get(key.host());
            let standing = if host.is_some_and(Host::read) {
                Standing::Void(void(&key, host))
            } else {
                Standing::Checking
            };
            if matches!(front.standing, Standing::Void(_)) || front.standing == standing {
                return;
            }
            front.standing = standing;
            // A press on its way to a choice does not land on Next.
            front.since = None;
            self.armed = None;
            if standing == Standing::Void(Void::Changed)
                && let Some(old) = front.item.card()
                && let Some(new) = host.and_then(|host| host.open(&old.id))
            {
                let flag = Flag::Changed {
                    parts: differences(old, new),
                    answered: false,
                };
                self.flags.insert(question(key.host(), new), flag);
            }
            return;
        };
        if front.standing != Standing::Live || front.item.drawn() != item.drawn() {
            front.standing = Standing::Live;
            front.since = None;
            self.armed = None;
        }
        if front.item.recommendation() != item.recommendation() {
            front.quiet = Some(now + QUIET);
            self.armed = None;
        }
        if front.item != *item {
            front.item = item.clone();
            self.draft.suggest(&front.item);
        }
    }

    /// Drops the held answers whose question is no longer what was
    /// answered. The same words at another version are the same question.
    fn check_held(&mut self, items: &[Item]) {
        let mut dropped = Vec::new();
        self.held.retain_mut(|held| {
            if let Some(item) = items.iter().find(|item| item.key == held.key) {
                if let Some(drawn) = item.drawn() {
                    held.answer.drawn = drawn.clone();
                }
                return true;
            }
            let read = self.hosts.get(held.key.host()).is_some_and(Host::read);
            if read {
                dropped.push(held.answer.clone());
            }
            !read
        });
        for answer in dropped {
            self.record.tally.answered = self.record.tally.answered.saturating_sub(1);
            self.changed(&answer.drawn, &answer.card, &answer.label);
        }
    }

    /// Nothing was sent for `card`: its question says something else, or is
    /// gone.
    fn changed(&mut self, drawn: &Drawn, card: &Card, label: &str) {
        match self
            .hosts
            .get(&drawn.host)
            .and_then(|host| host.open(&drawn.id))
        {
            Some(there) => {
                let flag = Flag::Changed {
                    parts: differences(card, there),
                    answered: true,
                };
                let key = question(&drawn.host, there);
                self.flags.insert(key, flag);
            }
            None => self.record.note(Ending::Gone, Some(card), label),
        }
    }

    /// Answers whose time to be undone is over.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<Answer> {
        let due = self
            .held
            .extract_if(.., |held| now.saturating_duration_since(held.at) >= HOLD)
            .collect::<Vec<_>>();
        due.into_iter().map(|held| held.answer).collect()
    }

    /// All of them, whatever their time.
    pub(crate) fn release_held(&mut self) -> Vec<Answer> {
        let held = std::mem::take(&mut self.held);
        held.into_iter().map(|held| held.answer).collect()
    }

    /// The app can send nothing any more: the cards come back unanswered.
    pub(crate) fn drop_held(&mut self) {
        while self.undo() {}
    }

    /// Takes the newest answer back before it is sent; its card is on the
    /// screen again.
    pub(crate) fn undo(&mut self) -> bool {
        let Some(held) = self.held.pop() else {
            return false;
        };
        self.record.tally.answered = self.record.tally.answered.saturating_sub(1);
        let Answer {
            card,
            drawn,
            recommendation,
            ..
        } = held.answer;
        let item = Item {
            key: held.key.clone(),
            since_ms: card.created_ms,
            flag: self.flags.get(&held.key).cloned(),
            content: Content::Question {
                card,
                drawn,
                recommendation,
            },
        };
        let front = self.front.as_ref().map(|front| front.item.key.clone());
        self.order.put_before(&item, front.as_ref());
        self.items.insert(item.key.clone(), item);
        self.show(Some(held.key));
        true
    }

    /// The answer `ticket` is in the ledger.
    pub(crate) fn queued(&mut self, ticket: u64, answer: &Answer) {
        let sent = Sent {
            card: answer.card.clone(),
            label: answer.label.clone(),
        };
        self.sent.insert(ticket, sent);
    }

    /// The answer could not even be recorded: its card comes back.
    pub(crate) fn not_sent(&mut self, answer: &Answer, reason: NotSent) {
        self.record.tally.answered = self.record.tally.answered.saturating_sub(1);
        self.flags.insert(
            question(&answer.drawn.host, &answer.card),
            Flag::NotSent(reason),
        );
    }

    /// Drops what no card refers to any more. What belongs to a host that is
    /// read again right now stays.
    fn forget(&mut self) {
        let front = self.front.as_ref().map(|front| &front.item.key);
        let (items, hosts, held) = (&self.items, &self.hosts, &self.held);
        let kept = |key: &Key| {
            items.contains_key(key)
                || Some(key) == front
                || held.iter().any(|held| held.key == *key)
                || hosts.get(key.host()).is_some_and(|host| !host.read())
        };
        self.flags.retain(|key, _| kept(key));
        self.viewed.retain(|key, _| kept(key));
        self.seen.retain(|key, _| kept(key));
        let waiting = &self.waiting;
        self.dismissed
            .retain(|key| match (key, hosts.get(key.host())) {
                (Key::Notice { .. }, _) => waiting.contains_key(key),
                (Key::Undelivered { ticket, .. }, Some(host)) => host
                    .snapshot
                    .answers
                    .iter()
                    .any(|entry| entry.ticket == *ticket),
                (Key::Unreadable { slot, .. }, Some(host)) => {
                    host.snapshot.slots.contains_key(slot)
                }
                _ => false,
            });
        self.known.retain(|(host, id), _| {
            hosts.get(host).is_some_and(|host| {
                !host.read()
                    || host
                        .snapshot
                        .slots
                        .values()
                        .any(|slot| slot.id() == Some(id))
            })
        });
    }

    /// The card that takes the place of the one on the screen.
    fn advance(&mut self) {
        let from = self.front.take().map(|front| front.item.key);
        let next = self.order.after(from.as_ref(), &self.items);
        if let Some(key) = from
            && !self.items.contains_key(&key)
        {
            self.order.retain(|kept| *kept != key);
        }
        self.show(next);
    }

    fn show(&mut self, key: Option<Key>) {
        self.armed = None;
        self.draft = Draft::default();
        self.front = key.and_then(|key| self.items.get(&key)).map(|item| Front {
            item: item.clone(),
            standing: Standing::Live,
            since: None,
            quiet: None,
        });
        if let Some(front) = &self.front {
            self.begun = true;
            self.draft.suggest(&front.item);
        }
    }

    /// Adds the time the card was on the screen to what it had before.
    fn leave(&mut self, now: Instant) {
        self.armed = None;
        if let Some(front) = &mut self.front
            && let Some(since) = front.since.take()
        {
            let viewed = self.viewed.entry(front.item.key.clone()).or_default();
            viewed.before += now.saturating_duration_since(since);
        }
    }

    /// Goes on from a card that takes no answer any more, or from the end
    /// to what arrived since. Nothing happens in the card's first moment.
    pub(crate) fn next(&mut self, now: Instant) {
        if let Some(front) = &self.front
            && (!matches!(front.standing, Standing::Void(_)) || self.too_soon(now))
        {
            return;
        }
        self.leave(now);
        self.advance();
    }

    /// The next (or previous) card without answering this one.
    pub(crate) fn step(&mut self, forward: bool, now: Instant) {
        self.leave(now);
        if forward {
            self.advance();
            return;
        }
        let from = self.front.take().map(|front| front.item.key);
        let previous = self.order.before(from.as_ref(), &self.items);
        self.show(previous);
    }

    /// Takes a card that needs no answer off the deck: a notice, an
    /// undelivered answer or an unreadable slot, until it changes.
    pub(crate) fn dismiss(&mut self, now: Instant) {
        let Some(key) = self.front.as_ref().map(|front| front.item.key.clone()) else {
            return;
        };
        if matches!(key, Key::Question { .. }) {
            return;
        }
        self.dismissed.insert(key.clone());
        self.items.remove(&key);
        self.leave(now);
        self.advance();
    }

    /// The card on the screen was answered: it waits for its time to be
    /// undone, and its place goes to the next one.
    fn hold(&mut self, answer: Answer, now: Instant) {
        let key = question(&answer.drawn.host, &answer.card);
        self.record.tally.answered += 1;
        self.leave(now);
        self.items.remove(&key);
        self.held.push(Held {
            key,
            answer,
            at: now,
        });
        self.advance();
    }

    /// The deck was painted at `now` with these rows of the card in sight:
    /// each with whether its top and its bottom edge were. True when that
    /// changes what a press needs.
    pub(crate) fn painted(
        &mut self,
        now: Instant,
        rows: impl IntoIterator<Item = (usize, bool, bool)>,
    ) -> bool {
        let Some(front) = &mut self.front else {
            return false;
        };
        front.since.get_or_insert(now);
        let Some(card) = front.item.card() else {
            return false;
        };
        let count = card.evidence.rows.len();
        let viewed = self.viewed.entry(front.item.key.clone()).or_default();
        viewed.seen.resize(count, Edges::default());
        let mut changed = false;
        for (row, top, bottom) in rows {
            if let Some(edges) = viewed.seen.get_mut(row) {
                let next = Edges {
                    top: edges.top || top,
                    bottom: edges.bottom || bottom,
                };
                changed |= next != *edges;
                *edges = next;
            }
        }
        changed
    }

    /// Lines of the card on the screen that an approval is about and that
    /// were never in sight, of how many.
    pub(crate) fn unseen(&self) -> (usize, usize) {
        let Some(card) = self.current().and_then(Item::card) else {
            return (0, 0);
        };
        let seen = self
            .current()
            .and_then(|item| self.viewed.get(&item.key))
            .map(|viewed| {
                let whole = |edges: &Edges| edges.top && edges.bottom;
                viewed.seen.iter().map(whole).collect::<Vec<_>>()
            })
            .unwrap_or_default();
        (card.evidence.unseen(&seen), card.evidence.unseen(&[]))
    }

    /// How long the card on the screen has been looked at, in all.
    fn looked_at(&self, now: Instant) -> Duration {
        let Some(front) = &self.front else {
            return Duration::ZERO;
        };
        let before = self.viewed.get(&front.item.key).map(|viewed| viewed.before);
        let since = front
            .since
            .map(|since| now.saturating_duration_since(since));
        before.unwrap_or_default() + since.unwrap_or_default()
    }

    /// The command of the card before this one, byte for byte.
    pub(crate) fn same_command_as_before(&self) -> bool {
        let Some(item) = self.current() else {
            return false;
        };
        let command = |card: &Arc<Card>| card.question.command.clone();
        let mine = item.card().map(command).filter(|text| !text.is_empty());
        mine.is_some()
            && self
                .held
                .last()
                .map(|held| held.answer.card.question.command.clone())
                == mine
    }

    /// How often this kind of question came tonight: those answered in the
    /// last hours and those that wait now, this one included.
    pub(crate) fn asked_tonight(&self, card: &Card, now_ms: u64) -> usize {
        let Some(repeat) = &card.repeat else {
            return 1;
        };
        let open = self
            .items
            .values()
            .filter_map(|item| match &item.content {
                Content::Question { card, .. } => card.repeat.as_ref(),
                _ => None,
            })
            .filter(|open| open.key == repeat.key)
            .count();
        open + self.record.answered_tonight(&repeat.key, now_ms)
    }

    pub(crate) fn record(&self) -> &news::Record {
        &self.record
    }

    pub(crate) fn record_mut(&mut self) -> &mut news::Record {
        &mut self.record
    }
}

/// Why the card `key` is no longer there.
fn void(key: &Key, host: Option<&Host>) -> Void {
    let Key::Question { id, .. } = key else {
        return Void::Gone;
    };
    match host {
        Some(host) if host.open(id).is_some() => Void::Changed,
        Some(host) if host.settled(id).is_some() => Void::Elsewhere,
        _ => Void::Gone,
    }
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod tests;
