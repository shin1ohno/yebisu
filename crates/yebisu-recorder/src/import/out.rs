//! The way of every text from a record to the receiver: masked, in lines, at
//! one place.

use super::{
    Fact, FactKind, Mask, Pass, Sink, Voice,
    carry::Carry,
    facts::{MAX_FACT, MAX_ROWS, MAX_SAID, MAX_SCRIPT, MAX_TAIL, Patterns, Turns, Watch},
    find::{Found, Root},
    json::{Text, unescaped},
    text::{Rows, clip, each_piece, readable},
};
use std::{
    borrow::Cow,
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
};
use yebisu_recall::{
    extract::Line,
    model::{Moment, Place},
};

/// Bytes of a text that are masked to clip it for a fact. A secret that starts
/// inside the clip is whole in here, so it is found.
const CLIP_FROM: usize = 8 << 10;
/// Lines of one output that are remembered to tell its second copy.
const MAX_KNOWN: usize = 20_000;

/// The lines of one output that a record keeps twice.
#[derive(Debug, Clone, Default)]
pub(super) struct Known {
    lines: HashSet<u64>,
    second: bool,
}

impl Known {
    /// The next text is the other copy: only what is new in it counts.
    pub(super) fn again(mut self) -> Self {
        self.second = true;
        self
    }

    fn has(&mut self, line: &str) -> bool {
        let mut hash = DefaultHasher::new();
        line.hash(&mut hash);
        let hash = hash.finish();
        if self.second {
            return self.lines.contains(&hash);
        }
        if self.lines.len() < MAX_KNOWN {
            self.lines.insert(hash);
        }
        false
    }
}

pub(super) struct Out<'a> {
    pub mask: &'a dyn Mask,
    pub sink: &'a mut dyn Sink,
    pub patterns: &'a Patterns,
    /// Where the record is: some name files beside them.
    pub root: &'a Root,
    pub pass: &'a mut Pass,
    pub place: Place,
    /// No moment of a record is later: a day from now.
    pub latest: Moment,
    /// Set while an output passes that a record keeps twice.
    pub known: Option<Known>,
    /// Bytes of repeated names that this line of the record may still add. The
    /// name of a list stands before each of its items, so without a limit a long
    /// name and a long list would multiply.
    pub spare: usize,
    /// Something of this line was not imported.
    pub left_out: bool,
}

/// Repeated names that are always written, however short a line is.
const SPARE: usize = 64 << 10;

impl Out<'_> {
    /// A line of the record follows, of so many bytes.
    pub(super) fn start_line(&mut self, bytes: usize) {
        self.spare = bytes + SPARE;
        self.left_out = false;
    }

    /// The moment of a line: lines are told in order, facts when they happened.
    pub(super) fn moment(&self, carry: &mut Carry, own: Option<Cow<'_, str>>) -> Moment {
        match self.sink.takes_lines() {
            true => carry.step(own, self.latest),
            false => carry.moment(own, self.latest),
        }
    }

    pub(super) fn say(&mut self, voice: Voice, prefix: &str, text: Text<'_>, watch: &mut Watch) {
        let told = self.sink.takes_lines();
        if !told && matches!(watch, Watch::Nothing) {
            return;
        }
        let mut rows = Rows::default();
        // A line says whether the next one goes on from it, so it waits.
        let mut held: Option<Line> = None;
        each_piece(prefix, text, |piece| {
            let masked = self.mask.mask(&readable(piece));
            rows.each(&masked, |line, goes_on| {
                if self.known.as_mut().is_some_and(|known| known.has(line)) {
                    if let Some(before) = held.take() {
                        self.sink.line(voice, before);
                    }
                    return;
                }
                self.patterns.look(line, watch);
                if !told {
                    return;
                }
                self.pass.lines += 1;
                self.pass.text += line.len() as u64;
                let next = Line {
                    place: self.place,
                    until: self.place.at,
                    text: line.to_owned(),
                    joins_next: false,
                };
                if let Some(mut before) = held.replace(next) {
                    before.joins_next = goes_on;
                    self.sink.line(voice, before);
                }
            });
        });
        if let Some(last) = held {
            self.sink.line(voice, last);
        }
    }

    /// Whether the rules hide something of this value only because its name stands
    /// before it. It is asked with the value itself: a rule on codes looks for
    /// digits, and one on passwords for a line.
    pub(super) fn needs_name(&self, prefix: &str, mut value: Text<'_>) -> bool {
        let mut start = String::new();
        value.fill(&mut start, CLIP_FROM);
        let alone = readable(&start).into_owned();
        let named = self.mask.mask(&readable(&format!("{prefix}{start}")));
        let named = named.strip_prefix(&*readable(prefix));
        named != Some(&alone) && named != Some(&self.mask.mask(&alone))
    }

    /// Whether the receiver wants what happened where this line was written:
    /// in the directory it names, or where the line before it was.
    pub(super) fn is_wanted(
        &mut self,
        found: &Found,
        carry: &mut Carry,
        directory: Option<Cow<'_, str>>,
    ) -> bool {
        if carry.moves(directory, self.mask) {
            let record = carry.record(found);
            carry.places.refused = !self.sink.wants(&record, Some(&carry.places.here));
        }
        self.pass.unwanted += u64::from(carry.places.refused);
        !carry.places.refused
    }

    /// The start of a text as a title or a fact shows it.
    pub(super) fn clip(&self, mut text: Text<'_>, limit: usize) -> String {
        let mut start = String::new();
        text.fill(&mut start, CLIP_FROM);
        clip(&self.mask.mask(&readable(&start)), limit)
    }

    pub(super) fn clip_fact(&self, text: Text<'_>) -> String {
        self.clip(text, MAX_FACT)
    }

    /// All of what an agent said, line by line.
    pub(super) fn whole(&self, mut text: Text<'_>) -> String {
        if !self.sink.takes_facts() {
            return self.clip_fact(text);
        }
        let mut all = String::new();
        // What follows the limit may be the end of a secret that begins before it.
        text.fill(&mut all, MAX_SAID + CLIP_FROM);
        let mut all = self.mask.mask(&readable(&all));
        all.truncate(all.floor_char_boundary(MAX_SAID));
        all.truncate(all.trim_end().len());
        all
    }

    /// A command as it was typed, for somebody who takes facts: what it does stands in
    /// its lines, and often in the last of them.
    pub(super) fn script(&self, mut text: Text<'_>) -> String {
        if !self.sink.takes_facts() {
            return self.clip_fact(text);
        }
        let mut all = String::new();
        text.fill(&mut all, CLIP_FROM);
        let mut all = self.mask.mask(&readable(&all));
        all.truncate(all.floor_char_boundary(MAX_SCRIPT));
        all
    }

    /// The last rows of an output, as it stands in a string of the record.
    pub(super) fn tail(&self, escaped: &str) -> Vec<String> {
        if !self.sink.takes_facts() {
            return Vec::new();
        }
        // Twice as much is masked as is told: a key block that ends in the told
        // rows begins in the others. It starts with a row, so no escape is cut.
        let start = escaped.ceil_char_boundary(escaped.len().saturating_sub(2 * MAX_TAIL));
        let ends = escaped[start..]
            .match_indices("\\n")
            .map(|(at, _)| start + at);
        let start = match start {
            0 => Some(0),
            _ => ends
                .filter(|at| !escaped[..*at].ends_with('\\'))
                .map(|at| at + 2)
                .next(),
        };
        let text = start.map_or_else(String::new, |start| unescaped(&escaped[start..]));
        let masked = self.mask.mask(&readable(&text));
        let mut room = MAX_TAIL;
        let rows = masked.lines().rev().filter(|row| !row.trim().is_empty());
        let mut rows: Vec<String> = rows
            .take(MAX_ROWS)
            .take_while(|row| {
                room = room.saturating_sub(row.len());
                room > 0
            })
            .map(clip_row)
            .collect();
        rows.reverse();
        rows
    }

    pub(super) fn fact(&mut self, kind: FactKind) {
        let place = self.place;
        self.fact_at(place.at, place.seq, kind);
    }

    pub(super) fn fact_at(&mut self, at: Moment, seq: u64, kind: FactKind) {
        self.pass.facts += 1;
        let place = Place {
            at,
            seq,
            ..self.place
        };
        self.sink.fact(Fact { place, kind });
    }

    /// Tells what a text that has passed was found to say.
    pub(super) fn tell(&mut self, watch: Watch, turns: &mut Turns, succeeded: bool) {
        for kind in watch.finish(turns, succeeded) {
            self.fact(kind);
        }
    }
}

/// A row with its indentation, which tells a test's name from a heading.
fn clip_row(row: &str) -> String {
    let end = row.char_indices().nth(MAX_FACT);
    row[..end.map_or(row.len(), |(at, _)| at)]
        .trim_end()
        .to_owned()
}
