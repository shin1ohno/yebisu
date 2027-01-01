//! Events that wait in memory until nothing in them can turn out to be a
//! secret. Their bytes are overwritten here, in place, and nowhere else.

use std::{collections::BTreeMap, collections::VecDeque, ops::Range};
use unicode_width::UnicodeWidthChar;
use yebisu_recall::model::{Event, Moment};
use zeroize::{Zeroize, Zeroizing};

/// Offsets from here on are not output but the text of titles, arguments and
/// other facts, which has bytes of its own.
pub(super) const FACTS: u64 = 1 << 62;

struct Item {
    at: Moment,
    event: Event,
    /// Offset of the first byte of output, or of the next one if it has none.
    start: u64,
    /// The words of a fact as one text, and its offset.
    words: Option<(u64, Zeroizing<Vec<u8>>)>,
}

impl Item {
    fn output(&self) -> &[u8] {
        match &self.event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes,
            _ => &[],
        }
    }

    fn output_mut(&mut self) -> &mut [u8] {
        match &mut self.event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes,
            _ => &mut [],
        }
    }

    fn weight(&self) -> usize {
        self.output().len() + self.words.as_ref().map_or(0, |(_, text)| text.len()) + 64
    }
}

#[derive(Default)]
pub(super) struct Held {
    items: VecDeque<Item>,
    /// Items taken out so far: the number of the first one that waits.
    taken: u64,
    /// Offset and number of each item that has words, in order.
    worded: VecDeque<(u64, u64)>,
    /// Offset after the last byte of output, and after the last one that was
    /// read.
    end: u64,
    read: u64,
    facts_end: u64,
    /// Bytes that become something else, or nothing, when they are released.
    cuts: BTreeMap<u64, (u64, Vec<u8>)>,
    weight: usize,
    released: u64,
    facts_released: u64,
}

impl Held {
    pub fn push(&mut self, at: Moment, event: Event) -> u64 {
        let start = self.end;
        let item = Item {
            at,
            event,
            start,
            words: None,
        };
        self.end += item.output().len() as u64;
        self.weight += item.weight();
        self.items.push_back(item);
        start
    }

    /// Adds an event with `words` in it; the answer is the offset of the first.
    pub fn push_words(&mut self, at: Moment, event: Event, words: Vec<u8>) -> u64 {
        let offset = FACTS + self.facts_end;
        self.facts_end += words.len() as u64;
        let item = Item {
            at,
            event,
            start: self.end,
            words: Some((offset, Zeroizing::new(words))),
        };
        self.weight += item.weight();
        let number = self.taken + self.items.len() as u64;
        self.worded.push_back((offset, number));
        self.items.push_back(item);
        offset
    }

    /// Bytes of memory that wait.
    pub fn weight(&self) -> usize {
        self.weight + self.cuts.len() * 48
    }

    /// The bytes of the output that begins at `start`.
    pub fn output_at(&self, start: u64) -> Option<&[u8]> {
        // Events without output begin where the next one does.
        let next = self.items.partition_point(|item| item.start <= start);
        let item = self.items.get(next.checked_sub(1)?)?;
        (item.start == start).then(|| item.output())
    }

    /// The first byte of output that was not read yet, if there is one.
    pub fn unread(&self) -> Option<u64> {
        (self.read < self.end).then_some(self.read)
    }

    /// When the first output that was not read yet came.
    pub fn unread_since(&self) -> Option<Moment> {
        let start = self.unread()?;
        let next = self.items.partition_point(|item| item.start <= start);
        Some(self.items.get(next.checked_sub(1)?)?.at)
    }

    /// Bytes of output that were not read yet.
    pub fn unread_bytes(&self) -> u64 {
        self.end - self.read
    }

    /// The output that begins at the first unread byte is being read. What
    /// comes after it stays as it is until then: nobody knows what it draws.
    pub fn read_next(&mut self) {
        let length = self.output_at(self.read).map_or(0, <[u8]>::len);
        self.read += length.max(1) as u64;
    }

    /// Offset of the oldest byte of output that still waits.
    pub fn start(&self) -> u64 {
        self.released
    }

    /// Whether every byte from `oldest` to `newest` is gone.
    pub fn is_past(&self, newest: u64) -> bool {
        if newest > FACTS {
            newest - FACTS <= self.facts_released
        } else {
            newest <= self.released
        }
    }

    /// Moment of the oldest event, and the offset after its last byte.
    pub fn front(&self) -> Option<(Moment, u64)> {
        self.items
            .front()
            .map(|item| (item.at, item.start + item.output().len() as u64))
    }

    /// Takes the oldest event out, in its final form.
    pub fn pop(&mut self) -> Option<(Moment, Event)> {
        let mut item = self.items.pop_front()?;
        self.taken += 1;
        self.weight -= item.weight();
        let end = item.start + item.output().len() as u64;
        self.released = end;
        if let Some((offset, words)) = item.words.take() {
            self.worded.pop_front();
            self.facts_released = offset - FACTS + words.len() as u64;
            super::facts::put_back(&mut item.event, &words);
        }
        let later = self.cuts.split_off(&end);
        let cuts = std::mem::replace(&mut self.cuts, later);
        if !cuts.is_empty()
            && let Event::Output(bytes) | Event::Paint { bytes, .. } = &mut item.event
        {
            *bytes = self.cut(bytes, item.start, cuts);
        }
        Some((item.at, item.event))
    }

    fn cut(
        &mut self,
        bytes: &mut Vec<u8>,
        start: u64,
        cuts: BTreeMap<u64, (u64, Vec<u8>)>,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        let mut from = 0;
        for (at, (until, with)) in cuts {
            let first = at.saturating_sub(start) as usize;
            let last = until.saturating_sub(start) as usize;
            out.extend_from_slice(bytes.get(from..first).unwrap_or_default());
            out.extend_from_slice(&with);
            if last > bytes.len() {
                // The rest of the range is in the next event.
                self.cuts
                    .insert(start + bytes.len() as u64, (until, Vec::new()));
            }
            from = last.min(bytes.len());
        }
        out.extend_from_slice(bytes.get(from..).unwrap_or_default());
        bytes.zeroize();
        out
    }

    /// The words that byte `offset` of the facts is in, as the number of their
    /// item, and its place in them.
    fn words(&self, offset: u64) -> Option<(usize, usize)> {
        let next = self.worded.partition_point(|(start, _)| *start <= offset);
        let (start, number) = self.worded.get(next.checked_sub(1)?)?;
        let index = usize::try_from(number - self.taken).ok()?;
        Some((index, usize::try_from(offset - start).ok()?))
    }

    fn slot(&mut self, offset: u64) -> Option<&mut u8> {
        if offset >= FACTS {
            let (index, at) = self.words(offset)?;
            let (_, words) = self.items.get_mut(index)?.words.as_mut()?;
            return words.get_mut(at);
        }
        let index = self.index(offset)?;
        let item = self.items.get_mut(index)?;
        let at = usize::try_from(offset.checked_sub(item.start)?).ok()?;
        item.output_mut().get_mut(at)
    }

    /// The item that has byte `offset` of the output.
    fn index(&self, offset: u64) -> Option<usize> {
        self.items
            .partition_point(|item| item.start <= offset)
            .checked_sub(1)
    }

    fn byte(&self, offset: u64) -> Option<u8> {
        if offset >= FACTS {
            let (index, at) = self.words(offset)?;
            let (_, words) = self.items.get(index)?.words.as_ref()?;
            return words.get(at).copied();
        }
        if offset >= self.read {
            return None;
        }
        let item = self.items.get(self.index(offset)?)?;
        let at = usize::try_from(offset.checked_sub(item.start)?).ok()?;
        item.output().get(at).copied()
    }

    /// The character that begins at `offset`: its bytes, and itself unless
    /// they are broken.
    fn character(&self, offset: u64) -> Option<(usize, Option<char>)> {
        let mut bytes = [0; 4];
        for len in 1..=4 {
            let Some(byte) = self.byte(offset + len as u64 - 1) else {
                return (len > 1).then_some((len - 1, None));
            };
            bytes[len - 1] = byte;
            match std::str::from_utf8(&bytes[..len]) {
                Ok(text) => return Some((len, text.chars().next())),
                Err(error) => {
                    if let Some(broken) = error.error_len() {
                        return Some((broken, None));
                    }
                }
            }
        }
        Some((4, None))
    }

    fn write(&mut self, offset: u64, bytes: &[u8]) -> bool {
        let mut changed = false;
        for (at, byte) in (offset..).zip(bytes) {
            if let Some(slot) = self.slot(at)
                && *slot != *byte
            {
                *slot = *byte;
                changed = true;
            }
        }
        changed
    }

    /// Covers the characters that `text` was drawn with, from `offset` on. The
    /// answer is whether anything changed: nothing does when they were covered
    /// or released before.
    pub fn cover(&mut self, offset: u64, text: &str) -> bool {
        let mut at = offset;
        let mut changed = false;
        for shown in text.chars() {
            let Some((len, character)) = self.character(at) else {
                at += shown.len_utf8() as u64; // released already
                continue;
            };
            changed |= self.write(at, substitute(character, len));
            at += len as u64;
            // Marks that sit on the character are not in any cell's text.
            while let Some((len, Some(mark))) = self.character(at)
                && !mark.is_control()
                && mark.width() == Some(0)
            {
                changed |= self.write(at, substitute(Some(mark), len));
                at += len as u64;
            }
        }
        changed
    }

    /// Whether any character of `text`, drawn from `offset` on, still waits and
    /// is not covered.
    pub fn shows(&self, offset: u64, text: &str) -> bool {
        let mut at = offset;
        text.chars().any(|shown| {
            let (len, character) = self.character(at).unwrap_or((shown.len_utf8(), None));
            at += len as u64;
            character.is_some() && !shown.is_whitespace() && character == Some(shown)
        })
    }

    /// Writes `with` over every byte of `range`.
    pub fn fill(&mut self, range: Range<u64>, with: u8) -> bool {
        let mut changed = false;
        for at in range {
            changed |= self.write(at, &[with]);
        }
        changed
    }

    /// Replaces `range` by `with` when it is released. The first replacement
    /// of a byte stays.
    pub fn replace(&mut self, range: Range<u64>, with: &str) -> bool {
        if range.start < self.released || range.is_empty() {
            return false;
        }
        let before = self.cuts.range(..range.end).next_back();
        if before.is_some_and(|(_, (until, _))| *until > range.start) {
            return false;
        }
        self.cuts
            .insert(range.start, (range.end, with.as_bytes().to_vec()));
        true
    }

    /// Makes one row of a QR code even: `cells` are the column, the offset and
    /// the length of each character. The answer is whether anything changed.
    pub fn hide_row(&mut self, cells: &[(usize, u64, usize)]) -> bool {
        let in_order = cells.windows(2).all(|pair| pair[0].1 < pair[1].1);
        let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
            return false;
        };
        let whole = first.1..last.1 + last.2 as u64;
        if in_order && whole.end - whole.start <= MAX_ROW {
            let bytes: Vec<u8> = whole.clone().map_while(|at| self.byte(at)).collect();
            if stays_in_row(&bytes) {
                let columns = last.0 + 1 - first.0;
                let with = AREA.repeat(columns) + &last_colour(&bytes);
                return self.replace(whole, &with);
            }
        }
        // Drawn in some other order: cell by cell, which leaves the colours.
        cells.iter().fold(false, |changed, (_, at, len)| {
            self.replace(*at..at + *len as u64, AREA) | changed
        })
    }
}

/// What a cell of a QR code becomes.
const AREA: &str = "▒";
/// Bytes of one row of a QR code with all its colours.
const MAX_ROW: u64 = 16 << 10;

/// Whether `bytes` are characters, colours, repetitions and steps to the right
/// only, so that their row can be drawn in one go.
fn stays_in_row(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let Some(start) = rest.iter().position(|byte| *byte < 0x20) {
        let Some(sequence) = rest[start..].strip_prefix(b"\x1b[") else {
            return false;
        };
        let Some(end) = sequence.iter().position(|byte| (0x40..0x7f).contains(byte)) else {
            return false;
        };
        if !b"mbCXG".contains(&sequence[end]) {
            return false;
        }
        rest = &sequence[end + 1..];
    }
    true
}

/// The last change of colour in `bytes`, which what follows may rely on.
fn last_colour(bytes: &[u8]) -> String {
    let start = bytes
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| *pair == b"\x1b[")
        .filter_map(|(start, _)| {
            let end = bytes[start + 2..]
                .iter()
                .position(|byte| (0x40..0x7f).contains(byte))?;
            (bytes[start + 2 + end] == b'm').then_some(start..start + 3 + end)
        })
        .next_back();
    start.map_or_else(String::new, |place| {
        String::from_utf8_lossy(&bytes[place]).into_owned()
    })
}

/// A character as long and as wide as the one it covers.
pub(super) fn substitute(character: Option<char>, len: usize) -> &'static [u8] {
    let width = character.map_or(Some(1), UnicodeWidthChar::width);
    let text = match (len, width) {
        (1, _) => "*",
        (2, Some(0)) => "\u{34f}",
        (2, _) => "·",
        (3, Some(0)) => "\u{200b}",
        (3, Some(2)) => "＊",
        (3, _) => "∗",
        (_, Some(0)) => "\u{e0100}",
        (_, Some(2)) => "\u{1f512}",
        _ => "\u{1f7b6}",
    };
    text.as_bytes()
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
