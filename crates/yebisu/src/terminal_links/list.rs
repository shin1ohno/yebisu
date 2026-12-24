//! Every web link the shown frame has, for the Command Palette (parity #590):
//! a hardware keyboard reaches a link without a pointer or a finger.
use super::{Target, pane_link_at, preview::hidden_target};
use crate::terminal_view::TerminalView;
use sheprd_client::protocol::PaneSurfaceFrame;
use std::collections::HashSet;

/// The most links listed; a screen with more is no list to choose from.
const MAX_LINKS: usize = 100;

/// One web link on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScreenLink {
    /// The exact address that opens.
    pub(crate) url: String,
    /// What the pane draws for it, when that is not the address.
    pub(crate) label: Option<String>,
}

/// The web links of `surface`'s panes from its top row down, each address
/// once. One whose end nothing proves is left out, as it opens nothing.
fn screen_links(surface: &PaneSurfaceFrame, marked: bool) -> Vec<ScreenLink> {
    let frame = &surface.frame;
    let mut links: Vec<ScreenLink> = Vec::new();
    let mut read = HashSet::new();
    for row in 0..frame.height {
        for column in 0..frame.width {
            if links.len() == MAX_LINKS {
                return links;
            }
            let at = usize::from(row) * usize::from(frame.width) + usize::from(column);
            // Reading a link reads its rows, so only a cell that can start
            // one is asked: an explicit hyperlink's, or the h of http.
            let starts = frame
                .cells
                .get(at)
                .is_some_and(|cell| cell.hyperlink.is_some() || matches!(&*cell.symbol, "h" | "H"));
            if !starts || read.contains(&(column, row)) {
                continue;
            }
            let Some(link) = pane_link_at(surface, column, row, marked) else {
                continue;
            };
            for (row, columns) in link.rows() {
                read.extend(columns.map(|column| (column, row)));
            }
            if let Target::Web(url) = &link.target
                && !link.unproven
                && !links.iter().any(|listed| listed.url == *url)
            {
                links.push(ScreenLink {
                    url: url.clone(),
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
