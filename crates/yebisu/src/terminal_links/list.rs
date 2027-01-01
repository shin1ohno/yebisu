//! Every web link the shown frame has, for the Command Palette (parity #590):
//! a hardware keyboard reaches a link without a pointer or a finger.
use super::{
    Target, localhost::elsewhere, pane_link_at, preview::hidden_target, touch::pane_identity,
};
use crate::terminal_view::TerminalView;
use sheprd_client::protocol::{CellData, PaneSurfaceFrame};
use std::collections::HashSet;

/// The most links listed; a screen with more is no list to choose from.
const MAX_LINKS: usize = 100;

/// The most cells asked for a link, whatever a program fills the screen with.
pub(super) const MAX_READS: usize = 400;

/// Whether `cells`, up to the end of their row, start with `http` or as much
/// of it as fits there.
fn scheme_starts(cells: &[CellData]) -> bool {
    let mut letters = cells.iter().zip(["h", "t", "t", "p"]);
    !cells.is_empty() && letters.all(|(cell, want)| cell.symbol.eq_ignore_ascii_case(want))
}

/// One web link on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScreenLink {
    /// The exact address that opens.
    pub(crate) url: String,
    /// What the pane draws for it, when that is not the address.
    pub(crate) label: Option<String>,
    /// The machine it names, as for `open_web_link`.
    pub(crate) machine: Option<String>,
}

/// The web links of `surface`'s panes from its top row down, each address
/// once. One whose end nothing proves is left out, as it opens nothing.
pub(super) fn screen_links(surface: &PaneSurfaceFrame, marked: bool) -> Vec<ScreenLink> {
    let frame = &surface.frame;
    let mut links: Vec<ScreenLink> = Vec::new();
    let mut read = HashSet::new();
    let mut reads = 0;
    for row in 0..frame.height {
        for column in 0..frame.width {
            if links.len() == MAX_LINKS {
                return links;
            }
            let at = usize::from(row) * usize::from(frame.width) + usize::from(column);
            let row_end = (usize::from(row) + 1) * usize::from(frame.width);
            // Reading a link reads its rows, so only a cell that can start
            // one is asked, an explicit hyperlink's or the h of http, and
            // only so many of them.
            let starts = frame
                .cells
                .get(at)
                .is_some_and(|cell| cell.hyperlink.is_some())
                || scheme_starts(frame.cells.get(at..row_end).unwrap_or_default());
            if !starts || read.contains(&(column, row)) {
                continue;
            }
            reads += 1;
            if reads > MAX_READS {
                return links;
            }
            let Some(link) = pane_link_at(surface, column, row, marked) else {
                continue;
            };
            for (row, columns) in link.rows() {
                read.extend(columns.map(|column| (column, row)));
            }
            let Target::Web(url) = &link.target else {
                continue;
            };
            let pane = pane_identity(surface, (column, row));
            let machine = elsewhere(url, pane.as_ref().map(|(pane, ..)| pane.as_str()));
            if !link.unproven
                && !links
                    .iter()
                    .any(|listed| listed.url == *url && listed.machine == machine)
            {
                links.push(ScreenLink {
                    url: url.clone(),
                    machine,
                    label: hidden_target(surface, &link)
                        .map(|_| super::touch::drawn_text(surface, &link).trim().to_owned()),
                });
            }
        }
    }
    links
}

impl TerminalView {
    /// The web links on the screen now.
    pub(crate) fn screen_links(&self) -> Vec<ScreenLink> {
        self.coherent_frame()
            .map(|(_, surface)| screen_links(&surface, self.core_mode))
            .unwrap_or_default()
    }
}
