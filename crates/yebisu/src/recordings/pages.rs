//! Reading a recording as text: the only way to open an imported record.
use super::{Shared, search::library::Volume, shared::lock, store::Store};
use std::{
    ops::Range,
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::Duration,
};
use yebisu_recall::{
    extract::Line,
    model::{Moment, Origin, Place, TerminalUid},
    normal,
};

/// Lines of one page.
pub(crate) const PAGE: usize = 400;
/// Lines that a page has in common with the one before it.
const SHARED: usize = 20;
/// Parts held in memory at once.
const KEPT: usize = 3;
/// Lines of one part, about: an index file can have a year of one terminal.
const PART: u64 = 4000;
/// Between two looks for text while there is none.
const LOOK: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Turn {
    /// The page around a place; `quote` is marked where it is.
    Around {
        place: Place,
        quote: Option<Arc<str>>,
    },
    Start,
    End,
    /// The page before or after the one shown. They share a few lines.
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    /// Of the last turn it follows, as [`Pages::send`] returned it.
    pub(crate) generation: u64,
    pub(crate) name: String,
    pub(crate) address: String,
    pub(crate) origin: Origin,
    pub(crate) lines: Arc<[TextLine]>,
    /// The line that `Around` named, and the bytes of it to mark.
    pub(crate) mark: Option<(usize, Range<usize>)>,
    /// Nothing is before, or after, this page on this iPad.
    pub(crate) first: bool,
    pub(crate) last: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextLine {
    pub(crate) at: Moment,
    pub(crate) seq: u64,
    pub(crate) text: Arc<str>,
}

#[derive(Debug, Default)]
struct Wish {
    generation: u64,
    turn: Option<Turn>,
    closed: bool,
}

#[derive(Debug, Default)]
struct Desk {
    wish: Mutex<Wish>,
    turn: Condvar,
    page: Mutex<Option<Arc<Page>>>,
}

/// One recording open as text. Dropping it closes it.
#[derive(Debug)]
pub(crate) struct Pages {
    uid: TerminalUid,
    shared: Arc<Shared>,
    desk: Arc<Desk>,
    ticket: u64,
}

impl Drop for Pages {
    fn drop(&mut self) {
        lock(&self.desk.wish).closed = true;
        self.desk.turn.notify_all();
        self.shared.change(|plan| plan.close(self.ticket));
    }
}

impl Pages {
    pub(super) fn open(shared: &Arc<Shared>, uid: TerminalUid) -> Self {
        let ticket = shared.change(|plan| plan.open(uid));
        let desk = Arc::new(Desk::default());
        let reader = Reader {
            shared: Arc::clone(shared),
            desk: Arc::clone(&desk),
            uid,
            ticket,
            volumes: Vec::new(),
            parts: Vec::new(),
            read: Vec::new(),
            shown: None,
        };
        let started = thread::Builder::new()
            .name("yebisu-rec-text".into())
            .spawn(move || reader.run());
        if let Err(error) = started {
            tracing::warn!(kind = ?error.kind(), "a text reader did not start");
        }
        Self {
            uid,
            shared: Arc::clone(shared),
            desk,
            ticket,
        }
    }

    pub(crate) fn uid(&self) -> TerminalUid {
        self.uid
    }

    /// Never blocks; the latest turn wins.
    pub(crate) fn send(&self, turn: Turn) -> u64 {
        let mut wish = lock(&self.desk.wish);
        wish.generation += 1;
        wish.turn = Some(turn);
        let generation = wish.generation;
        drop(wish);
        self.desk.turn.notify_all();
        generation
    }

    /// The latest page. With no lines, nothing of it is on this iPad.
    pub(crate) fn page(&self) -> Option<Arc<Page>> {
        lock(&self.desk.page).clone()
    }
}

/// A line by the part it is in, the oldest first, and its place there.
type At = (usize, usize);

/// Lines of one file that were first shown from one moment to another.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    volume: Volume,
    from: Moment,
    to: Moment,
}

struct Reader {
    shared: Arc<Shared>,
    desk: Arc<Desk>,
    uid: TerminalUid,
    ticket: u64,
    /// The files the parts are of, the oldest first.
    volumes: Vec<Volume>,
    parts: Vec<Part>,
    /// Those read last, the newest last.
    read: Vec<(Part, Arc<[Line]>)>,
    /// The first line shown, and the one behind the last.
    shown: Option<(At, At)>,
}

impl Reader {
    fn run(mut self) {
        let mut last = Turn::End;
        let mut done = 0;
        loop {
            let (generation, turn) = {
                let mut wish = lock(&self.desk.wish);
                if wish.generation == done && !wish.closed {
                    let turn = self.desk.turn.wait_timeout(wish, LOOK);
                    wish = turn.unwrap_or_else(PoisonError::into_inner).0;
                }
                if wish.closed || self.shared.is_closed() {
                    return;
                }
                (wish.generation, wish.turn.take())
            };
            let store = self.shared.store();
            if store
                .as_ref()
                .is_none_or(|store| store.is_forgotten(self.uid))
            {
                self.clear();
            }
            if turn.is_none() && self.shown.is_some() {
                continue;
            }
            // Until there is any text, the last turn waits for it.
            last = turn.unwrap_or(last);
            done = generation;
            let Some(store) = store else {
                continue;
            };
            let library = &self.shared.hunt.library;
            let volumes = library.of(&self.shared, &store, self.uid);
            if volumes != self.volumes {
                self.parts = volumes
                    .iter()
                    .flat_map(|volume| self.split(&store, volume))
                    .collect();
                self.volumes = volumes;
            }
            self.go(&store, generation, &last);
        }
    }

    /// Nothing of it may stay on the screen or in memory.
    fn clear(&mut self) {
        self.read.clear();
        if self.shown.take().is_some() {
            lock(&self.desk.page).take();
            self.shared.news.tell();
        }
    }

    /// Parts of a file that fit into memory. Where they begin only going through
    /// a long text can tell.
    fn split(&self, store: &Store, volume: &Volume) -> Vec<Part> {
        let part = |from, to| Part {
            volume: volume.clone(),
            from,
            to,
        };
        let mut parts = Vec::new();
        let mut from = volume.from;
        let library = &self.shared.hunt.library;
        if let Ok(text) = library.get(&self.shared, store, volume)
            && text.line_count(self.uid) > PART * 2
        {
            let (mut count, mut latest) = (0, from);
            // One that does not read here will not read later either.
            let _ = text.each_line(self.uid, volume.from, volume.to, &mut |line| {
                let at = line.place.at;
                // A part ends between two moments, never inside of one.
                if count >= PART && at > latest {
                    parts.push(part(from, Moment(at.0 - 1)));
                    (from, count) = (at, 0);
                }
                (count, latest) = (count + 1, latest.max(at));
            });
        }
        parts.push(part(from, volume.to));
        parts
    }

    /// The lines of one part. One that does not read has none; its file was
    /// dropped and comes again.
    fn part(&mut self, store: &Store, index: usize) -> Arc<[Line]> {
        let Some(part) = self.parts.get(index) else {
            return Arc::default();
        };
        if let Some((_, lines)) = self.read.iter().find(|(of, _)| of == part) {
            return Arc::clone(lines);
        }
        let library = &self.shared.hunt.library;
        let volume = &part.volume;
        let lines = library
            .get(&self.shared, store, volume)
            .and_then(|text| text.lines(self.uid, part.from, part.to))
            .inspect_err(|error| {
                library.failed(&self.shared, store, volume.host, &volume.name, error);
            });
        let lines: Arc<[Line]> = lines.unwrap_or_default().into();
        self.read.push((part.clone(), Arc::clone(&lines)));
        if self.read.len() > KEPT {
            self.read.remove(0);
        }
        lines
    }

    /// `count` lines on from `at`, or as many as there are.
    fn forward(&mut self, store: &Store, mut at: At, mut count: usize) -> At {
        while at.0 < self.parts.len() {
            let len = self.part(store, at.0).len();
            if at.1 + count <= len && (at.1 < len || at.0 + 1 == self.parts.len()) {
                return (at.0, at.1 + count);
            }
            if at.0 + 1 == self.parts.len() {
                return (at.0, len);
            }
            count -= len - at.1.min(len);
            at = (at.0 + 1, 0);
        }
        at
    }

    fn back(&mut self, store: &Store, mut at: At, mut count: usize) -> At {
        loop {
            if at.1 >= count {
                return (at.0, at.1 - count);
            }
            if at.0 == 0 {
                return (0, 0);
            }
            count -= at.1;
            at = (at.0 - 1, self.part(store, at.0 - 1).len());
        }
    }

    /// The line at a place, or the last one before it.
    fn find(&mut self, store: &Store, place: Place) -> At {
        let after = self.parts.partition_point(|one| one.from <= place.at);
        // A line that stood for long can be in the file after its time.
        for index in (0..after).rev() {
            if self.parts[index].to < place.at {
                continue;
            }
            let lines = self.part(store, index);
            let mut lines = lines.iter();
            if let Some(line) = lines.position(|line| line.place == place) {
                return (index, line);
            }
        }
        let index = after.saturating_sub(1);
        let lines = self.part(store, index);
        let before = lines.iter().rposition(|line| line.place.at <= place.at);
        (index, before.unwrap_or(0))
    }

    fn go(&mut self, store: &Store, generation: u64, turn: &Turn) {
        let end = |reader: &mut Self| {
            let last = reader.parts.len().saturating_sub(1);
            (last, reader.part(store, last).len())
        };
        let mut named = None;
        let start = match (turn, self.shown) {
            (Turn::Around { place, .. }, _) => {
                let line = self.find(store, *place);
                named = Some(line);
                let at = place.at;
                self.shared.change(|plan| plan.look_at(self.ticket, at));
                self.back(store, line, PAGE / 2)
            }
            (Turn::Start, _) => (0, 0),
            (Turn::Before, Some((first, _))) => self.back(store, first, PAGE - SHARED),
            (Turn::After, Some((_, last))) => {
                let on = self.back(store, last, SHARED);
                // The last page is full as well.
                let whole = end(self);
                on.min(self.back(store, whole, PAGE))
            }
            (Turn::End | Turn::Before | Turn::After, _) => {
                let whole = end(self);
                self.back(store, whole, PAGE)
            }
        };
        let stop = self.forward(store, start, PAGE);
        let mut lines = Vec::with_capacity(PAGE);
        let mut mark = None;
        for index in start.0..=stop.0 {
            let part = self.part(store, index);
            let from = if index == start.0 { start.1 } else { 0 };
            let to = if index == stop.0 { stop.1 } else { part.len() };
            for (number, line) in part.iter().enumerate().take(to).skip(from) {
                if named == Some((index, number)) {
                    mark = Some((lines.len(), quoted(&line.text, turn)));
                }
                lines.push(TextLine {
                    at: line.place.at,
                    seq: line.place.seq,
                    text: line.text.as_str().into(),
                });
            }
        }
        self.shown = (!lines.is_empty()).then_some((start, stop));
        let whole = end(self);
        let known = self.volumes.first().map(|volume| volume.host);
        let card = known.and_then(|id| {
            let read = |shelf: &super::store::Shelf| shelf.catalog.card(self.uid).cloned();
            store.with(id, read).flatten()
        });
        let card = card.unwrap_or_default();
        let library = &self.shared.hunt.library;
        let origin = library.origin(&self.shared, store, self.uid);
        let page = Page {
            generation,
            name: card.name,
            address: card.address,
            origin: origin.unwrap_or(card.origin),
            lines: lines.into(),
            mark,
            first: start == (0, 0),
            last: stop >= whole,
        };
        let page = Some(Arc::new(page));
        let mut before = lock(&self.desk.page);
        if *before != page {
            *before = page;
            drop(before);
            self.shared.news.tell();
        }
    }
}

/// The bytes of a line where the quote of a turn is; none when it is not there.
fn quoted(text: &str, turn: &Turn) -> Range<usize> {
    let Turn::Around {
        quote: Some(quote), ..
    } = turn
    else {
        return 0..0;
    };
    let quote = normal::normalize(quote).text;
    let folded = normal::normalize(text);
    let at = folded.text.find(&quote).filter(|_| !quote.is_empty());
    at.and_then(|at| folded.source(at..at + quote.len()))
        .unwrap_or(0..0)
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
