//! Select All: a terminal's screen and history (parity #871), by Command-A or
//! the edit menu. The pane is highlighted whole and stays so while it
//! prints; Copy then asks the host for the text, as the iPad has only what is
//! drawn: Herdr 1 with `pane.selection.read`, Herdr 2 with a second view
//! (`core/read_all.rs`).
use super::long_selection::{Long, Unseen, pane_of};
use crate::{
    app::Smoke,
    handoff::{Selection, Stamp, TEXT_LIMIT},
    live::Live,
    terminal::InputTarget,
    terminal_view::Shape,
};
use gpui::{ClipboardItem, Context, Window};
use sheprd_backend::Size;
use sheprd_client::{
    Method,
    scrollback::{ScrollbackResponse, SelectionReadParams, TextPoint, decode_response},
};
use std::{
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

const LOOK: Duration = Duration::from_millis(50);
/// Longer than `core/read_all.rs` waits for a history.
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// `newest` is how many rows it is when the host gave only the newest.
    Text {
        text: String,
        newest: Option<u64>,
    },
    TooLong,
    Failed,
}

/// Where the text arrives. Dropping it ends the read.
#[derive(Debug, Default)]
pub(crate) struct Reading {
    slot: Mutex<Option<Outcome>>,
    /// How the text of Herdr 1 has to begin and end (`Span::ends`): rows are
    /// asked for by number, and output may have moved them.
    ends: Option<(String, String)>,
}

impl Reading {
    pub(crate) fn put(&self, outcome: Outcome) {
        if let Ok(mut slot) = self.slot.lock() {
            slot.get_or_insert(outcome);
        }
    }

    fn is_whole(&self, text: &str) -> bool {
        let letters = |text: &str| text.split_whitespace().collect::<String>();
        self.ends.as_ref().is_none_or(|(first, last)| {
            let text = letters(text);
            text.starts_with(&letters(first)) && text.ends_with(&letters(last))
        })
    }

    fn take(&self) -> Option<Outcome> {
        self.slot.try_lock().ok()?.take()
    }
}

/// Herdr 1's request for the text, and where its answer goes.
pub(crate) type Ticket = (String, Weak<Reading>);

/// Takes the answer of the request `id`; called by the only reader of `Live`.
pub(crate) fn receive(live: &mut Live, id: &str, response: &serde_json::Value) {
    let Some((_, reading)) = live.read_all.take_if(|(asked, _)| asked == id) else {
        return;
    };
    if let Some(reading) = reading.upgrade() {
        reading.put(match decode_response(response) {
            Ok(ScrollbackResponse::PaneSelection(result)) if result.text.len() > TEXT_LIMIT => {
                Outcome::TooLong
            }
            Ok(ScrollbackResponse::PaneSelection(result)) if !reading.is_whole(&result.text) => {
                Outcome::Failed
            }
            Ok(ScrollbackResponse::PaneSelection(result)) => Outcome::Text {
                text: result.text.trim_end_matches('\n').to_owned(),
                newest: None,
            },
            _ => Outcome::Failed,
        });
    }
}

/// The request `id` was refused.
pub(crate) fn reject(live: &mut Live, id: Option<&str>) {
    let refused = live
        .read_all
        .take_if(|(asked, _)| Some(asked.as_str()) == id);
    if let Some(reading) = refused.and_then(|(_, reading)| reading.upgrade()) {
        reading.put(Outcome::Failed);
    }
}

impl Smoke {
    /// Selects everything in the terminal that takes the keys: with its
    /// history where the host can read that, else what is drawn.
    pub(crate) fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_terminal_input();
        self.sync_handoff();
        self.terminal_focus.focus(window, cx);
        let Some((selection, long)) = self.all_of_pane() else {
            return self.select_shown(cx);
        };
        self.terminal.shape = Shape::Cells;
        self.input_transition(|this| {
            this.handoff.yield_to_touch();
            this.handoff.passive_highlight = false;
            this.terminal.input.detach();
            this.handoff.selection = Some(selection);
            this.handoff.long = Some(long);
        });
        cx.notify();
    }

    fn all_of_pane(&self) -> Option<(Selection, Long)> {
        let InputTarget::Pane(id) = &self.handoff.stamp.as_ref()?.destination.target else {
            return None;
        };
        let read = Method::PaneSelectionRead.advertised_in(&self.terminal.live.methods);
        if self.edit_menu.pressed_pane().is_some() || !(read || self.terminal.core.is_some()) {
            return None;
        }
        let (long, selection) = Long::all(self.terminal.live.surface.as_ref()?, id)?;
        Some((selection, long))
    }

    /// Copies a selection only the host has whole: everything, when Select
    /// All chose it, or rows that copy mode jumped over. `None` when the
    /// selection is another one, else whether the host was asked.
    pub(super) fn copy_unseen(
        &mut self,
        join_wrapped: bool,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        // An older read would come after this copy.
        self.handoff.reading = None;
        let unseen = self.unseen_selected()?;
        let stamp = self.handoff.stamp.clone()?;
        let ends = unseen.span.as_ref().map(|span| span.ends.clone());
        let reading = Arc::new(Reading {
            ends,
            ..Reading::default()
        });
        if let Err(error) = self.ask_host(&stamp, unseen, join_wrapped, &reading) {
            self.terminal.live.status = error.to_string();
            return Some(false);
        }
        self.terminal.live.status = "Copying…".into();
        self.handoff.reading = Some(reading.clone());
        let until = Instant::now() + PATIENCE;
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let goes_on = weak.update(cx, |this, cx| {
                    this.poll_copy_all(&reading, &stamp, until, cx)
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
        Some(true)
    }

    fn unseen_selected(&self) -> Option<Unseen> {
        let selection = self.copyable_selection()?;
        let long = self.handoff.long.as_ref()?;
        let surface = self.terminal.live.surface.as_ref()?;
        long.shows(selection)
            .then(|| long.unseen(surface))
            .flatten()
    }

    fn ask_host(
        &mut self,
        stamp: &Stamp,
        Unseen { pane, rows, span }: Unseen,
        join_wrapped: bool,
        reading: &Arc<Reading>,
    ) -> crate::Result<()> {
        let surface = self.terminal.live.surface.as_ref();
        let rect = surface.and_then(|surface| Some(pane_of(surface, &pane)?.inner_rect));
        let lost = || crate::Error::Ssh("Copy refused: the terminal changed".into());
        let rect = rect.ok_or_else(lost)?;
        if let Some(core) = &self.terminal.core {
            return core.send(crate::core::Command::ReadAll(crate::core::read_all::Ask {
                pane,
                size: Size::new(rect.width, rect.height).map_err(|_| lost())?,
                rows,
                span,
                join_wrapped,
                reading: Arc::downgrade(reading),
            }));
        }
        let handle = self.terminal.link.handle.as_ref().ok_or_else(lost)?;
        if !Method::PaneSelectionRead.advertised_in(&self.terminal.live.methods) {
            return Err(crate::Error::Ssh(
                "Copy refused: this Herdr cannot read a whole terminal".into(),
            ));
        }
        // Held over the request, so its answer finds the ticket.
        let mut live = self.terminal.link.inbox.lock().map_err(|_| lost())?;
        let last = u32::try_from(rows.saturating_sub(1)).unwrap_or(u32::MAX);
        let (from, to) = span.map_or(((0, 0), (last, rect.width.saturating_sub(1))), |span| {
            (span.from, span.to)
        });
        let point = |(row, col)| TextPoint { row, col };
        let id = handle
            .read_selection(
                &stamp.destination.boot,
                &SelectionReadParams {
                    pane_id: pane,
                    anchor: point(from),
                    cursor: point(to),
                    content_revision: None,
                },
            )
            .map_err(|error| crate::Error::Ssh(error.to_string()))?;
        live.read_all = Some((id, Arc::downgrade(reading)));
        Ok(())
    }

    /// Writes the text once it is here. False when the wait is over.
    fn poll_copy_all(
        &mut self,
        reading: &Arc<Reading>,
        stamp: &Stamp,
        until: Instant,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_handoff();
        let current = self.handoff.reading.as_ref();
        if !current.is_some_and(|now| Arc::ptr_eq(now, reading)) {
            return false;
        }
        let outcome = if self.handoff.stamp.as_ref() == Some(stamp) {
            reading.take()
        } else {
            Some(Outcome::Failed)
        };
        let late = Instant::now() >= until;
        let Some(outcome) = outcome.or_else(|| late.then_some(Outcome::Failed)) else {
            return true;
        };
        self.handoff.reading = None;
        self.terminal.live.status = match outcome {
            Outcome::Text { text, newest } => {
                #[cfg(test)]
                {
                    self.handoff.clipboard_writes += 1;
                }
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                newest.map_or_else(
                    || "Selection copied".into(),
                    |rows| format!("Copied the newest {rows} rows"),
                )
            }
            Outcome::TooLong => "The selection is too long to copy".into(),
            Outcome::Failed => "Not copied: the terminal was not read".into(),
        };
        cx.notify();
        false
    }
}

#[cfg(test)]
#[path = "select_all_tests.rs"]
mod tests;
