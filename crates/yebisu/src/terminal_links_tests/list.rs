//! The list of links on the screen (parity #590) reads a bounded number of
//! cells, whatever a program fills the screen with.
use super::*;
use crate::terminal_links::list::{MAX_READS, screen_links};

/// `starts` words that begin like a link and are none, then one link.
fn screen(starts: usize) -> PaneSurfaceFrame {
    let mut s = surface();
    let columns = usize::from(WIDTH) / 5;
    let rows = u16::try_from(starts.div_ceil(columns) + 2).unwrap_or(u16::MAX);
    s.frame.height = rows;
    s.frame.cells = vec![blank(); usize::from(WIDTH) * usize::from(rows)];
    s.panes[0].rect.height = rows;
    s.panes[0].inner_rect.height = rows;
    for index in 0..starts {
        let column = u16::try_from(index % columns * 5).unwrap_or(0);
        let row = u16::try_from(index / columns).unwrap_or(0);
        write(&mut s, column, row, "http");
    }
    write(&mut s, 0, rows - 1, "http://a.b");
    s
}

#[test]
fn issue_590_a_screen_of_near_links_is_read_so_far_only() {
    let urls = |starts| {
        let links = screen_links(&screen(starts), true).into_iter();
        links.map(|link| link.url).collect::<Vec<_>>()
    };
    assert_eq!(urls(MAX_READS - 1), ["http://a.b"], "the last cell read");
    assert_eq!(urls(MAX_READS), [""; 0], "one more");
}
