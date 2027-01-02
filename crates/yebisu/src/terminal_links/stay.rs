//! A card lives as long as its link: other rows of a busy pane may change,
//! and output may move the link, while the card is read. It names an address,
//! so what counts is that the pane still shows a link of the same address
//! drawn as the same text. Nothing else of the context may differ.
//!
//! A second Command press on that link is the card's own button: a tap opened
//! such a link at once before there was a card.
use super::{
    Link, Refusal,
    list::MAX_READS,
    shown,
    touch::{Card, CardContext, Proof, ReadFrom, drawn_text, explicit_destination, pane_identity},
};
use crate::app::Smoke;
use gpui::{Context, MouseDownEvent, Window};
use sheprd_client::protocol::PaneSurfaceFrame;

/// How many characters must match before a link is read: a pane is full of
/// cells that start with the first one.
const FIRST: usize = 8;

/// Whether `now` and `then` are the same link, wherever it is drawn. One whose
/// end is not proven is only what its place makes of it, so never.
fn same(now: &Link, then: &Link) -> bool {
    !now.unproven && !then.unproven && now.guessed == then.guessed && now.target == then.target
}

impl Smoke {
    /// The context of a card as the newest frame has it, `None` when its link
    /// is no longer there or anything but the pane's content changed.
    pub(super) fn link_context_now(&self, then: &CardContext) -> Option<CardContext> {
        let now = self.url_card_context(then.point())?;
        if now == *then {
            return Some(now);
        }
        let (_, surface) = self.terminal.coherent_frame()?;
        let pane = pane_identity(&surface, then.cell);
        let place = |pane: &Option<(String, _, u64)>| {
            pane.as_ref().map(|(id, rect, _)| (id.clone(), *rect))
        };
        if place(&pane) != place(&then.pane)
            || now.board != then.board
            || now.host != then.host
            || now.core_mode != then.core_mode
            || now.generation != then.generation
            || now.destination != then.destination
            || now.boot != then.boot
            || now.popup != then.popup
            || now.geometry != then.geometry
        {
            return None;
        }
        let link = then.link.as_ref()?;
        let (cell, link) = self.link_again(&surface, then, link)?;
        Some(CardContext {
            projection: now.projection,
            surface: now.surface,
            pane,
            cell,
            link: Some(link),
            ..then.clone()
        })
    }

    /// Whether only a frame is missing to compare `card` with: a list of panes
    /// came before the frame that goes with it. Its buttons do nothing then.
    pub(super) fn card_awaits_frame(&self, card: &Card, window: &Window) -> bool {
        let ReadFrom::Pane(context) = &card.context else {
            return false;
        };
        self.terminal.coherent_frame().is_none()
            && self.url_card_blocker(Some(window)).is_none()
            && self.terminal.link.generation == context.generation
            // No frame of another daemon will have the card's link.
            && crate::board::snapshot(&self.terminal.live)
                .is_some_and(|shown| shown.boot_id == context.boot)
            && self
                .terminal
                .live
                .surface
                .as_ref()
                .is_none_or(|surface| surface.boot_id == context.boot)
            && self.board.selection == context.board
            && self.terminal.reconnect.target == context.host
    }

    /// Whether a button of the card has to wait for that frame. The card stays
    /// for the next tap.
    pub(super) fn url_card_waits(&self, window: &Window) -> bool {
        let card = self.terminal.url_actions.card.as_ref();
        card.is_some_and(|card| self.card_awaits_frame(card, window))
    }

    /// Where the pane of `then` shows `link` now: at its cell, or else at the
    /// first cell that starts the same text.
    fn link_again(
        &self,
        surface: &PaneSurfaceFrame,
        then: &CardContext,
        link: &Link,
    ) -> Option<((u16, u16), Link)> {
        let reads = |cell: (u16, u16)| {
            self.terminal
                .read_link(surface, cell.0, cell.1)
                .filter(|now| same(now, link) && drawn_text(surface, now) == then.drawn)
                .filter(|_| explicit_destination(surface, cell) == then.literal)
        };
        if let Some(now) = reads(then.cell) {
            return Some((then.cell, now));
        }
        let (columns, rows) = super::pane_area(surface, then.cell.0, then.cell.1)?;
        let first: Vec<char> = then.drawn.chars().take(FIRST).collect();
        let width = usize::from(surface.frame.width);
        let starts = rows.flat_map(|row| columns.clone().map(move |column| (column, row)));
        starts
            .filter(|(column, row)| {
                let at = usize::from(*row) * width + usize::from(*column);
                // Up to the end of the row: the text may go on in the next.
                let end = at - usize::from(*column) + usize::from(columns.end);
                let Some(cells) = surface.frame.cells.get(at..end) else {
                    return false;
                };
                let cells = &cells[..cells.len().min(2 * FIRST)];
                let starts = cells.first().is_some_and(|cell| {
                    cell.hyperlink.is_some() == then.hyperlink
                        && shown(cell).chars().next() == first.first().copied()
                });
                starts && {
                    let text = cells.iter().zip(super::continuations(cells));
                    let text = text.filter(|(_, continuing)| !continuing);
                    let text = text.flat_map(|(cell, _)| shown(cell).chars());
                    first
                        .iter()
                        .copied()
                        .zip(text)
                        .all(|(then, now)| then == now)
                }
            })
            .take(MAX_READS)
            .find_map(|cell| Some((cell, reads(cell)?)))
    }

    /// Takes a press with Command on the link the card names: its main action,
    /// as the card's button does it. An address with a user name or password
    /// stays refused to this press. Returns whether it took the press.
    pub(crate) fn url_card_press_again(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.command_held(event.modifiers.platform, window) {
            return false;
        }
        let Some(card) = self.terminal.url_actions.card.clone() else {
            return false;
        };
        let (ReadFrom::Pane(context), false) = (&card.context, card.held) else {
            return false;
        };
        if self.card_awaits_frame(&card, window) {
            self.terminal.url_actions.swallow_up = true;
            return true;
        }
        let Some(pressed) = self.url_card_context(event.position) else {
            return false;
        };
        let pane = |context: &CardContext| context.pane.as_ref().map(|(id, ..)| id.clone());
        let links = pressed.link.as_ref().zip(context.link.as_ref());
        if pane(&pressed) != pane(context)
            || pressed.drawn != context.drawn
            || pressed.literal != context.literal
            // Cut off at the same place, two addresses may end differently.
            || (links.is_some_and(|(now, then)| now.unproven || then.unproven)
                && pressed.cell.1 != context.cell.1)
            || !links.is_some_and(|(now, then)| now.target == then.target)
        {
            return false;
        }
        self.terminal.url_actions.swallow_up = true;
        // The end of a double tap: nobody has read the card that its first tap
        // showed.
        if event.click_count > 1 {
            return true;
        }
        match &card.proof {
            Proof::Proven(_) => self.url_card_open(card.token, window, cx),
            Proof::Terminal(_) => self.url_card_go(card.token, window, cx),
            Proof::Refused(Refusal::Path) if card.ready_file() => {
                self.url_card_file(card.token, window, cx)
            }
            // The card stays and says why.
            Proof::Refused(_) | Proof::Resolving => cx.notify(),
        }
        true
    }
}
