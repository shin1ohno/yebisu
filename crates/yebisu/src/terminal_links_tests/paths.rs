//! Paths a program broke over two rows itself, which the emulator marks as
//! no wrap. They open nothing on an iPad; the refusal names the whole path.
use super::{tap::finger, *};
use crate::terminal_links::SOFT_WRAP;

const HEAD: &str = "/home/user/project/some/long/folder/na";

fn rows_of(link: &Link) -> Vec<(u16, std::ops::Range<u16>)> {
    link.rows().collect()
}

/// `head` ending at the right edge of row 1 and `tail` from row 2's start.
fn broken(head: &str, tail: &str) -> (PaneSurfaceFrame, u16) {
    let mut s = surface();
    let start = WIDTH - u16::try_from(head.len()).unwrap_or(0);
    write(&mut s, start, 1, head);
    write(&mut s, 0, 2, tail);
    (s, start)
}

#[test]
fn issue_1898_a_path_broken_by_its_program_is_read_whole_from_either_row() {
    let (s, start) = broken(HEAD, "me/image.png");
    for (column, row) in [(start + 2, 1), (WIDTH - 1, 1), (2, 2), (11, 2)] {
        let link =
            pane_link_at(&s, column, row, true).unwrap_or_else(|| panic!("({column}, {row})"));
        assert_eq!(link.target, Target::Refused(Refusal::Path));
        assert_eq!(rows_of(&link), vec![(1, start..WIDTH), (2, 0..12)]);
        assert!(!link.unproven);
    }
    // Without a slash on the lower row too, where that part alone is a word.
    let (s, start) = broken("/home/user/project/ima", "ge.png is new");
    let link = pane_link_at(&s, 1, 2, true).unwrap_or_else(|| panic!("lower row"));
    assert_eq!(rows_of(&link), vec![(1, start..WIDTH), (2, 0..6)]);
}

#[test]
fn issue_1898_lines_that_only_meet_at_the_edge_stay_apart() {
    // A web address never goes on without the emulator's mark.
    let (s, start) = broken("https://example.com/a/b", "c/d.png");
    let link = pane_link_at(&s, start + 2, 1, true).unwrap_or_else(|| panic!("address"));
    assert_eq!(link.target, Target::Web("https://example.com/a/b".into()));
    assert!(link.continued.is_empty() && !link.unproven);
    let link = pane_link_at(&s, 2, 2, true).unwrap_or_else(|| panic!("the next line's path"));
    assert_eq!(rows_of(&link), vec![(2, 0..7)]);
    // Neither does an ordinary word become the start of the next line's path.
    let (s, _) = broken("finished", "src/main.rs");
    let link = pane_link_at(&s, 2, 2, true).unwrap_or_else(|| panic!("path"));
    assert_eq!(rows_of(&link), vec![(2, 0..11)]);
    // A path that stops before the edge ends there.
    let mut s = surface();
    write(&mut s, 0, 1, "/etc/ssh/ssh_config");
    write(&mut s, 0, 2, "src/main.rs");
    let link = pane_link_at(&s, 2, 1, true).unwrap_or_else(|| panic!("path"));
    assert_eq!(rows_of(&link), vec![(1, 0..19)]);
}

/// The card a held finger opens names the whole path.
#[gpui::test]
fn issue_1898_the_card_names_the_whole_path(cx: &mut gpui::TestAppContext) {
    let (view, cx, _wire) = touch::connected(cx);
    let cell = view.update(cx, |this, cx| {
        this.terminal.core_mode = true;
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let width = usize::from(surface.frame.width);
        for cell in &mut surface.frame.cells {
            cell.modifier &= !SOFT_WRAP;
        }
        let mut put = |at: usize, text: &str| {
            for (index, c) in text.chars().enumerate() {
                let cell = &mut surface.frame.cells[at + index];
                (cell.symbol, cell.hyperlink, cell.skip) = (c.to_string(), None, false);
            }
        };
        put(5 * width - HEAD.len() - 1, &format!(" {HEAD}"));
        put(5 * width, "me/image.png ");
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
        cx.notify();
        let g = this.terminal.geometry;
        g.grid.origin + gpui::point(gpui::px(2.5 * g.cell_width), gpui::px(5.5 * g.cell_height))
    });
    cx.run_until_parked();
    touch::hold(cx, cell);
    touch::lift(cx, cell);
    let card = touch::card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(card.shown_target(), Some(&*format!("{HEAD}me/image.png")));
    assert_eq!(card.ready_target(), None);
    // The two rows are a guess at one path: Copy Path takes proven ones only.
    assert!(card.names_path() && card.copies().is_none());
    finger(cx, cell);
    assert_eq!(cx.opened_url(), None);
}
