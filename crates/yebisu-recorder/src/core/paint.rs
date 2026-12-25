//! The core's own drawings inside a stream: how a paint is recognised, and how
//! one is cut so that rows recorded before are not recorded twice.
//!
//! A paint starts with 160 literal bytes and ends with the core's word on
//! win32 input (`CSI ? 9001 h` or `l`), which `hc attach` never passes on: the
//! prefix alone may be a program that shows another core's terminal.

use std::{borrow::Cow, ops::Range};

/// How `ghostty-vt`'s `Terminal::paint` starts, in every version so far.
pub const PREFIX: &[u8; 160] = b"\x1b[!p\x1b[?2026l\x1b[?9l\x1b[?1000l\x1b[?1001l\x1b[?1002l\
\x1b[?1003l\x1b[?1004l\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1016l\x1b[?2004l\x1b[?1l\x1b[?66l\
\x1b[?2031l\x1b[?2048l\x1b[=0;1u\x1b[?1049l\x1b[?1047l\x1b[?47l\x1b[H\x1b[2J";
const TRAILER: &[u8; 7] = b"\x1b[?9001";
/// Newer cores end whatever sequence was cut off (CAN) before they draw.
const CANCEL: u8 = 0x18;
/// The core keeps at most 4 MiB for one viewer, a paint included.
const MAX_PAINT: usize = (4 << 20) + (64 << 10);

/// For each length of a partial match, the longest shorter one that also ends there.
const BORDERS: [u8; PREFIX.len()] = borders();

const fn borders() -> [u8; PREFIX.len()] {
    let mut table = [0; PREFIX.len()];
    let mut length = 0;
    let mut at = 1;
    while at < PREFIX.len() {
        while length > 0 && PREFIX[at] != PREFIX[length] {
            length = table[length - 1] as usize;
        }
        if PREFIX[at] == PREFIX[length] {
            length += 1;
        }
        // The prefix is 160 bytes long, so every length fits.
        table[at] = length as u8;
        at += 1;
    }
    table
}

/// What a stream is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Bytes of the program.
    Output(Vec<u8>),
    /// The core drew the screen, from the prefix to the trailer.
    Paint(Vec<u8>),
    /// The first paint never came: it was larger than the core keeps for a viewer.
    Unpainted,
    /// The end of a paint whose start had already passed as output.
    LatePaint,
}

#[derive(Debug)]
enum State {
    /// Nothing but a paint may come first.
    Opening(Vec<u8>),
    /// `matched` bytes of the prefix arrived last, `given` of them already passed on.
    Live { matched: usize, given: usize },
    /// The prefix arrived; the trailer has not.
    Painting(Vec<u8>),
}

/// Tells the core's paints from the program's bytes, however the stream is cut.
#[derive(Debug)]
pub struct Detector {
    state: State,
    /// A prefix was passed on as output for want of a trailer: the last bytes
    /// since, in case the trailer still comes.
    doubt: Option<Vec<u8>>,
}

impl Detector {
    /// For a stream that has just been opened: its first paint is still to come.
    pub fn opening() -> Self {
        Self {
            state: State::Opening(Vec::new()),
            doubt: None,
        }
    }

    /// Whether bytes are held back that [`Self::settle`] would give out.
    pub fn holds(&self) -> bool {
        match &self.state {
            State::Opening(held) => !held.is_empty(),
            State::Live { matched, given } => matched > given,
            State::Painting(_) => true,
        }
    }

    /// Whether the first paint is still to come.
    pub fn is_opening(&self) -> bool {
        matches!(self.state, State::Opening(_))
    }

    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<Piece>) {
        let mut rest = bytes;
        while !rest.is_empty() {
            rest = match &mut self.state {
                State::Opening(_) => self.open(rest, out),
                State::Live { .. } => self.live(rest, out),
                State::Painting(_) => self.paint(rest, out),
            };
        }
    }

    /// The stream has been still for a while: a paint arrives in one burst, so
    /// what looks like the start of one is the program's. The doubt is kept.
    pub fn settle(&mut self, out: &mut Vec<Piece>) {
        match &mut self.state {
            State::Opening(held) => {
                if !held.is_empty() {
                    self.state = LIVE;
                    out.push(Piece::Unpainted);
                }
            }
            State::Live { matched, given } => {
                let late = PREFIX[*given..*matched].to_vec();
                *given = *matched;
                self.output(&late, out);
            }
            State::Painting(held) => {
                let held = std::mem::take(held);
                self.release(&held, out);
            }
        }
    }

    fn open<'a>(&mut self, bytes: &'a [u8], out: &mut Vec<Piece>) -> &'a [u8] {
        let State::Opening(held) = &mut self.state else {
            return bytes;
        };
        let bytes = match bytes {
            [CANCEL, rest @ ..] if held.is_empty() => rest,
            _ => bytes,
        };
        let wanted = (PREFIX.len() - held.len()).min(bytes.len());
        held.extend_from_slice(&bytes[..wanted]);
        if !PREFIX.starts_with(held) {
            self.state = LIVE;
            out.push(Piece::Unpainted);
        } else if held.len() == PREFIX.len() {
            self.state = State::Painting(PREFIX.to_vec());
        }
        &bytes[wanted..]
    }

    fn live<'a>(&mut self, bytes: &'a [u8], out: &mut Vec<Piece>) -> &'a [u8] {
        let State::Live { matched, given } = &self.state else {
            return bytes;
        };
        // What is held back goes in front of what came now.
        let (mut matched, held) = (*matched, &PREFIX[*given..*matched]);
        let mut at = held.len();
        let view = if held.is_empty() {
            Cow::Borrowed(bytes)
        } else {
            Cow::Owned([held, bytes].concat())
        };
        while at < view.len() && matched < PREFIX.len() {
            if matched == 0 {
                match view[at..].iter().position(|byte| *byte == PREFIX[0]) {
                    Some(skip) => at += skip,
                    None => break,
                }
            }
            while matched > 0 && view[at] != PREFIX[matched] {
                matched = usize::from(BORDERS[matched - 1]);
            }
            matched += usize::from(view[at] == PREFIX[matched]);
            at += 1;
        }
        // The match may be longer than the view: its start was given out before.
        let whole = matched == PREFIX.len();
        let end = if whole { at } else { view.len() };
        let kept = matched.min(end);
        self.state = if whole {
            State::Painting(PREFIX.to_vec())
        } else {
            State::Live {
                matched,
                given: matched - kept,
            }
        };
        self.output(&view[..end - kept], out);
        &bytes[bytes.len() - (view.len() - end)..]
    }

    fn paint<'a>(&mut self, bytes: &'a [u8], out: &mut Vec<Piece>) -> &'a [u8] {
        let State::Painting(held) = &mut self.state else {
            return bytes;
        };
        let seen = held.len().saturating_sub(TRAILER.len());
        held.extend_from_slice(bytes);
        let Some(end) = trailer(held, seen) else {
            if held.len() > MAX_PAINT {
                let held = std::mem::take(held);
                self.release(&held, out);
            }
            return &[];
        };
        let rest = &bytes[bytes.len() - (held.len() - end)..];
        held.truncate(end);
        let mut paint = std::mem::take(held);
        self.state = LIVE;
        // A program that shows another core's terminal may have started this:
        // the core's own paint is the last one before its trailer.
        let start = last(&paint, PREFIX).unwrap_or(0);
        if start > 0 {
            let ours = paint.split_off(start);
            self.output(&paint, out);
            paint = ours;
        }
        self.doubt = None;
        out.push(Piece::Paint(paint));
        rest
    }

    fn release(&mut self, held: &[u8], out: &mut Vec<Piece>) {
        self.state = LIVE;
        self.doubt = Some(held[held.len().saturating_sub(TRAILER.len())..].to_vec());
        out.push(Piece::Output(held.to_vec()));
    }

    fn output(&mut self, bytes: &[u8], out: &mut Vec<Piece>) {
        if bytes.is_empty() {
            return;
        }
        let late = self.doubt.as_mut().is_some_and(|tail| {
            tail.extend_from_slice(bytes);
            let found = trailer(tail, 0).is_some();
            tail.drain(..tail.len().saturating_sub(TRAILER.len()));
            found
        });
        out.push(Piece::Output(bytes.to_vec()));
        if late {
            self.doubt = None;
            out.push(Piece::LatePaint);
        }
    }
}

const LIVE: State = State::Live {
    matched: 0,
    given: 0,
};

/// Where the trailer ends, looking from `from` on.
fn trailer(bytes: &[u8], from: usize) -> Option<usize> {
    let tail = bytes.get(from..)?;
    tail.windows(TRAILER.len() + 1)
        .position(|window| {
            window.starts_with(TRAILER) && matches!(window[TRAILER.len()], b'h' | b'l')
        })
        .map(|at| from + at + TRAILER.len() + 1)
}

fn last(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes
        .windows(wanted.len())
        .rposition(|window| window == wanted)
}

/// A paint taken apart: rows that have scrolled away, then the screen.
#[derive(Debug)]
pub struct Drawing<'a> {
    bytes: &'a [u8],
    /// Each row of history, without its line end.
    rows: Vec<Range<usize>>,
    /// Where the bytes start that push the history away and draw the screen.
    screen: usize,
}

impl<'a> Drawing<'a> {
    pub fn read(bytes: &'a [u8]) -> Self {
        let start = PREFIX.len().min(bytes.len());
        // Rows end in CR LF. Only the lines that push the history off the
        // screen are bare, and there is at least one more than the screen has.
        let mut rows = Vec::new();
        let screen = bytes
            .windows(3)
            .position(|window| window == b"\r\n\n")
            .filter(|at| *at >= start);
        if let Some(end) = screen {
            let mut row = start;
            let mut at = start;
            while at < end {
                let next = bytes[at..end]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(end, |skip| at + skip);
                let text = if next < end { next - 1 } else { end };
                rows.push(row..text.max(row));
                at = next + 1;
                row = at;
            }
        }
        Self {
            bytes,
            rows,
            screen: screen.unwrap_or(start),
        }
    }

    /// Whether there is a drawing at all, and not nothing in the place of one
    /// that never came.
    pub fn is_whole(&self) -> bool {
        self.bytes.starts_with(PREFIX)
    }

    /// Rows of history before the screen.
    pub fn history(&self) -> usize {
        self.rows.len()
    }

    /// The characters of a history row that are not blank.
    pub fn row(&self, row: usize) -> String {
        self.rows
            .get(row)
            .map(|range| plain(&self.bytes[range.clone()]))
            .unwrap_or_default()
    }

    /// The same drawing without the first `count` rows of history.
    pub fn without(&self, count: usize) -> Vec<u8> {
        if count == 0 {
            return self.bytes.to_vec();
        }
        let start = PREFIX.len().min(self.bytes.len());
        let mut out = self.bytes[..start].to_vec();
        match self.rows.get(count) {
            Some(row) => {
                pen(&self.bytes[start..row.start], &mut out);
                out.extend_from_slice(&self.bytes[row.start..]);
            }
            // Nothing is left to push away: the screen is drawn on a clear one.
            None => {
                let rest = &self.bytes[self.screen..];
                let pushed = rest.iter().take_while(|b| matches!(b, b'\r' | b'\n'));
                out.extend_from_slice(b"\x1b[0m");
                out.extend_from_slice(&rest[pushed.count()..]);
            }
        }
        out
    }
}

/// One escape sequence at the front of `bytes`, which start with ESC.
fn sequence(bytes: &[u8]) -> usize {
    let len = match bytes.get(1) {
        Some(b'[') => bytes[2..]
            .iter()
            .position(|byte| (0x40..=0x7e).contains(byte))
            .map(|at| at + 3),
        Some(b']' | b'P' | b'_' | b'^') => bytes[2..]
            .iter()
            .position(|byte| matches!(byte, 0x07 | 0x1b))
            .map(|at| at + 3 + usize::from(bytes[at + 2] == 0x1b)),
        Some(_) => Some(2),
        None => Some(1),
    };
    len.unwrap_or(bytes.len()).min(bytes.len())
}

/// The colours and the link in force after `bytes`, as sequences.
fn pen(bytes: &[u8], out: &mut Vec<u8>) {
    let (mut colours, mut link) = (Vec::new(), Vec::new());
    let mut at = 0;
    while let Some(skip) = bytes[at..].iter().position(|byte| *byte == 0x1b) {
        at += skip;
        let found = &bytes[at..at + sequence(&bytes[at..])];
        at += found.len();
        if matches!(found, b"\x1b[0m" | b"\x1b[m") {
            colours.clear();
        } else if found.starts_with(b"\x1b[") && found.ends_with(b"m") {
            colours.extend_from_slice(found);
        } else if found.starts_with(b"\x1b]8;") {
            link = found.to_vec();
        }
    }
    out.extend_from_slice(b"\x1b[0m");
    out.extend_from_slice(&colours);
    out.extend_from_slice(&link);
}

/// The characters among `bytes` that are not blank and no part of a sequence.
pub(crate) fn plain(bytes: &[u8]) -> String {
    let mut text = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == 0x1b {
            at += sequence(&bytes[at..]);
        } else {
            text.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&text)
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
