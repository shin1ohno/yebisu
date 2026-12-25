//! The whole text of a Herdr 2 terminal, for Copy after Select All (parity
//! #871): read once by a second view that types nothing (`find::observe`),
//! on a thread of its own.
use super::{
    find::{FIRST_READ, QUIET, TICK, observe, rows},
    history::{CORE_ATTACH_HISTORY_LINES, CORE_SCROLLBACK_LINES},
};
use crate::{
    find::rows::text,
    handoff::TEXT_LIMIT,
    handoff_view::select_all::{Outcome, Reading},
    terminal_links::SOFT_WRAP,
};
use sheprd_backend::Size;
use sheprd_core_client::CoreBackend;
use sheprd_terminal::{Emulator, Scroll};
use std::{
    sync::Weak,
    time::{Duration, Instant},
};

/// A part of the pane by cells: the row, from the top as the pane is drawn,
/// and the column of the first and of the last one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) from: (u32, u16),
    pub(crate) to: (u32, u16),
    /// Rows near each end that were on screen, and their text. The second
    /// view may keep another number of rows, so these say which is which.
    pub(crate) head: Vec<(u32, String)>,
    pub(crate) tail: Vec<(u32, String)>,
    /// What the first row has from the first cell on, and the last row up to
    /// the last one.
    pub(crate) ends: (String, String),
}

#[derive(Debug)]
pub(crate) struct Ask {
    pub(crate) pane: String,
    pub(crate) size: Size,
    /// The pane's rows, history and screen, as drawn.
    pub(crate) rows: u64,
    /// All of it without one.
    pub(crate) span: Option<Span>,
    pub(crate) join_wrapped: bool,
    pub(crate) reading: Weak<Reading>,
}

pub(super) fn start(backend: &CoreBackend, ask: Ask) {
    let (backend, reading) = (backend.clone(), ask.reading.clone());
    let started = std::thread::Builder::new()
        .name("yebisu-read-all".into())
        .spawn(move || {
            let outcome = read(&backend, &ask).unwrap_or_else(|error| {
                tracing::warn!(%error, "Herdr 2 read all");
                Some(Outcome::Failed)
            });
            if let (Some(outcome), Some(reading)) = (outcome, ask.reading.upgrade()) {
                reading.put(outcome);
            }
        });
    if let Err(error) = started {
        tracing::warn!(%error, "Herdr 2 read all");
        if let Some(reading) = reading.upgrade() {
            reading.put(Outcome::Failed);
        }
    }
}

/// `None` when nobody waits any more.
fn read(backend: &CoreBackend, ask: &Ask) -> crate::Result<Option<Outcome>> {
    let (attachment, _) = observe(backend, &ask.pane, ask.size, CORE_ATTACH_HISTORY_LINES)?;
    let mut emulator = Emulator::new(ask.size, CORE_SCROLLBACK_LINES);
    let mut replayed = Replay::new(ask.size.rows());
    let started = Instant::now();
    let mut heard: Option<Instant> = None;
    loop {
        if ask.reading.strong_count() == 0 {
            return Ok(None);
        }
        let chunk = attachment.read(TICK)?;
        if !chunk.bytes.is_empty() {
            emulator.feed(&replayed.next(&chunk.bytes));
            drop(emulator.take_events());
            heard = Some(Instant::now());
        }
        // The number of rows says nothing: the history is scrolled out before
        // the screen is painted, so the last rows are there and still empty.
        let painting = replayed.seam.is_some() && ask.rows > u64::from(ask.size.rows());
        let pause = if painting { STALL } else { QUIET };
        if chunk.end.is_some() || heard.is_some_and(|at| at.elapsed() >= pause) {
            break;
        }
        // A terminal that prints on is never quiet; its screen came long ago.
        let patience = if painting { LONGEST } else { FIRST_READ };
        if started.elapsed() >= patience {
            if painting {
                return Ok(Some(Outcome::Failed));
            }
            break;
        }
    }
    emulator.feed(&replayed.rest());
    if heard.is_none() {
        return Ok(Some(Outcome::Failed));
    }
    let read = rows(&emulator);
    let cells = match &ask.span {
        None => None,
        Some(span) => match place(&row_texts(&mut emulator), span, ask.rows) {
            Some(cells) => Some(cells),
            None => return Ok(Some(Outcome::Failed)),
        },
    };
    Ok(Some(
        match text_of(&mut emulator, cells, ask.join_wrapped) {
            Some(text) => Outcome::Text {
                text,
                newest: (cells.is_none() && read + OWN_ROWS < ask.rows).then_some(read),
            },
            None => Outcome::TooLong,
        },
    ))
}

/// The bytes a core attaches with, without two empty rows that are not the
/// terminal's: it clears a screen that is clear, which leaves a row above the
/// history, and it scrolls the history out by a whole screen, one row more
/// than there is.
struct Replay {
    clear: Option<Vec<u8>>,
    seam: Option<Vec<u8>>,
    /// The end of what came, which may be the start of either.
    held: Vec<u8>,
}

/// The rows `Replay` leaves out, which the drawn pane may have.
const OWN_ROWS: u64 = 2;
const CLEAR: &[u8] = b"\x1b[H\x1b[2J";

impl Replay {
    fn new(rows: u16) -> Self {
        let mut seam = vec![b'\n'; usize::from(rows)];
        seam.extend(CLEAR);
        Self {
            clear: Some(CLEAR.to_vec()),
            seam: Some(seam),
            held: Vec::new(),
        }
    }

    /// What of `bytes` and those before can be shown now.
    fn next(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.held);
        all.extend(bytes);
        let mut shown = Vec::new();
        if let Some(clear) = &self.clear {
            let Some(at) = find(&all, clear) else {
                return self.hold(shown, all, CLEAR.len());
            };
            let after = all.split_off(at + clear.len());
            all.truncate(at);
            shown = all;
            all = after;
            self.clear = None;
        }
        let Some(seam) = &self.seam else {
            shown.extend(all);
            return shown;
        };
        let Some(at) = find(&all, seam) else {
            let length = seam.len();
            return self.hold(shown, all, length);
        };
        all.remove(at);
        shown.extend(all);
        self.seam = None;
        shown
    }

    /// Keeps the last bytes that may begin a pattern of `length`.
    fn hold(&mut self, mut shown: Vec<u8>, mut all: Vec<u8>, length: usize) -> Vec<u8> {
        self.held = all.split_off(all.len().saturating_sub(length - 1));
        shown.extend(all);
        shown
    }

    /// What was held back, once nothing more comes.
    fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

fn find(bytes: &[u8], pattern: &[u8]) -> Option<usize> {
    bytes
        .windows(pattern.len())
        .position(|window| window == pattern)
}

/// How long the link may pause before the screen is painted.
const STALL: Duration = Duration::from_secs(2);
/// The longest wait for the screen; `select_all.rs` waits a little more.
const LONGEST: Duration = Duration::from_secs(18);

type Cells = ((u32, u16), (u32, u16));

/// The ends of `span` among `rows`, the second view's. Each end is the place
/// nearest to where the drawn pane, of `drawn` rows, has it, counted from the
/// bottom, at which every row seen near it reads the same. `None` when it is
/// gone, or nothing near it was seen.
fn place(rows: &[String], span: &Span, drawn: u64) -> Option<Cells> {
    let count = i64::try_from(rows.len()).ok()?;
    let at = |row: u32, by: i64| usize::try_from(i64::from(row) + by).ok();
    let shift = |end: u32, seen: &[(u32, String)], near: i64| {
        let fits = |by: &i64| {
            let text = |row: u32| at(row, *by).and_then(|row| rows.get(row));
            text(end).is_some() && seen.iter().all(|(row, seen)| text(*row) == Some(seen))
        };
        (0..=count)
            .flat_map(|away| [near - away, near + away])
            .find(fits)
            .filter(|_| !seen.is_empty())
    };
    let near = count - i64::try_from(drawn).ok()?;
    let head = shift(span.from.0, &span.head, near)?;
    let tail = shift(span.to.0, &span.tail, head)?;
    let from = u32::try_from(at(span.from.0, head)?).ok()?;
    let to = u32::try_from(at(span.to.0, tail)?).ok()?;
    (from <= to).then_some(((from, span.from.1), (to, span.to.1)))
}

fn row_texts(emulator: &mut Emulator) -> Vec<String> {
    let mut rows = Vec::new();
    emulator.scroll(Scroll::Top);
    loop {
        let metrics = emulator.scroll_metrics();
        let top = metrics.history - metrics.offset;
        let frame = emulator.frame();
        let width = usize::from(frame.width).max(1);
        let known = rows.len().saturating_sub(top);
        rows.extend(frame.cells.chunks(width).skip(known).map(text));
        if metrics.offset == 0 {
            return rows;
        }
        emulator.scroll(Scroll::Lines(-i32::from(metrics.rows.max(1))));
    }
}

/// Every row, or those of `span`, history first, without the blank ones at the end; `None` past
/// the bound of a copy. A row the terminal wrapped goes on in the next one
/// when `join_wrapped`.
fn text_of(emulator: &mut Emulator, span: Option<Cells>, join_wrapped: bool) -> Option<String> {
    let (mut out, mut kept, mut next) = (String::new(), 0, 0);
    emulator.scroll(Scroll::Top);
    loop {
        let metrics = emulator.scroll_metrics();
        let top = metrics.history - metrics.offset;
        let frame = emulator.frame();
        let width = usize::from(frame.width).max(1);
        for (row, cells) in (top..).zip(frame.cells.chunks(width)) {
            if row < next {
                continue;
            }
            next = row + 1;
            let line = match span {
                None => text(cells),
                Some((from, to)) => {
                    let row = u32::try_from(row).unwrap_or(u32::MAX);
                    if row < from.0 || row > to.0 {
                        continue;
                    }
                    let left = if row == from.0 { from.1 } else { 0 };
                    let right = if row == to.0 { to.1 } else { u16::MAX };
                    let columns = usize::from(left)..=usize::from(right).min(width - 1);
                    text(cells.get(columns).unwrap_or(&[]))
                }
            };
            out.push_str(&line);
            if !line.is_empty() {
                kept = out.len();
            }
            if kept > TEXT_LIMIT {
                return None;
            }
            let wrapped = cells.last().is_some_and(|c| c.modifier & SOFT_WRAP != 0);
            if !(join_wrapped && wrapped) {
                out.push('\n');
            }
        }
        if metrics.offset == 0 {
            out.truncate(kept);
            return Some(out);
        }
        emulator.scroll(Scroll::Lines(-i32::from(metrics.rows.max(1))));
    }
}

#[cfg(test)]
#[path = "read_all_tests.rs"]
mod tests;
