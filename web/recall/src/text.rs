//! Finding words: in the lines of the night, and on the screen being shown.

use serde::{Deserialize, Serialize};
use yebisu_recall::{
    model::{Moment, Place, TerminalUid},
    normal::{fold, normalize},
    screen::Screen,
};

/// A line as the file stores it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    pub at: u64,
    pub seq: u64,
    pub until: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins: bool,
}

/// All lines of one terminal, folded into one text.
pub struct Text {
    uid: TerminalUid,
    lines: Vec<Line>,
    folded: String,
    /// Where each line begins in `folded`.
    starts: Vec<usize>,
}

/// A line of the answer; `from` and `to` count UTF-16 units, as the page does.
#[derive(Debug, Serialize)]
pub struct Hit {
    pub uid: TerminalUid,
    pub at: Moment,
    pub seq: u64,
    pub until: Moment,
    pub text: String,
    pub from: usize,
    pub to: usize,
}

impl Text {
    pub fn new(uid: TerminalUid, lines: Vec<Line>) -> Self {
        let mut folded = String::new();
        let mut starts = Vec::with_capacity(lines.len());
        for line in &lines {
            starts.push(folded.len());
            fold(&line.text, &mut folded);
        }
        Self { uid, lines, folded, starts }
    }

    /// Calls `found` with every line that has the folded `words`, each once.
    pub fn find(&self, words: &str, mut found: impl FnMut(Hit)) {
        let mut from = 0;
        while let Some(at) = self.folded.get(from..).and_then(|rest| rest.find(words)) {
            let (begin, end) = (from + at, from + at + words.len());
            let first = self.starts.partition_point(|start| *start <= begin) - 1;
            let last = self.starts.partition_point(|start| *start < end) - 1;
            let joined = self.lines[first..last].iter().all(|line| line.joins);
            if joined {
                found(self.hit(first, last, begin, end));
                // One hit a line is enough: go on behind it.
                from = self.starts.get(last + 1).copied().unwrap_or(self.folded.len());
            } else {
                from = begin + self.folded[begin..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }

    fn hit(&self, first: usize, last: usize, begin: usize, end: usize) -> Hit {
        // The whole match was on the screen when its latest line was.
        let latest = (first..=last).max_by_key(|at| (self.lines[*at].at, self.lines[*at].seq));
        let line = &self.lines[latest.unwrap_or(first)];
        let mut text = String::new();
        for line in &self.lines[first..=last] {
            text.push_str(&line.text);
            text.push(' ');
        }
        text.pop();
        let skip = begin - self.starts[first];
        let span = normalize(&text)
            .source(skip..skip + (end - begin))
            .unwrap_or(0..0);
        let units = |text: &str| text.encode_utf16().count();
        Hit {
            uid: self.uid,
            at: Moment(line.at),
            seq: line.seq,
            until: Moment(line.until),
            from: units(&text[..span.start]),
            to: units(&text[..span.end]),
            text,
        }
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
