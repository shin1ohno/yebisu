//! Written rows on their way out. Rows that stood under one another leave as
//! one chain, so neighbours stay neighbours although several parts of a screen
//! grow at once.

use super::{
    Line, cells, counted,
    row::{Row, frames},
};
use crate::model::{Moment, Place};
use std::{collections::VecDeque, sync::Arc};

/// A chain leaves when nothing was added for this long,
const IDLE_MS: u64 = 15_000;
/// when it was begun this long ago,
pub(super) const OPEN_MS: u64 = 60_000;
/// (one of rows that count: this long ago, for its states leave sorted)
const COUNTS_MS: u64 = 600_000;
/// or when it holds this much text.
pub(super) const FULL: usize = 64 << 10;
/// Bytes of one line; a longer one is handed out in parts that join.
pub(super) const LONGEST: usize = 16 << 10;
/// Chains that grow at once; the one that waited longest leaves first.
pub(super) const CHAINS: usize = 16;

/// Names a written row while its chain is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Link {
    chain: u64,
    item: u32,
}

/// A written row.
#[derive(Clone)]
pub(super) struct Item {
    pub row: Arc<Row>,
    pub place: Place,
    pub until: Moment,
    /// Its words were written before and came back.
    pub news: bool,
    /// Its columns are not read one by one: a table on the normal screen.
    pub table: bool,
}

struct Chain {
    number: u64,
    /// Its rows are states of a few that count.
    counts: bool,
    opened: Moment,
    touched: Moment,
    bytes: usize,
    items: Vec<Item>,
    /// For each item, whether the next one stood directly below it.
    joins: Vec<bool>,
}

/// The open chains, oldest first.
#[derive(Default)]
pub(super) struct Chains {
    open: VecDeque<Chain>,
    next: u64,
}

impl Chains {
    fn chain(&mut self, number: u64) -> Option<&mut Chain> {
        self.open.iter_mut().find(|chain| chain.number == number)
    }

    /// Whether a row can follow `link` in its chain.
    pub fn is_tail(&self, link: Link) -> bool {
        self.open
            .iter()
            .find(|chain| chain.number == link.chain)
            .is_some_and(|chain| chain.items.len() == link.item as usize + 1)
    }

    pub fn begin(&mut self, counts: bool, now: Moment) -> u64 {
        let number = self.next;
        self.next += 1;
        self.open.push_back(Chain {
            number,
            counts,
            opened: now,
            touched: now,
            bytes: 0,
            items: Vec::new(),
            joins: Vec::new(),
        });
        number
    }

    /// Adds a row at the end of a chain; `joins` says that it stood directly
    /// below the row that ended the chain so far.
    pub fn push(&mut self, chain: u64, item: Item, joins: bool, now: Moment) -> Link {
        let Some(open) = self.chain(chain) else {
            let chain = self.begin(false, now);
            return self.push(chain, item, false, now);
        };
        if let Some(last) = open.joins.last_mut() {
            *last = joins;
        }
        open.touched = now;
        open.bytes += item.row.text.len();
        open.items.push(item);
        open.joins.push(false);
        Link {
            chain,
            item: (open.items.len() - 1) as u32,
        }
    }

    pub fn push_after(&mut self, above: Link, item: Item, joins: bool, now: Moment) -> Link {
        self.push(above.chain, item, joins, now)
    }

    pub fn is_open(&self, chain: u64) -> bool {
        self.open.iter().any(|open| open.number == chain)
    }

    /// The last row of a chain, if it stands right behind `above`.
    pub fn below(&self, above: Link) -> Option<(Link, &Row)> {
        let open = self.open.iter().find(|open| open.number == above.chain)?;
        let item = open.items.len().checked_sub(1)? as u32;
        (item == above.item + 1)
            .then(|| open.items.last())
            .flatten()
            .map(|last| (Link { item, ..above }, &*last.row))
    }

    /// Puts the grown form of the last row of a chain in its place.
    pub fn replace(&mut self, link: Link, item: Item, now: Moment) -> bool {
        let Some(chain) = self.chain(link.chain) else {
            return false;
        };
        let last = chain.items.len() == link.item as usize + 1;
        match chain.items.last_mut().filter(|_| last) {
            Some(slot) => {
                chain.touched = now;
                chain.bytes += item.row.text.len();
                *slot = item;
                true
            }
            None => false,
        }
    }

    /// Open chains, and bytes of text in them.
    #[cfg(test)]
    pub fn size(&self) -> (usize, usize) {
        (
            self.open.len(),
            self.open.iter().map(|chain| chain.bytes).sum(),
        )
    }

    /// The row was still there at `until`.
    pub fn stood(&mut self, link: Link, until: Moment) {
        if let Some(item) = self
            .chain(link.chain)
            .and_then(|chain| chain.items.get_mut(link.item as usize))
        {
            item.until = item.until.max(until);
        }
    }

    /// A row that came and went where it was written stands now: that is where it
    /// can be seen. No if it has left already.
    pub fn moves(&mut self, link: Link, place: Place, until: Moment) -> bool {
        let chain = self.chain(link.chain);
        let item = chain.and_then(|chain| chain.items.get_mut(link.item as usize));
        item.is_some_and(|item| {
            (item.place, item.until) = (place, until.max(place.at));
            true
        })
    }

    /// Whether a chain is done waiting.
    pub fn due(&self, now: Moment) -> bool {
        self.open.len() > CHAINS || self.open.iter().any(|chain| chain.due(now))
    }

    /// Hands out every chain that is done waiting, or all of them.
    pub fn leave(&mut self, now: Moment, all: bool, sink: &mut impl FnMut(Line)) {
        while let Some(at) = self.open.iter().position(|chain| all || chain.due(now)) {
            if let Some(chain) = self.open.remove(at) {
                chain.leave(sink);
            }
        }
        while self.open.len() > CHAINS {
            let oldest = (0..self.open.len()).min_by_key(|at| self.open[*at].touched);
            if let Some(chain) = oldest.and_then(|at| self.open.remove(at)) {
                chain.leave(sink);
            }
        }
    }
}

impl Chain {
    fn due(&self, now: Moment) -> bool {
        let most = if self.counts { COUNTS_MS } else { OPEN_MS };
        now.since(self.touched) >= IDLE_MS || now.since(self.opened) >= most || self.bytes >= FULL
    }

    fn leave(mut self, sink: &mut impl FnMut(Line)) {
        if self.counts {
            (self.items, self.joins) = counted::sort(self.items, &self.joins);
        }
        let mut waiting: Option<(Line, bool)> = None;
        for (item, &joins) in self.items.iter().zip(&self.joins) {
            // A program can wrap between a half-width letter and its voiced
            // mark. Search looks at each line alone, so they share one.
            let text = item.row.text.trim_start_matches(frames);
            let cut = text.starts_with(is_voiced_mark);
            // Rows of one wrapped line are one line, if they ever stood together.
            if let Some((line, wraps)) = &mut waiting
                && (*wraps || cut)
                && line.joins_next
                && line.text.len() + item.row.text.len() <= LONGEST
                && line.place.at.max(item.place.at) <= line.until.min(item.until)
            {
                if *wraps {
                    line.text.push_str(&item.row.text);
                } else {
                    line.text.truncate(line.text.trim_end_matches(frames).len());
                    line.text.push_str(text);
                }
                line.place = line.place.max(item.place);
                line.until = line.until.min(item.until);
                line.joins_next = joins;
                *wraps = item.row.wraps;
                continue;
            }
            let line = Line {
                place: item.place,
                until: item.until,
                text: item.row.text.clone(),
                joins_next: joins,
            };
            if let Some((line, _)) = waiting.replace((line, item.row.wraps)) {
                sink(line);
            }
        }
        if let Some((line, _)) = waiting {
            sink(line);
        }
        cells::leave(&self.items, &self.joins, sink);
    }
}

/// Marks that take a cell of their own: `ﾊ` and `ﾞ` are one letter in two.
fn is_voiced_mark(c: char) -> bool {
    matches!(c, '\u{ff9e}' | '\u{ff9f}' | '\u{309b}' | '\u{309c}')
}
