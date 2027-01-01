//! An open deck over one host's reading, with a clock the test moves.
use super::{
    deck::{Deck, Item, Key, News, Target, press::*},
    ledger::Wrote,
    test_support::Reading,
};
use serde_json::Value;
use std::time::{Duration, Instant};

pub(crate) const HOST: &str = "me@pro-dev";
/// The device's clock in every test, after all `created_ms`.
pub(crate) const NOW_MS: u64 = 10_000_000;

pub(crate) struct Table {
    pub(crate) deck: Deck,
    pub(crate) reading: Reading,
    pub(crate) now: Instant,
}

impl Table {
    /// The deck opened with these slots at version 1, painted a second ago.
    pub(crate) fn new(slots: &[(u8, Value)]) -> Self {
        let mut table = Self::closed(slots);
        table.deck.open();
        table.paint();
        table.pass(1000);
        table
    }

    pub(crate) fn closed(slots: &[(u8, Value)]) -> Self {
        let mut table = Self {
            deck: Deck::default(),
            reading: Reading::new(1),
            now: Instant::now(),
        };
        for (slot, value) in slots {
            table.reading.slot(*slot, value, 1);
        }
        table.sync();
        table
    }

    pub(crate) fn pass(&mut self, ms: u64) {
        self.now += Duration::from_millis(ms);
    }

    /// Another connection to the host; its slots are read by the test.
    pub(crate) fn reconnect(&mut self, link: u64) {
        self.reading.book.close(&self.reading.boot);
        self.reading = Reading::again(self.reading.book.clone(), link);
    }

    /// The last reading reaches the deck, and the UI takes the news.
    pub(crate) fn sync(&mut self) -> Vec<News> {
        self.deck.read(HOST, self.reading.snapshot());
        let news = self.deck.sync(self.now, NOW_MS);
        for ended in news.iter().filter(|news| news.entry.state.settled()) {
            self.reading.book.done(ended.entry.ticket);
        }
        news
    }

    /// A frame with every row in sight.
    pub(crate) fn paint(&mut self) {
        let rows = self
            .deck
            .current()
            .and_then(Item::card)
            .map_or(0, |card| card.evidence.rows.len());
        // The suggestion's own words are in sight as well.
        self.deck.words_painted(true);
        self.deck
            .painted(self.now, (0..rows).map(|row| (row, true, true)));
    }

    /// Reads and draws, then a second passes.
    pub(crate) fn step(&mut self) -> Vec<News> {
        let news = self.sync();
        self.paint();
        self.pass(1000);
        news
    }

    /// The last hex digits of the ids in order.
    pub(crate) fn ids(&self) -> Vec<u64> {
        let mut deck = self.deck.walk();
        deck.drain(..).filter_map(|key| number(&key)).collect()
    }

    pub(crate) fn current(&self) -> Option<u64> {
        number(&self.deck.current()?.key)
    }

    pub(crate) fn press(&mut self, press: Press) -> Pressed {
        self.press_with(press, "")
    }

    /// The owner writes this for `target` and leaves the field again.
    pub(crate) fn write(&mut self, target: Target, words: &str) {
        self.deck.write_for(Some(target));
        self.deck.type_words(words);
        self.deck.write_for(None);
    }

    /// A finger goes down on `press`.
    pub(crate) fn finger(&self, press: Press) -> Down {
        let down = self.deck.down(press, self.now);
        down.unwrap_or_else(|ignored| panic!("{ignored:?}"))
    }

    pub(crate) fn lift(&mut self, down: &Down) -> Pressed {
        self.deck.up(down, self.now)
    }

    /// Down and up at the same moment, as a key. `text` stands in the open
    /// field.
    pub(crate) fn press_with(&mut self, press: Press, text: &str) -> Pressed {
        if !text.is_empty() {
            self.deck.type_words(text);
        }
        match self.deck.down(press, self.now) {
            Ok(down) => self.deck.up(&down, self.now),
            Err(ignored) => Pressed::Ignored(ignored),
        }
    }

    pub(crate) fn choose(&mut self, key: &str) -> Pressed {
        self.press(Press::Choice(key.into()))
    }

    /// The held answers go to the ledger now; their tickets.
    pub(crate) fn send(&mut self) -> Vec<u64> {
        let answers = self.deck.release_held();
        answers
            .into_iter()
            .map(|answer| {
                let mark = format!("{:032x}", number_of(&answer.drawn.id) + 0xa000);
                let ticket = self
                    .reading
                    .book
                    .queue(
                        mark,
                        answer.card.raw.clone(),
                        answer.drawn.clone(),
                        answer.reply.clone(),
                    )
                    .unwrap_or_else(|| panic!("not queued"));
                self.deck.queued(ticket, &answer);
                ticket
            })
            .collect()
    }

    /// Chooses `key` on the card on the screen; it is written.
    pub(crate) fn written(&mut self, key: &str) -> u64 {
        assert_eq!(self.choose(key), Pressed::Answered);
        let tickets = self.send();
        assert_eq!(tickets.len(), 1);
        self.reading.write(tickets[0], Wrote::Accepted);
        self.step();
        tickets[0]
    }
}

fn number_of(id: &str) -> u64 {
    u64::from_str_radix(id, 16).unwrap_or_default()
}

fn number(key: &Key) -> Option<u64> {
    match key {
        Key::Question { id, .. } => Some(number_of(id)),
        _ => None,
    }
}
