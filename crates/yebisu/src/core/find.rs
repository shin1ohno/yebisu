//! Find in a Herdr 2 terminal (issue 89). A core has no search, so the
//! terminal's history is read by a second view of it: an observer, which
//! types nothing and leaves the terminal's size alone. It starts with the
//! first search of an open find bar and ends with the bar, on a thread of
//! its own, so neither the UI nor the terminal's own output waits for it.
use super::history::{CORE_ATTACH_HISTORY_LINES, CORE_SCROLLBACK_LINES};
use crate::find::{
    State,
    rows::{Matcher, choose},
};
use sheprd_backend::Size;
use sheprd_client::scrollback::{SearchDirection, TextPoint, TextRange};
use sheprd_core_client::{Attachment, CoreBackend, wire::Attach};
use sheprd_terminal::{Emulator, Scroll};
use std::{
    sync::{
        Mutex, Weak,
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, Instant},
};

/// Searches waiting for the reader; the newest one is answered.
const QUEUE: usize = 8;
/// Cells of history asked for (the fork's `MAX_REPLAY_CELLS`).
const MAX_REPLAY_CELLS: u32 = 2_000_000;
pub(super) const TICK: Duration = Duration::from_millis(20);
/// A history that stopped arriving for this long is all there is.
pub(super) const QUIET: Duration = Duration::from_millis(300);
/// The longest wait for a history that keeps arriving, or never does.
pub(super) const FIRST_READ: Duration = Duration::from_secs(8);

/// Where the find bar takes its answers from. Dropping it ends the reader.
#[derive(Debug, Default)]
pub(crate) struct Answers(Mutex<Option<(String, Result<Found, State>)>>);

impl Answers {
    /// The newest answer; `None` too while the reader writes one.
    pub(crate) fn take(&self) -> Option<(String, Result<Found, State>)> {
        self.0.try_lock().ok()?.take()
    }

    fn put(&self, id: String, answer: Result<Found, State>) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some((id, answer));
        }
    }
}

/// One search of `pane`, whose rows count from the top of its history.
#[derive(Debug)]
pub(crate) struct Ask {
    pub(crate) id: String,
    pub(crate) pane: String,
    pub(crate) query: String,
    pub(crate) direction: SearchDirection,
    /// The match shown now, in the reader's rows as it answered them.
    pub(crate) previous: Option<TextRange>,
    /// Rows from the end of the terminal up to where a first search starts.
    pub(crate) above_end: u32,
    /// The pane's rows, history and screen, as drawn.
    pub(crate) rows: u64,
    pub(crate) size: Size,
    pub(crate) answers: Weak<Answers>,
}

impl Ask {
    fn answer(self, answer: Result<Found, State>) {
        if let Some(answers) = self.answers.upgrade() {
            answers.put(self.id, answer);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) total: u64,
    /// The chosen match and its number, 0 at the top; `None` without any.
    pub(crate) current: Option<(u64, TextRange)>,
    /// The rows searched, history and screen.
    pub(crate) rows: u64,
    /// The text of the row the chosen match starts in.
    pub(crate) line: String,
}

/// The worker's way to the reader of the terminal searched last.
#[derive(Default)]
pub(super) struct Finder {
    reader: Option<(String, SyncSender<Ask>)>,
}

impl Finder {
    pub(super) fn ask(&mut self, backend: &CoreBackend, mut ask: Ask) {
        if let Some((pane, queue)) = &self.reader
            && *pane == ask.pane
        {
            match queue.try_send(ask) {
                Ok(()) => return,
                Err(TrySendError::Full(ask)) => return ask.answer(Err(State::SendFailed)),
                // That reader ended with an earlier find bar.
                Err(TrySendError::Disconnected(back)) => ask = back,
            }
        }
        let (queue, asks) = sync_channel(QUEUE);
        self.reader = Some((ask.pane.clone(), queue));
        let (backend, answers, id) = (backend.clone(), ask.answers.clone(), ask.id.clone());
        let started = std::thread::Builder::new()
            .name("yebisu-core-find".into())
            .spawn(move || {
                if let Err(error) = read(&backend, ask, &asks) {
                    tracing::warn!(%error, "Herdr 2 find");
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "Herdr 2 find");
            if let Some(answers) = answers.upgrade() {
                answers.put(id, Err(State::SendFailed));
            }
        }
    }
}

/// A second view of `pane` that types nothing and sizes nothing, and the rows
/// of history it was asked for.
pub(super) fn observe(
    backend: &CoreBackend,
    pane: &str,
    size: Size,
    history: u32,
) -> sheprd_core_client::Result<(Attachment, u32)> {
    // As the drawn view's own replay is bounded: a wide terminal gives fewer.
    let replay = history.min(MAX_REPLAY_CELLS / u32::from(size.cols()));
    let attachment = backend.core().attach(&Attach {
        cols: size.cols(),
        rows: size.rows(),
        history: replay,
        observe: true,
        terminal: pane,
        ..Attach::default()
    })?;
    Ok((attachment, replay))
}

fn read(backend: &CoreBackend, first: Ask, asks: &Receiver<Ask>) -> crate::Result<()> {
    let mut size = first.size;
    let (attachment, replay) = match observe(backend, &first.pane, size, CORE_ATTACH_HISTORY_LINES)
    {
        Ok(opened) => opened,
        Err(error) => {
            first.answer(Err(State::SendFailed));
            return Err(error.into());
        }
    };
    let mut bar = first.answers.clone();
    let mut emulator = Emulator::new(size, CORE_SCROLLBACK_LINES);
    let mut found: Option<(String, Vec<TextRange>)> = None;
    let mut waiting = Some(first);
    let mut asked = Instant::now();
    // Rows the drawn view had and this one never got, as of the last answer.
    let mut lacking = 0;
    let started = Instant::now();
    let mut heard: Option<Instant> = None;
    let mut painted = false;
    loop {
        if let Some(ask) = asks.try_iter().last() {
            // A bar opened again over the same terminal goes on with it.
            bar = ask.answers.clone();
            waiting = Some(ask);
            asked = Instant::now();
        }
        if waiting.is_none() && bar.strong_count() == 0 {
            return Ok(());
        }
        let chunk = attachment.read(TICK)?;
        if !chunk.bytes.is_empty() {
            emulator.feed(&chunk.bytes);
            // Bells and titles are the drawn view's; here they only pile up.
            drop(emulator.take_events());
            heard = Some(Instant::now());
            found = None;
        }
        if chunk.end.is_some() {
            if let Some(ask) = waiting {
                ask.answer(Err(State::SendFailed));
            }
            return Ok(());
        }
        let Some(ask) = waiting.take() else {
            continue;
        };
        if ask.size != size {
            size = ask.size;
            emulator.resize(size);
            found = None;
        }
        // The first search waits for the history to be here.
        // The screen, with the newest rows, follows the history.
        let whole = ask.rows.min(u64::from(replay) + u64::from(size.rows()));
        painted |= arrived(
            rows(&emulator),
            whole,
            heard.map(|at| at.elapsed()),
            started.elapsed(),
        );
        // Output reaches the drawn view first: what the person sees there and
        // this view still lacks is on its way.
        let short = whole.saturating_sub(rows(&emulator));
        if !painted || (short > lacking && asked.elapsed() < QUIET) {
            waiting = Some(ask);
            continue;
        }
        lacking = short;
        if heard.is_none() {
            ask.answer(Err(State::TimedOut));
            continue;
        }
        let found = match &mut found {
            Some((query, found)) if *query == ask.query => found,
            found => {
                let matches = search(&mut emulator, &ask.query);
                &mut found.insert((ask.query.clone(), matches)).1
            }
        };
        let rows = rows(&emulator);
        let cursor = TextPoint {
            row: u32::try_from(rows)
                .unwrap_or(u32::MAX)
                .saturating_sub(ask.above_end),
            col: 0,
        };
        let current = choose(found, ask.direction, ask.previous, cursor)
            .and_then(|index| Some((index as u64, *found.get(index)?)));
        let total = found.len() as u64;
        let line = current.map(|(_, range)| row_text(&mut emulator, range.start.row));
        ask.answer(Ok(Found {
            total,
            current,
            rows,
            line: line.unwrap_or_default(),
        }));
    }
}

/// Whether the history asked for is here: all `whole` rows, or what came
/// before a pause of the link, `quiet` since the last bytes.
pub(super) fn arrived(rows: u64, whole: u64, quiet: Option<Duration>, waited: Duration) -> bool {
    quiet.is_some_and(|quiet| rows >= whole || quiet >= QUIET) || waited >= FIRST_READ
}

pub(super) fn rows(emulator: &Emulator) -> u64 {
    let metrics = emulator.scroll_metrics();
    metrics.history as u64 + u64::from(metrics.rows)
}

/// The text of row `row`, history included.
pub(super) fn row_text(emulator: &mut Emulator, row: u32) -> String {
    let metrics = emulator.scroll_metrics();
    let row = row as usize;
    let offset = metrics.history.saturating_sub(row);
    emulator.scroll(Scroll::Bottom);
    emulator.scroll(Scroll::Lines(i32::try_from(offset).unwrap_or(i32::MAX)));
    let frame = emulator.frame();
    emulator.scroll(Scroll::Bottom);
    let line = row - (metrics.history - offset).min(row);
    let width = usize::from(frame.width).max(1);
    let cells = frame.cells.chunks(width).nth(line).unwrap_or_default();
    crate::find::rows::text(cells)
}

/// Every match in the history and the screen. The view moves over them page
/// by page and ends at the bottom, where output keeps it.
pub(super) fn search(emulator: &mut Emulator, query: &str) -> Vec<TextRange> {
    let mut matcher = Matcher::new(query);
    let mut next = 0;
    emulator.scroll(Scroll::Top);
    loop {
        let metrics = emulator.scroll_metrics();
        let top = metrics.history - metrics.offset;
        let frame = emulator.frame();
        let width = usize::from(frame.width).max(1);
        for (row, cells) in (top..).zip(frame.cells.chunks(width)) {
            if row >= next {
                matcher.row(u32::try_from(row).unwrap_or(u32::MAX), cells);
                next = row + 1;
            }
        }
        if metrics.offset == 0 {
            return matcher.finish();
        }
        emulator.scroll(Scroll::Lines(-i32::from(metrics.rows.max(1))));
    }
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
