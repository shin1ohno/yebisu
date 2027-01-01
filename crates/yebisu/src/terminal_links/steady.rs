//! Which changes of the screen a card outlives (`Design::steady_link`).
//!
//! The card opens the address it shows, which was read, proven and drawn
//! before the finger lifted; no later frame can change it. What the strict
//! comparison of `touch.rs` adds is that the address is still on the screen.
//! Here that is kept, and only that: the card stays while the pane it was
//! read in still shows this very link, in its row or, when the pane went on,
//! in another one. What other panes or other rows do is no reason to take it
//! away, and no answer of theirs reaches it.
//!
//! A card whose address is not proven by the frame itself stays strict: what
//! Herdr 1 answers names cells, which are read when the answer comes.
use super::{
    Link, Target, pane_hyperlink_at, pane_link_at,
    touch::{Card, CardContext, Proof},
};
use crate::app::Smoke;
use sheprd_client::protocol::PaneSurfaceFrame;

impl CardContext {
    /// Whether this is the same place of the same pane of the same terminal,
    /// drawn with the same geometry, whatever stands in it.
    fn same_pane(&self, now: &Self) -> bool {
        let pane = |context: &Self| {
            let pane = context.pane.as_ref();
            pane.map(|(id, rect, _)| (id.clone(), *rect))
        };
        let Self {
            board,
            host,
            core_mode,
            generation,
            destination,
            boot,
            popup,
            cell,
            point,
            geometry,
            // What changes with every line that any pane prints, and what the
            // rows say: `row_of` compares that.
            projection: _,
            surface: _,
            pane: _,
            link: _,
            hyperlink: _,
        } = self;
        *board == now.board
            && *host == now.host
            && *core_mode == now.core_mode
            && *generation == now.generation
            && *destination == now.destination
            && *boot == now.boot
            && *popup == now.popup
            && *cell == now.cell
            && *point == now.point
            && *geometry == now.geometry
            && pane(self) == pane(now)
    }
}

/// Whether `now` is `link` in another row: the same address in the same
/// columns, over as many rows.
fn same_link(link: &Link, now: &Link) -> bool {
    let below = |link: &Link| -> Vec<_> {
        let rows = link.continued.iter();
        rows.map(|(row, columns)| (row - link.row, columns.clone()))
            .collect()
    };
    link.target == now.target
        && link.columns == now.columns
        && !now.unproven
        && below(link) == below(now)
}

/// The row of its pane in which the link of `context` stands now: its own
/// one, or the nearest above or below. The pane scrolls up and down, so the
/// link keeps its columns.
fn row_of(context: &CardContext, surface: &PaneSurfaceFrame) -> Option<u16> {
    let link = context.link.as_ref()?;
    let (column, row) = context.cell;
    let rows = match &context.pane {
        Some((_, rect, _)) => rect.y..rect.y.saturating_add(rect.height),
        None => 0..surface.frame.height,
    };
    let shows = |row: &u16| {
        // The press may have been on a later row of a wrapped address.
        pane_link_at(surface, column, *row, context.core_mode)
            .is_some_and(|now| same_link(link, &now))
            && pane_hyperlink_at(surface, column, *row) == context.hyperlink
    };
    let mut rows: Vec<u16> = rows.collect();
    rows.sort_by_key(|at| at.abs_diff(row));
    rows.into_iter().find(shows)
}

impl Smoke {
    /// The row in which the pane of `card` still shows its link, when the card
    /// may outlive a change; `None` takes it away.
    pub(super) fn url_card_row(&self, card: &Card) -> Option<u16> {
        let read = card.context.link.as_ref()?;
        let proven = matches!((&card.proof, &read.target), (Proof::Proven(url), Target::Web(link))
            if url == link && !read.unproven);
        if !card.steady || !proven {
            return None;
        }
        let now = self.url_card_context(card.context.point())?;
        let (_, surface) = self.terminal.coherent_frame()?;
        let same = card.context.same_pane(&now);
        same.then(|| row_of(&card.context, &surface)).flatten()
    }
}
