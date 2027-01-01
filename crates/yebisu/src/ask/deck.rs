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
mod lost;
mod news;
mod order;
pub(crate) mod press;
mod stage;
mod words;

pub(crate) use draft::{Draft, Target};
pub(crate) use items::{Content, Flag, Item, Key, Part, title};
pub(crate) use news::{Elsewhere, Ending, News, Note, Tally};
pub(crate) use stage::{Part as Said, Sight};

use super::{
    book::Snapshot,
    ledger::{Drawn, Entry, NotSent, State},
    model::{Body, Card, RELEASE, Settled, Why},
    notice::{Blocked, Place},
};
use crate::core::agents::HostAgents;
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

/// Why nothing can be answered on the card that is still on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Void {
    /// The question says something else now; that is a card of its own.
    Changed,
    /// It was decided at the terminal, or another device answered it.
    Elsewhere,
    /// Another device gave it back to its terminal, where it waits.
    Released,
    /// It no longer waits.
    Gone,
    /// The unconfirmed answer the card was about is this now.
    Answer(State),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    Live,
    /// Its host is being read again.
    Checking,
    Void(Void),
}

/// How a card with the command of the one before differs from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Same {
    Everything,
    OtherFolder,
    OtherHost,
}

/// The card on the screen.
#[derive(Clone, Debug)]
pub(crate) struct Front {
    pub(crate) item: Item,
    pub(crate) standing: Standing,
    /// Since when it is on the screen, for the record.
    since: Option<Instant>,
    /// The owner began to confirm a choice of this card: Return means
    /// nothing else on it any more, whatever became of that choice.
    confirms_only: bool,
    /// An armed choice went away without the owner: the next Escape means it.
    unarmed: bool,
    /// A press for an answer did nothing on it (`Deck::lose`): what Return
    /// and Send would send is read before it goes.
    read_first: bool,
}

/// Which edges of a row were on the screen: a row taller than the pane is
/// seen when both were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Edges {
    top: bool,
    bottom: bool,
}

impl Edges {
    fn whole(&self) -> bool {
        self.top && self.bottom
    }

    /// Adds what was in sight to `seen`; true when some of it is new.
    fn note(seen: &mut [Self], rows: &[(usize, bool, bool)]) -> bool {
        let mut changed = false;
        for &(row, top, bottom) in rows {
            if let Some(edges) = seen.get_mut(row) {
                let next = Self {
                    top: edges.top || top,
                    bottom: edges.bottom || bottom,
                };
                changed |= next != *edges;
                *edges = next;
            }
        }
        changed
    }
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

impl From<&Answer> for Sent {
    fn from(answer: &Answer) -> Self {
        Self {
            card: answer.card.clone(),
            label: answer.label.clone(),
        }
    }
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
    /// The sessions they were read from: only there does a missing one mean
    /// anything.
    sessions: BTreeSet<String>,
    /// What its last discovery said about its agents.
    agents: Option<Arc<HostAgents>>,
    /// Terminals that wait in spaces the app does not show.
    hidden: Vec<Place>,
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

    /// An open question of the agent's session `id`.
    fn has_card_of(&self, id: &str) -> bool {
        let mut cards = self.snapshot.slots.values().filter_map(|slot| slot.card());
        !id.is_empty() && cards.any(|card| card.agent_session == id)
    }

    /// Exactly one open Codex card is about this terminal, and that card is
    /// about no other one.
    fn is_one_codex_card(&self, blocked: &Blocked) -> bool {
        let cards = self.snapshot.slots.values().filter_map(|slot| slot.card());
        let mut cards = cards.filter(|card| blocked.is_codex(card));
        let (Some(card), None) = (cards.next(), cards.next()) else {
            return false;
        };
        let all = self.blocked.iter().chain(&self.snapshot.blocked);
        let places = all
            .filter(|other| other.is_codex(card))
            .map(|other| &other.place)
            .collect::<BTreeSet<_>>();
        places.len() == 1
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
    /// What was put away, as it was then: anything else is there again.
    dismissed: BTreeMap<Key, Item>,
    /// The owner's words that were not sent, or were sent and not taken, by
    /// question: they outlive a change of its text.
    words: BTreeMap<(String, String), BTreeMap<Target, String>>,
    /// The owner's ticks on cards that are not on the screen.
    drafts: BTreeMap<Key, Draft>,
    /// Answers that ended in the last reading.
    ended: BTreeMap<u64, State>,
    /// The answers of this visit that are in a ledger.
    given: BTreeMap<u64, news::Given>,
    /// The cards of answers that did not count, until they are on the
    /// screen again, with what they showed if this run gave the answer.
    back: BTreeMap<Key, Option<Sent>>,
    /// Since when a question stands answered by another device, by host and
    /// id, while nobody takes that answer.
    untaken: BTreeMap<(String, String), Instant>,
    /// The command, host and folder of the card answered last.
    last: Option<(String, String, String)>,
    /// When a terminal was first seen waiting without a card.
    waiting: BTreeMap<Key, (Instant, u64)>,
    /// What the terminal of each open card reported.
    terminals: BTreeMap<Key, items::Terminal>,
    /// When a card whose document names no time was first seen.
    seen: BTreeMap<Key, u64>,
    record: news::Record,
    draft: Draft,
    armed: Option<press::Armed>,
    /// Which page of the choices is shown when they do not fit.
    page: usize,
    stage: Option<stage::Stage>,
    generation: u64,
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
    /// `sessions` are those they were read from.
    pub(crate) fn blocked(
        &mut self,
        host: &str,
        blocked: Vec<Blocked>,
        sessions: BTreeSet<String>,
    ) {
        let state = self.hosts.entry(host.to_owned()).or_default();
        state.blocked = blocked;
        state.sessions = sessions;
    }

    /// The terminals that wait in spaces of `host` the app does not show.
    pub(crate) fn elsewhere_blocked(&mut self, host: &str, places: Vec<Place>) {
        self.hosts.entry(host.to_owned()).or_default().hidden = places;
    }

    /// What the last discovery of `host` said about its agents.
    pub(crate) fn agents(&mut self, host: &str, agents: Option<Arc<HostAgents>>) {
        self.hosts.entry(host.to_owned()).or_default().agents = agents;
    }

    /// The hosts that were read or said something.
    pub(crate) fn hosts(&self) -> Vec<String> {
        self.hosts.keys().cloned().collect()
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
        self.given.clear();
        self.record.visit();
        self.stage = None;
        self.last = None;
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
        let done = self.tally().answered;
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
            tally: self.tally(),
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
        // What became of one of an earlier run is not known, and nothing of
        // it is on its way (`earlier`).
        let sending = |entry: &&Entry| entry.state.on_the_way() && !entry.is_earlier();
        entries().filter(sending).count() + queued.count()
    }

    /// Builds the cards again from the last readings. Returns the answers
    /// that were delivered or settled since; the caller records them and
    /// takes the settled ones out of their host's ledger.
    pub(crate) fn sync(&mut self, now: Instant, now_ms: u64) -> Vec<News> {
        let news = self.settle(now_ms);
        self.elsewhere(now, now_ms);
        let mut items = Vec::new();
        for (host, state) in &self.hosts {
            self.questions(host, state, &mut items);
            self.undelivered(host, state, &mut items);
        }
        self.notices(now, now_ms, &mut items);
        self.watch_terminals(now, &items);
        self.check_held(&items);
        items
            .retain(|item| !self.is_dismissed(item) && self.held.iter().all(|h| h.key != item.key));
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
        self.follow();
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

    /// Dismiss is about one question, not about the place that asks: another
    /// one there is a card of its own.
    fn is_dismissed(&self, item: &Item) -> bool {
        self.dismissed
            .get(&item.key)
            .is_some_and(|then| match (&then.content, &item.content) {
                (Content::Undelivered { .. }, Content::Undelivered { .. }) => true,
                (then_is, now_is) => then_is == now_is && !self.asked_anew(then, item),
            })
    }

    /// The record of a session says that it waits since another moment.
    fn asked_anew(&self, then: &Item, item: &Item) -> bool {
        matches!(item.key, Key::Notice { .. }) && then.since_ms != item.since_ms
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
    fn follow(&mut self) {
        let Some(front) = &mut self.front else {
            return;
        };
        let key = front.item.key.clone();
        let Some(item) = self.items.get(&key) else {
            let host = self.hosts.get(key.host());
            let standing = if host.is_some_and(Host::read) {
                Standing::Void(void(&key, host, &self.ended))
            } else {
                Standing::Checking
            };
            if matches!(front.standing, Standing::Void(_)) || front.standing == standing {
                return;
            }
            front.standing = standing;
            front.unarmed |= self.armed.take().is_some();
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
            front.unarmed |= self.armed.take().is_some();
        }
        if front.item.recommendation() != item.recommendation() {
            front.unarmed |= self.armed.take().is_some();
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
            self.changed(&answer);
        }
    }

    /// Nothing was sent for `card`: its question says something else, or is
    /// gone.
    fn changed(&mut self, answer: &Answer) {
        let (drawn, card, label) = (&answer.drawn, &answer.card, &answer.label);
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
                self.came_back(key, flag, Some(answer.into()));
            }
            None => self
                .record
                .note(Ending::Gone, &drawn.host, Some(card), label),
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

    /// The app can send nothing any more: the cards come back unanswered,
    /// behind the one on the screen.
    pub(crate) fn drop_held(&mut self) {
        let front = self.front.as_ref().map(|front| front.item.key.clone());
        for held in std::mem::take(&mut self.held).into_iter().rev() {
            let (key, sent) = (held.key.clone(), Sent::from(&held.answer));
            self.came_back(key, Flag::NotSent(NotSent::Left), Some(sent));
            let item = self.bring_back(held);
            self.order.add(&item, true, front.as_ref());
        }
    }

    /// Takes the newest answer back before it is sent; its card is on the
    /// screen again.
    pub(crate) fn undo(&mut self) -> bool {
        let Some(held) = self.held.pop() else {
            return false;
        };
        self.keep_draft();
        self.last = None;
        let item = self.bring_back(held);
        let front = self.front.as_ref().map(|front| front.item.key.clone());
        self.order.put_before(&item, front.as_ref());
        self.show(Some(item.key));
        true
    }

    /// The card of a held answer waits again.
    fn bring_back(&mut self, held: Held) -> Item {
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
        self.items.insert(held.key, item.clone());
        item
    }

    /// The answer `ticket` is in the ledger.
    pub(crate) fn queued(&mut self, ticket: u64, answer: &Answer) {
        self.sent.insert(ticket, answer.into());
        self.given.insert(ticket, news::Given::default());
    }

    /// The answer could not even be recorded: its card comes back.
    pub(crate) fn not_sent(&mut self, answer: &Answer, reason: NotSent) {
        self.came_back(
            question(&answer.drawn.host, &answer.card),
            Flag::NotSent(reason),
            Some(answer.into()),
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
        // What the owner ticked stays until the answer is taken. The words
        // stay whatever becomes of the question: only the owner deletes
        // them, and an answer that took them away (`settle`).
        let sent = |id: &str| self.sent.values().any(|sent| sent.card.id == id);
        self.words.retain(|_, words| !words.is_empty());
        self.drafts.retain(|key, _| match key {
            Key::Question { id, .. } => kept(key) || sent(id),
            _ => false,
        });
        // An answer that did not count, and a question that is gone before
        // its card was there again: no card will tell.
        let gone = self.back.extract_if(.., |key, _| !kept(key));
        for (key, sent) in gone.collect::<Vec<_>>() {
            let card = sent.as_ref().map(|sent| sent.card.as_ref());
            let label = sent.as_ref().map_or("", |sent| sent.label.as_str());
            self.record.note(Ending::Gone, key.host(), card, label);
        }
        self.flags.retain(|key, _| kept(key));
        self.viewed.retain(|key, _| kept(key));
        self.seen.retain(|key, _| kept(key));
        let waiting = &self.waiting;
        self.dismissed
            .retain(|key, _| match (key, hosts.get(key.host())) {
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
        self.page = 0;
        let kept = key.as_ref().and_then(|key| self.drafts.remove(key));
        self.draft = kept.unwrap_or_default();
        self.front = key.and_then(|key| self.items.get(&key)).map(|item| Front {
            item: item.clone(),
            standing: Standing::Live,
            since: None,
            confirms_only: false,
            unarmed: false,
            read_first: false,
        });
        if let Some(front) = &self.front {
            self.begun = true;
            // Its flag says what became of the answer.
            self.back.remove(&front.item.key);
            self.draft.suggest(&front.item);
        }
    }

    /// The owner's ticks stay with the card that leaves the screen.
    fn keep_draft(&mut self) {
        let draft = std::mem::take(&mut self.draft);
        if let Some(front) = &self.front
            && draft.is_touched()
        {
            self.drafts.insert(front.item.key.clone(), draft.left());
        }
    }

    fn leave(&mut self, now: Instant) {
        self.keep_draft();
        self.armed = None;
        self.pause(now);
    }

    /// Goes on from a card that takes no answer any more, or from the end
    /// to what arrived since. Nothing happens in the card's first moment.
    pub(crate) fn next(&mut self, now: Instant) {
        if let Some(front) = &self.front
            && !matches!(front.standing, Standing::Void(_))
        {
            return;
        }
        if self.ready(now).is_none() {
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
    /// undelivered answer or an unreadable slot, as long as it is the same.
    pub(crate) fn dismiss(&mut self, now: Instant) {
        let Some(item) = self.current().cloned() else {
            return;
        };
        if matches!(item.key, Key::Question { .. }) || self.ready(now).is_none() {
            return;
        }
        self.items.remove(&item.key);
        self.dismissed.insert(item.key.clone(), item);
        self.leave(now);
        self.advance();
    }

    /// The card on the screen was answered: it waits for its time to be
    /// undone, and its place goes to the next one.
    fn hold(&mut self, answer: Answer, now: Instant) {
        let key = question(&answer.drawn.host, &answer.card);
        let card = &answer.card;
        self.last = Some((
            card.question.command.clone(),
            answer.drawn.host.clone(),
            card.cwd.clone(),
        ));
        self.leave(now);
        // Undone, it is the answer that was given, not one he is at.
        if let Some(draft) = self.drafts.get_mut(&key) {
            *draft = Draft::of(draft.answers());
        }
        self.items.remove(&key);
        self.held.push(Held {
            key,
            answer,
            at: now,
        });
        self.advance();
    }

    /// What the card answered last shares with this one, when both ask for
    /// the same command, byte for byte.
    pub(crate) fn same_command_as_before(&self) -> Option<Same> {
        let item = self.current()?;
        let card = item.card()?;
        let (command, host, folder) = self.last.as_ref()?;
        let same = !command.is_empty() && *command == card.question.command;
        same.then(|| {
            if item.host() != host {
                Same::OtherHost
            } else if card.cwd != *folder {
                Same::OtherFolder
            } else {
                Same::Everything
            }
        })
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
fn void(key: &Key, host: Option<&Host>, ended: &BTreeMap<u64, State>) -> Void {
    let id = match key {
        Key::Question { id, .. } => id,
        Key::Undelivered { ticket, .. } => {
            let mut entries = host.into_iter().flat_map(|host| &host.snapshot.answers);
            let state = entries.find(|entry| entry.ticket == *ticket);
            let state = state.map(|entry| entry.state);
            return match state.or_else(|| ended.get(ticket).copied()) {
                Some(state) => Void::Answer(state),
                None => Void::Gone,
            };
        }
        Key::Unreadable { .. } | Key::Notice { .. } => return Void::Gone,
    };
    let Some(host) = host else {
        return Void::Gone;
    };
    if host.open(id).is_some() {
        return Void::Changed;
    }
    // Only an answer, or the terminal, decides a question. One that ended
    // otherwise just waits no more.
    let mut slots = host.snapshot.slots.values();
    let released = |settled: &Settled| settled.choice.as_deref() == Some(RELEASE);
    match slots
        .find(|slot| slot.id() == Some(id))
        .map(|slot| &slot.body)
    {
        Some(Body::Received(settled) | Body::Applied(settled)) if released(settled) => {
            Void::Released
        }
        Some(
            Body::Answered(_)
            | Body::Received(_)
            | Body::Applied(_)
            | Body::Superseded(_, Why::Terminal),
        ) => Void::Elsewhere,
        _ => Void::Gone,
    }
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod tests;
