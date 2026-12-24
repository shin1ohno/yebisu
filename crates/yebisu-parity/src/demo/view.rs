//! From lines to terminal bytes. A demo terminal prints lines that scroll
//! away, and keeps one region at the bottom that it draws again in place: a
//! question, or the text being written. The region's rows never wrap, so the
//! way back to its top is known without asking the terminal.
use super::{
    draft::Draft,
    line::{Line, Tone, cells, clip, line, write},
};
use std::collections::VecDeque;

/// Output kept for viewers that follow along, in bytes.
const MAX_LOG: usize = 64 << 10;
/// The most rows a draft takes.
const MAX_DRAFT_ROWS: usize = 8;

/// The rows a terminal draws again in place, and the cursor in them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Region {
    pub(super) lines: Vec<Line>,
    /// The row of the cursor, and the text left of it there.
    pub(super) row: usize,
    pub(super) before: Line,
}

impl Region {
    /// Adds a row under the others.
    pub(super) fn push(&mut self, line: Line) {
        self.lines.push(line);
    }

    /// Adds `line` and puts the cursor at its end.
    pub(super) fn point(&mut self, line: Line) {
        self.row = self.lines.len();
        self.before.clone_from(&line);
        self.lines.push(line);
    }

    /// Adds the rows of `draft`, the first after `first` and the others after
    /// `next`, in `cols` cells; `active` puts the cursor in it.
    pub(super) fn draft(
        &mut self,
        draft: &Draft,
        (first, next): (&Line, &Line),
        cols: usize,
        active: bool,
    ) {
        let wide = |line: &Line| line.iter().map(|span| cells(&span.text)).sum::<usize>();
        let width = cols.saturating_sub(wide(first).max(wide(next)));
        let shown = draft.rows(width.max(1), MAX_DRAFT_ROWS);
        for (at, row) in shown.rows.iter().enumerate() {
            let lead = if at == 0 { first } else { next };
            let with = |text: &str| [lead.clone(), line(Tone::Plain, text)].concat();
            if active && at == shown.row {
                self.row = self.lines.len();
                self.before = with(&shown.before);
            }
            self.lines.push(with(row));
        }
    }

    /// The region in a terminal of this size: no row wraps, and none is
    /// above the screen. One column stays free for the cursor.
    pub(super) fn fit(mut self, cols: u16, rows: u16) -> Self {
        let cols = usize::from(cols).saturating_sub(1);
        let over = self.lines.len().saturating_sub(usize::from(rows.max(1)));
        let above = over.min(self.row);
        self.lines.drain(..above);
        self.lines.truncate(usize::from(rows.max(1)));
        self.row -= above;
        for line in &mut self.lines {
            *line = clip(line, cols);
        }
        self.before = clip(&self.before, cols);
        self
    }

    /// Draws the region from the start of an empty row, and leaves the cursor
    /// at its place. The text left of the cursor is drawn twice: the terminal
    /// itself then finds the column, however wide it draws each character.
    fn draw(&self, out: &mut Vec<u8>) {
        for (at, line) in self.lines.iter().enumerate() {
            if at > 0 {
                out.extend(b"\r\n");
            }
            write(line, out);
        }
        let below = self.lines.len().saturating_sub(self.row + 1);
        if below > 0 {
            out.extend(format!("\x1b[{below}A").bytes());
        }
        out.push(b'\r');
        write(&self.before, out);
    }

    /// Bytes that take `self` off the screen, print `lines`, and draw `next`.
    pub(super) fn update(&self, lines: &VecDeque<Line>, next: &Self) -> Vec<u8> {
        let mut out = b"\r".to_vec();
        if self.row > 0 {
            out.extend(format!("\x1b[{}A", self.row).bytes());
        }
        out.extend(b"\x1b[J");
        print(lines.iter(), &mut out);
        next.draw(&mut out);
        out
    }

    /// Bytes that draw a whole screen: `lines` and then the region.
    pub(super) fn paint<'a>(&self, lines: impl Iterator<Item = &'a Line>) -> Vec<u8> {
        let mut out = b"\x1b[0m\x1b[?2004h\x1b[?25h\x1b[H\x1b[2J\x1b[3J".to_vec();
        print(lines, &mut out);
        self.draw(&mut out);
        out
    }
}

fn print<'a>(lines: impl Iterator<Item = &'a Line>, out: &mut Vec<u8>) {
    for line in lines {
        write(line, out);
        out.extend(b"\r\n");
    }
}

/// The newest output, by position in everything ever sent.
#[derive(Clone, Debug, Default)]
pub(super) struct Log {
    start: u64,
    bytes: VecDeque<u8>,
}

impl Log {
    pub(super) fn push(&mut self, bytes: &[u8]) {
        if bytes.len() > MAX_LOG {
            self.restart();
            return;
        }
        let over = (self.bytes.len() + bytes.len()).saturating_sub(MAX_LOG);
        self.bytes.drain(..over);
        self.start += over as u64;
        self.bytes.extend(bytes);
    }

    /// Every viewer has to paint the screen again.
    pub(super) fn restart(&mut self) {
        self.start = self.end() + 1;
        self.bytes.clear();
    }

    /// The position after the newest byte.
    pub(super) fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    /// The bytes after position `seen`, or none when some of them are gone.
    pub(super) fn since(&self, seen: u64) -> Option<Vec<u8>> {
        let skip = usize::try_from(seen.checked_sub(self.start)?).ok()?;
        (skip <= self.bytes.len()).then(|| self.bytes.iter().skip(skip).copied().collect())
    }
}
