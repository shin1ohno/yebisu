//! Find in every terminal of a Herdr 2 connection (issue 1633). Each one is
//! read by a short observing view (`find::observe`), one after another on a
//! thread of its own, and nothing of it is kept but the line shown for it.
use super::find::{QUIET, TICK, observe, search};
use crate::shell::herdr2_frame::session::one_line;
use sheprd_backend::Size;
use sheprd_core_client::{
    CoreBackend,
    wire::{Terminal, TerminalState},
};
use sheprd_terminal::{Emulator, Scroll};
use std::{
    sync::{Mutex, Weak},
    time::{Duration, Instant},
};

/// Terminals read for one search; the others are named as not searched.
pub(crate) const MAX_TERMINALS: usize = 64;
/// Rows of history read of each: the recent output, not all of it.
pub(crate) const HISTORY: u32 = 2_000;
/// How long one terminal may take before the next one's turn.
const LIMIT: Duration = Duration::from_secs(3);

/// What the search says of one terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// `total` matches, and the row of the newest one.
    Found {
        total: u64,
        line: String,
    },
    NotSearched,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) address: String,
    /// The terminal's own name, title or program.
    pub(crate) label: String,
    pub(crate) outcome: Outcome,
}

/// The answers so far. Dropping it ends the search.
#[derive(Debug, Default)]
pub(crate) struct Report(Mutex<(Vec<Entry>, bool)>);

impl Report {
    /// The entries since the last call, and whether these were the last;
    /// `None` while the search adds one.
    pub(crate) fn take(&self) -> Option<(Vec<Entry>, bool)> {
        let mut state = self.0.try_lock().ok()?;
        Some((std::mem::take(&mut state.0), state.1))
    }

    fn add(&self, entry: Entry) {
        if let Ok(mut state) = self.0.lock() {
            state.0.push(entry);
        }
    }

    fn finish(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.1 = true;
        }
    }
}

#[derive(Debug)]
pub(crate) struct AskAll {
    pub(crate) query: String,
    pub(crate) report: Weak<Report>,
}

pub(super) fn start(backend: &CoreBackend, ask: AskAll) {
    let (backend, report) = (backend.clone(), ask.report.clone());
    let started = std::thread::Builder::new()
        .name("yebisu-find-all".into())
        .spawn(move || {
            if let Err(error) = run(&backend, &ask) {
                tracing::warn!(%error, "Herdr 2 find everywhere");
            }
            if let Some(report) = ask.report.upgrade() {
                report.finish();
            }
        });
    if let Err(error) = started {
        tracing::warn!(%error, "Herdr 2 find everywhere");
        if let Some(report) = report.upgrade() {
            report.finish();
        }
    }
}

fn run(backend: &CoreBackend, ask: &AskAll) -> crate::Result<()> {
    let listed = backend.core().list(false)?.terminals;
    for (index, terminal) in open(&listed).enumerate() {
        if ask.report.strong_count() == 0 {
            return Ok(());
        }
        let outcome = if index < MAX_TERMINALS {
            read(backend, terminal, ask)
        } else {
            Some(Outcome::NotSearched)
        };
        if let (Some(outcome), Some(report)) = (outcome, ask.report.upgrade()) {
            report.add(Entry {
                address: terminal.address.clone(),
                label: label(terminal),
                outcome,
            });
        }
    }
    Ok(())
}

/// The live terminals, without those that only show another one
/// (`hc attach`), which is read itself.
fn open(listed: &[Terminal]) -> impl Iterator<Item = &Terminal> {
    let viewers = super::attach::views(listed);
    listed.iter().filter(move |terminal| {
        terminal.state == TerminalState::Live && !viewers.contains_key(&terminal.address)
    })
}

/// `None` when nothing in the terminal matches.
fn read(backend: &CoreBackend, terminal: &Terminal, ask: &AskAll) -> Option<Outcome> {
    let not_searched = Some(Outcome::NotSearched);
    let Ok(size) = Size::new(terminal.cols.max(1), terminal.rows.max(1)) else {
        return not_searched;
    };
    let Ok((attachment, replay)) = observe(backend, &terminal.address, size, HISTORY) else {
        return not_searched;
    };
    let mut emulator = Emulator::new(size, HISTORY as usize);
    let started = Instant::now();
    let mut heard: Option<Instant> = None;
    while started.elapsed() < LIMIT && ask.report.strong_count() > 0 {
        let Ok(chunk) = attachment.read(TICK) else {
            return not_searched;
        };
        if !chunk.bytes.is_empty() {
            emulator.feed(&chunk.bytes);
            drop(emulator.take_events());
            heard = Some(Instant::now());
        }
        let all = super::find::rows(&emulator) >= u64::from(replay);
        if chunk.end.is_some() || heard.is_some_and(|at| all || at.elapsed() >= QUIET) {
            break;
        }
    }
    if heard.is_none() {
        return not_searched;
    }
    let found = search(&mut emulator, &ask.query);
    let newest = found.last()?;
    Some(Outcome::Found {
        total: found.len() as u64,
        line: row_text(&mut emulator, newest.start.row),
    })
}

/// The text of history row `row`, as one short line.
fn row_text(emulator: &mut Emulator, row: u32) -> String {
    let metrics = emulator.scroll_metrics();
    let row = row as usize;
    let offset = metrics.history.saturating_sub(row);
    emulator.scroll(Scroll::Bottom);
    emulator.scroll(Scroll::Lines(i32::try_from(offset).unwrap_or(i32::MAX)));
    let frame = emulator.frame();
    let line = row - (metrics.history - offset).min(row);
    let width = usize::from(frame.width).max(1);
    let cells = frame.cells.chunks(width).nth(line).unwrap_or_default();
    let text = cells.iter().map(|cell| cell.symbol.as_str());
    one_line(text.collect::<String>().trim())
}

fn label(terminal: &Terminal) -> String {
    let program = terminal.argv.first().and_then(|arg| arg.rsplit('/').next());
    let names = [terminal.name.as_deref(), terminal.title.as_deref(), program];
    let names = names.into_iter().flatten().map(one_line);
    let mut names = names.filter(|name| !name.is_empty());
    names.next().unwrap_or_else(|| terminal.address.clone())
}

#[cfg(test)]
#[path = "find_all_tests.rs"]
mod tests;
