//! The whole text of a Herdr 2 terminal, for Copy after Select All (parity
//! #871): read once by a second view that types nothing (`find::observe`),
//! on a thread of its own.
use super::{
    find::{TICK, arrived, observe, rows},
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
use std::{sync::Weak, time::Instant};

#[derive(Debug)]
pub(crate) struct Ask {
    pub(crate) pane: String,
    pub(crate) size: Size,
    /// The pane's rows, history and screen, as drawn.
    pub(crate) rows: u64,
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
    let (attachment, replay) = observe(backend, &ask.pane, ask.size, CORE_ATTACH_HISTORY_LINES)?;
    let mut emulator = Emulator::new(ask.size, CORE_SCROLLBACK_LINES);
    let whole = ask.rows.min(u64::from(replay) + u64::from(ask.size.rows()));
    let started = Instant::now();
    let mut heard: Option<Instant> = None;
    loop {
        if ask.reading.strong_count() == 0 {
            return Ok(None);
        }
        let chunk = attachment.read(TICK)?;
        if !chunk.bytes.is_empty() {
            emulator.feed(&chunk.bytes);
            drop(emulator.take_events());
            heard = Some(Instant::now());
        }
        let quiet = heard.map(|at| at.elapsed());
        if chunk.end.is_some() || arrived(rows(&emulator), whole, quiet, started.elapsed()) {
            break;
        }
    }
    if heard.is_none() {
        return Ok(Some(Outcome::Failed));
    }
    let read = rows(&emulator);
    Ok(Some(match all_text(&mut emulator, ask.join_wrapped) {
        Some(text) => Outcome::Text {
            text,
            newest: (read < ask.rows).then_some(read),
        },
        None => Outcome::TooLong,
    }))
}

/// Every row, history first, without the blank ones at the end; `None` past
/// the bound of a copy. A row the terminal wrapped goes on in the next one
/// when `join_wrapped`.
fn all_text(emulator: &mut Emulator, join_wrapped: bool) -> Option<String> {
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
            let line = text(cells);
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
