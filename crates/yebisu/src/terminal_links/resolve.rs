//! Asking Herdr where an address at a row edge ends. The surface carries no
//! soft-wrap flag, so a candidate read across rows, or one that runs into
//! the right edge, is not opened as read (`Link::unproven`). A Herdr 1 daemon
//! that advertises `pane.link.resolve` answers from its own terminal, which
//! knows its soft wraps, with the cells the address covers; only that
//! answer, read from the shown frame, opens, and a joined address is shown
//! whole in the status line as it opens. Herdr 2 has no such request: its
//! frames carry the emulator's soft-wrap marks instead (`super::wrap`), so
//! there only a candidate the marks cannot settle reaches here, and it opens
//! nothing and says why.
//!
//! A request has a purpose (plan 3, "explicit purpose"). A Command press
//! (`CommandOpen`) opens the validated answer at once, as before. A touch
//! card (`CardPreview`) only learns the destination: its answer fills the
//! card it names, if that card is still the one shown and unchanged, and
//! never opens anything (`touch.rs`). Request IDs and card tokens are
//! separate, and a late answer for a card that is gone is dropped.
use super::{Refusal, plain};
use crate::{app::Smoke, live::Live, terminal::in_rect};
use gpui::Context;
use serde_json::{Value, json};
use sheprd_client::{Method, protocol::PaneSurfaceFrame};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a press waits for Herdr's answer before giving up.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The most cells an answer may name, the bound a press reads anyway.
const MAX_REGIONS: usize = super::wrap::MAX_WRAPPED_ROWS as usize;

/// The one resolution in flight on a connection and its answer, kept in the
/// connection's mailbox so the reader thread can file the answer.
#[derive(Clone, Default)]
pub(crate) struct Mailbox {
    ticket: Option<Ticket>,
    answer: Option<Value>,
}

/// Why a resolution was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// A Command press: the answer opens.
    CommandOpen,
    /// The touch card with this token: the answer only fills it.
    CardPreview(u64),
}

/// A validated answer: the whole address and whether it spans rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub(crate) url: String,
    pub(crate) joined: bool,
}

impl Mailbox {
    /// The purpose of the resolution in flight, if any.
    pub(crate) fn purpose(&self) -> Option<Purpose> {
        self.ticket.as_ref().map(|ticket| ticket.purpose)
    }
}

/// A press that found the connection's mailbox held by its reader, asked
/// again at each poll.
#[derive(Debug)]
pub(crate) struct Ask {
    surface: Arc<PaneSurfaceFrame>,
    cell: (u16, u16),
    pub(super) purpose: Purpose,
    pressed: Instant,
}

#[derive(Clone)]
struct Ticket {
    request: String,
    purpose: Purpose,
    boot: String,
    /// The frame cell of the pane's first row and column.
    origin: (u16, u16),
    /// The pane-relative cell pressed.
    cell: (u16, u16),
    sent: Instant,
}

/// Files Herdr's answer to the resolution in flight; any other is ignored.
pub(crate) fn receive(live: &mut Live, id: &str, response: &Value) {
    let mailbox = &mut live.link_resolve;
    if mailbox
        .ticket
        .as_ref()
        .is_some_and(|ticket| ticket.request == id)
        && mailbox.answer.is_none()
    {
        mailbox.answer = Some(response.clone());
    }
}

/// Files a request the connection did not send as a failed answer.
pub(crate) fn reject(live: &mut Live, id: Option<&str>) {
    if let Some(id) = id {
        receive(live, id, &json!({"error": "not sent"}));
    }
}

/// The cells Herdr says the address covers, pane-relative, as (row, first
/// column, last column); `None` for an error or a malformed answer.
fn regions(answer: &Value) -> Option<Vec<(u16, u16, u16)>> {
    if answer.get("error").is_some() {
        return None;
    }
    let list = answer.pointer("/result/regions")?.as_array()?;
    if list.len() > MAX_REGIONS {
        return None;
    }
    list.iter()
        .map(|region| {
            let number = |key: &str| u16::try_from(region.get(key)?.as_u64()?).ok();
            let (row, start, end) = (number("row")?, number("start_col")?, number("end_col")?);
            (start <= end).then_some((row, start, end))
        })
        .collect()
}

/// The text the shown frame draws in `regions` of the pane at `origin`,
/// each region trimmed of the blank a wrapped wide glyph leaves.
fn region_text(
    surface: &PaneSurfaceFrame,
    origin: (u16, u16),
    regions: &[(u16, u16, u16)],
) -> Option<String> {
    let frame = &surface.frame;
    let width = usize::from(frame.width);
    let mut text = String::new();
    for &(row, start, end) in regions {
        let row = usize::from(origin.1.checked_add(row)?);
        let (start, end) = (
            usize::from(origin.0.checked_add(start)?),
            usize::from(origin.0.checked_add(end)?),
        );
        if row >= usize::from(frame.height) || end >= width {
            return None;
        }
        let cells = frame.cells.get(row * width + start..=row * width + end)?;
        let continuing = super::continuations(cells);
        let part: String = cells
            .iter()
            .zip(continuing)
            .filter(|(_, continuing)| !continuing)
            .map(|(cell, _)| super::shown(cell))
            .collect();
        text.push_str(part.trim_end());
    }
    Some(text)
}

impl Smoke {
    /// Asks Herdr where the address at frame cell (`column`, `row`) ends.
    /// Returns false when this connection cannot ask: Herdr 2, whose frames
    /// prove their wraps with soft-wrap marks instead, or a daemon that does
    /// not advertise the request. A mailbox its reader holds now says neither,
    /// so the next poll asks.
    pub(super) fn resolve_link(
        &mut self,
        surface: &Arc<PaneSurfaceFrame>,
        (column, row): (u16, u16),
        purpose: Purpose,
    ) -> bool {
        self.terminal.url_actions.ask = None;
        if self.terminal.core_mode {
            return false;
        }
        let Some(handle) = &self.terminal.link.handle else {
            return false;
        };
        let Ok(mut live) = self.terminal.link.inbox.try_lock() else {
            self.terminal.url_actions.ask = Some(Ask {
                surface: surface.clone(),
                cell: (column, row),
                purpose,
                pressed: Instant::now(),
            });
            return true;
        };
        if !Method::PaneLinkResolve.advertised_in(&live.methods) {
            return false;
        }
        // The pane under the cell; a surface without panes is the focused
        // pane over the whole frame.
        let pane = surface
            .panes
            .iter()
            .find(|pane| in_rect(pane.inner_rect, column, row));
        let (pane_id, origin, revision) = match pane {
            Some(pane) => (
                pane.pane_id.clone(),
                (pane.inner_rect.x, pane.inner_rect.y),
                Some(pane.content_revision),
            ),
            None => {
                let Some(id) = live
                    .snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.focused_pane_id.clone())
                else {
                    return false;
                };
                (id, (0, 0), None)
            }
        };
        let cell = (column - origin.0, row - origin.1);
        let mut params = json!({"pane_id": pane_id, "viewport_row": cell.1, "col": cell.0});
        if let Some(revision) = revision {
            params["content_revision"] = json!(revision);
        }
        let Ok(request) = handle.request(&surface.boot_id, Method::PaneLinkResolve, params) else {
            return false;
        };
        live.link_resolve = Mailbox {
            ticket: Some(Ticket {
                request,
                purpose,
                boot: surface.boot_id.clone(),
                origin,
                cell,
                sent: Instant::now(),
            }),
            answer: None,
        };
        true
    }

    /// Asks for a press that could not ask yet, on the screen it read.
    fn retry_link_resolve(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.terminal.url_actions.ask.take() else {
            return;
        };
        let current = self.terminal.coherent_frame().is_some_and(|(_, now)| {
            now.boot_id == ask.surface.boot_id
                && now.surface_revision == ask.surface.surface_revision
                && now.projection_revision == ask.surface.projection_revision
        });
        let refusal = if !current {
            Refusal::Changed
        } else if ask.pressed.elapsed() >= TIMEOUT {
            Refusal::Unanswered
        } else if self.resolve_link(&ask.surface, ask.cell, ask.purpose) {
            if let Some(again) = &mut self.terminal.url_actions.ask {
                again.pressed = ask.pressed;
            }
            return;
        } else {
            Refusal::Unproven
        };
        match ask.purpose {
            Purpose::CommandOpen => self.refuse_link(&refusal),
            Purpose::CardPreview(token) => self.url_card_resolved(token, Err(refusal)),
        }
        cx.notify();
    }

    /// Opens what Herdr's answer names, once it arrived; called every poll.
    pub(crate) fn poll_link_resolve(&mut self, cx: &mut Context<Self>) {
        self.retry_link_resolve(cx);
        let (ticket, answer) = {
            let Ok(mut live) = self.terminal.link.inbox.try_lock() else {
                return;
            };
            let mailbox = &mut live.link_resolve;
            let Some(ticket) = mailbox.ticket.clone() else {
                return;
            };
            let answer = mailbox.answer.take();
            if answer.is_none() && ticket.sent.elapsed() < TIMEOUT {
                return;
            }
            *mailbox = Mailbox::default();
            (ticket, answer)
        };
        let resolved = self.resolved(&ticket, answer.as_ref());
        match (ticket.purpose, resolved) {
            (Purpose::CommandOpen, Ok(resolved)) => {
                // A wrapped address is shown whole: no row of the screen
                // shows it so.
                let joined = resolved.joined.then_some(resolved.url.as_str());
                // Only Herdr 1 is asked, whose terminals are the host's own.
                self.open_web_link(&resolved.url, joined, None, cx);
            }
            (Purpose::CommandOpen, Err(reason)) => self.refuse_link(&reason),
            (Purpose::CardPreview(token), resolved) => self.url_card_resolved(token, resolved),
        }
        cx.notify();
    }

    /// Validates Herdr's answer against the shown frame, without effects.
    fn resolved(&self, ticket: &Ticket, answer: Option<&Value>) -> Result<Resolved, Refusal> {
        let answer = answer.ok_or(Refusal::Unanswered)?;
        let regions = regions(answer).ok_or(Refusal::Unanswered)?;
        let (_, surface) = self.terminal.coherent_frame().ok_or(Refusal::Changed)?;
        if surface.boot_id != ticket.boot {
            return Err(Refusal::Changed);
        }
        let pressed = regions.iter().any(|&(row, start, end)| {
            row == ticket.cell.1 && (start..=end).contains(&ticket.cell.0)
        });
        if !pressed {
            return Err(Refusal::NoAddress);
        }
        let text = region_text(&surface, ticket.origin, &regions).ok_or(Refusal::Changed)?;
        // Herdr reads on into Chinese or Japanese text; the address ends
        // before it, as it does where no row edge is met.
        let address = text.get(..plain::address_end(&text));
        let url = address.and_then(plain::web).ok_or(Refusal::NoAddress)?;
        let url = match plain::target(url) {
            super::Target::Web(url) => url,
            super::Target::Refused(refusal) => return Err(refusal),
            super::Target::Terminal(_) => return Err(Refusal::NoAddress),
        };
        Ok(Resolved {
            url,
            joined: regions.len() > 1,
        })
    }
}
