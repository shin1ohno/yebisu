//! Finding words: in the night's index files, and on the screen being shown.

use serde::Serialize;
use std::{ops::Range, sync::Arc};
use yebisu_recall::{
    Result,
    index::{Hit, Source},
    model::{Moment, Place, TerminalUid},
    normal::{fold, normalize},
    screen::Screen,
};

/// A line of the answer; `from` and `to` count UTF-16 units, as the page does.
#[derive(Debug, Serialize)]
pub struct Shown {
    pub uid: TerminalUid,
    pub at: Moment,
    pub seq: u64,
    pub until: Moment,
    pub text: String,
    pub from: usize,
    pub to: usize,
    /// Whether the line goes on before and behind `text`.
    pub cut: (bool, bool),
}

impl From<&Hit> for Shown {
    fn from(hit: &Hit) -> Self {
        let Place { uid, at, seq } = hit.place();
        let units = |to: usize| {
            let before = hit.text.get(..to).unwrap_or_default();
            before.encode_utf16().count()
        };
        Self {
            uid,
            at,
            seq,
            until: hit.until,
            from: units(hit.found.start),
            to: units(hit.found.end),
            text: hit.text.clone(),
            cut: hit.cut,
        }
    }
}

/// An index file inside the night's bytes.
pub struct Inside {
    bytes: Arc<[u8]>,
    part: Range<usize>,
}

impl Inside {
    pub fn new(bytes: &Arc<[u8]>, part: Range<usize>) -> Self {
        let bytes = bytes.clone();
        Self { bytes, part }
    }
}

impl Source for Inside {
    fn len(&self) -> u64 {
        self.bytes[self.part.clone()].len() as u64
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<()> {
        self.bytes[self.part.clone()].read_at(offset, out)
    }
}

/// A stretch of a row that shows a part of the words.
#[derive(Debug, Serialize)]
pub struct Mark {
    pub row: usize,
    pub from: usize,
    pub to: usize,
}

/// Where the words are on the screen, from the top.
pub fn locate(screen: &Screen, words: &str) -> Vec<Mark> {
    let mut wanted = String::new();
    fold(words, &mut wanted);
    let frame = screen.frame();
    let mut all = String::new();
    // For each byte of `all`: row, first column, column behind.
    let mut cells: Vec<(usize, usize, usize)> = Vec::new();
    for row in 0..usize::from(frame.rows) {
        let mut text = String::new();
        let mut columns = Vec::new();
        for (at, cell) in frame.row(row).iter().enumerate().filter(|(_, cell)| cell.width > 0) {
            cell.text.push_to(&mut text);
            columns.resize(text.len(), (at, at + usize::from(cell.width)));
        }
        let folded = normalize(&text);
        cells.extend(folded.back.iter().map(|(from, to)| {
            let first = columns.get(*from as usize).map_or(0, |cell| cell.0);
            let last = columns.get((*to as usize).saturating_sub(1)).map_or(first, |cell| cell.1);
            (row, first, last)
        }));
        all.push_str(&folded.text);
    }
    let mut marks: Vec<Mark> = Vec::new();
    if wanted.is_empty() {
        return marks;
    }
    for (at, _) in all.match_indices(&wanted) {
        // One stretch a row, with the blanks between the words.
        let first = marks.len();
        for (row, from, to) in cells[at..at + wanted.len()].iter().copied() {
            match marks[first..].last_mut() {
                Some(mark) if mark.row == row => {
                    mark.from = mark.from.min(from);
                    mark.to = mark.to.max(to);
                }
                _ => marks.push(Mark { row, from, to }),
            }
        }
    }
    marks
}

pub fn place(uid: TerminalUid, at: Moment, seq: u64) -> Place {
    Place { uid, at, seq }
}
