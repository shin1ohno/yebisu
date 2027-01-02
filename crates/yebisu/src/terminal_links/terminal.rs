//! A Herdr 2 terminal's address in a pane's text, such as `t1q` in "sent to
//! t1q" (parity #15): Command + press, touch and hold or a secondary click
//! shows the link card, which names the terminal and offers Go to Terminal.
//!
//! The text is a program's, so it decides nothing: a word is an address only
//! while the connected host lists a live terminal with exactly that address,
//! and only a tap on the card moves the view. It sends the terminal nothing.
use super::{
    Link, Refusal, Target, link_cell, pane_area, pane_hyperlink_at, pane_line_at, pane_link_at,
    shown,
    touch::{CHANGED, Card, Proof, ReadFrom},
};
use crate::{
    app::Smoke,
    shell::herdr2_frame::{session::pane_identity, sidebar::CoreRow},
    terminal_view::TerminalView,
};
use gpui::{Context, Window};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::ops::Range;

pub(crate) const GO_LABEL: &str = "Go to Terminal";

/// Whether `c` can be part of a terminal's address or its machine's name.
fn belongs(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/')
}

/// Whether the terminal wrapped a word at the end of the row above into `row`.
fn goes_on_from_above(surface: &PaneSurfaceFrame, column: u16, row: u16) -> bool {
    let Some((columns, rows)) = pane_line_at(surface, column, row, true) else {
        return false;
    };
    let width = usize::from(surface.frame.width);
    let last = (usize::from(row) * width + usize::from(columns.end)).checked_sub(width + 1);
    let last = last.and_then(|at| surface.frame.cells.get(at));
    *rows.start() < row && last.is_some_and(|cell| shown(cell).chars().any(belongs))
}

/// The word at frame cell (`column`, `row`) that an address could be, and its
/// columns. One that touches the pane's right edge may go on in the next row,
/// and the end of a word that the row above began is a part of it: they are
/// none.
pub(super) fn word_at(
    surface: &PaneSurfaceFrame,
    column: u16,
    row: u16,
) -> Option<(String, Range<u16>)> {
    let (columns, rows) = pane_area(surface, column, row)?;
    if !rows.contains(&row) {
        return None;
    }
    let (cells, selected, _) = link_cell(&surface.frame, column, row, columns.start, columns.end)?;
    let letter = |index: usize| {
        let mut chars = shown(cells.get(index)?).chars();
        let first = chars.next().filter(|c| belongs(*c))?;
        chars.next().is_none().then_some(first)
    };
    letter(selected)?;
    let start = (0..=selected).rev().take_while(|&i| letter(i).is_some());
    let end = (selected..cells.len()).take_while(|&i| letter(i).is_some());
    let (start, end) = (start.last()?, end.last()? + 1);
    if end == cells.len() || start == 0 && goes_on_from_above(surface, column, row) {
        return None;
    }
    let word: String = (start..end).filter_map(letter).collect();
    // The full stop of a sentence.
    let address = word.trim_end_matches('.');
    let end = start + address.len();
    (selected < end).then(|| {
        // Cell indexes fit the row, whose width is a `u16`.
        let columns = columns.start + start as u16..columns.start + end as u16;
        (address.to_owned(), columns)
    })
}

impl TerminalView {
    /// The link at frame cell (`column`, `row`) of the shown frame: one the
    /// text or a hyperlink names, or the address of another live terminal of
    /// the connected host.
    pub(super) fn read_link(
        &self,
        surface: &PaneSurfaceFrame,
        column: u16,
        row: u16,
    ) -> Option<Link> {
        let link = pane_link_at(surface, column, row, self.core_mode);
        // `box/t7` reads as a path.
        let open = link
            .as_ref()
            .is_none_or(|link| link.target == Target::Refused(Refusal::Path));
        if !open || !self.core_mode || pane_hyperlink_at(surface, column, row) {
            return link;
        }
        self.terminal_word(surface, column, row).or(link)
    }

    fn terminal_word(&self, surface: &PaneSurfaceFrame, column: u16, row: u16) -> Option<Link> {
        let (address, columns) = word_at(surface, column, row)?;
        self.core.as_ref()?.terminals().title(&address)?;
        let here = surface.panes.iter().find(|pane| pane.pane_id == address);
        // The address of the pane it stands in goes nowhere.
        if here.is_some_and(|pane| crate::terminal::in_rect(pane.inner_rect, column, row)) {
            return None;
        }
        Some(Link {
            target: Target::Terminal(address),
            row,
            columns,
            continued: Vec::new(),
            unproven: false,
            guessed: false,
        })
    }

    /// The card's line for terminal `address`: its title, when it has one.
    pub(super) fn terminal_line(&self, address: &str) -> String {
        match self
            .core
            .as_ref()
            .and_then(|c| c.terminals().title(address))
        {
            Some(title) if !title.is_empty() => format!("{address} · {title}"),
            _ => address.to_owned(),
        }
    }
}

impl Card {
    /// The terminal Go to Terminal shows now: only once released.
    pub(crate) fn ready_terminal(&self) -> Option<&str> {
        match &self.proof {
            Proof::Terminal(address) if !self.held => Some(address),
            _ => None,
        }
    }
}

impl Smoke {
    /// Go to Terminal, for the card `token` named when it was drawn: the view
    /// moves to that terminal, as a tap on its AGENTS row moves it.
    pub(crate) fn url_card_go(&mut self, token: u64, window: &Window, cx: &mut Context<Self>) {
        if self.url_card_waits(window) {
            return;
        }
        let actions = &mut self.terminal.url_actions;
        let ready = actions
            .card
            .take_if(|card| card.token == token && card.ready_terminal().is_some());
        let Some(card) = ready else {
            actions.stale += 1;
            crate::qa_ax::count("url_card_stale");
            return;
        };
        // The context holds the link as read now: a terminal that ended
        // since the card was shown is no address any more.
        if !self.url_card_current(&card, Some(window)) {
            self.link_status(CHANGED.into());
            self.url_card_receipt("revoked");
        } else if let (Some(address), ReadFrom::Pane(context)) =
            (card.ready_terminal(), &card.context)
        {
            crate::qa_ax::count("url_card_go");
            // A row's tap, not a bare focus: that would make a tab for a
            // helper that has none and give it this iPad's size.
            let session = self.terminal.core.as_ref().map(|core| core.name());
            let row = CoreRow::Agent(pane_identity(session.unwrap_or_default(), address));
            let went =
                self.open_herdr2_row(&context.host, &context.boot, context.generation, row, cx);
            if let Err(error) = went {
                self.link_status(error.to_string());
            }
            self.url_card_receipt("went");
        }
        cx.notify();
    }
}
