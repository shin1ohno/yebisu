//! An open deck over one host's reading, with a clock the test moves.
use super::{
    deck::{Deck, Item, Key, News, Said, Sight, Target, press::*},
    ledger::Wrote,
    test_support::Reading,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

pub(crate) const HOST: &str = "me@pro-dev";
/// The device's clock in every test, after all `created_ms`.
pub(crate) const NOW_MS: u64 = 10_000_000;

pub(crate) struct Table {
    pub(crate) deck: Deck,
    pub(crate) reading: Reading,
    pub(crate) now: Instant,
    /// Where the buttons stand.
    pub(crate) area: [i32; 4],
    /// What is not on the screen in full.
    pub(crate) cut: Vec<Said>,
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
            area: [0, 0, 340, 600],
            cut: Vec::new(),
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

    /// The connection to the host ends.
    pub(crate) fn lose(&mut self) {
        self.reading.book.close(&self.reading.boot);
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

    /// A frame with every row in sight and every word on the buttons, but for
    /// those in `cut`.
    pub(crate) fn paint(&mut self) {
        let rows = self
            .deck
            .armed(self.now)
            .map_or(0, |armed| armed.rows().len());
        let card = self.deck.current().and_then(Item::card);
        let own = card.map_or(0, |card| card.evidence.rows.len());
        let count = if rows > 0 { rows } else { own };
        self.paint_rows((0..count).map(|row| (row, true, true)));
    }

    /// The same with these rows in sight; true when that changes what a
    /// press needs.
    pub(crate) fn paint_rows(
        &mut self,
        rows: impl IntoIterator<Item = (usize, bool, bool)>,
    ) -> bool {
        let mut parts = BTreeSet::from([Said::Suggestion, Said::Words]);
        if let Some(card) = self.deck.current().and_then(Item::card) {
            let ticks = ticks(card, &self.deck.draft().answers());
            parts.insert(Said::Ticks(ticks));
            for choice in &card.choices {
                parts.insert(Said::Choice(choice.key.clone()));
                parts.insert(Said::Grants(choice.key.clone()));
            }
            for (place, ask) in card.question.asks.iter().enumerate() {
                let options = (0..ask.options.len()).map(|option| Said::Option(place, option));
                parts.extend(options);
            }
        }
        // Whatever the ticks are, when they are cut.
        let ticks = Said::Ticks(String::new());
        let cut = |part: &Said| {
            let any = matches!(part, Said::Ticks(_)) && self.cut.contains(&ticks);
            any || self.cut.contains(part)
        };
        parts.retain(|part| !cut(part));
        let sight = Sight {
            area: self.area,
            parts,
            rows: rows.into_iter().collect(),
        };
        self.deck.painted(self.now, sight)
    }

    /// The owner looks at it for a second.
    pub(crate) fn look(&mut self) {
        self.paint();
        self.pass(1000);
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
    pub(crate) fn finger(&mut self, press: Press) -> Down {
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
