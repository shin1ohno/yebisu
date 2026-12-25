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

/// The emulator's mark at the end of `row`.
fn wrap(s: &mut PaneSurfaceFrame, row: u16) {
    let index = usize::from(row + 1) * usize::from(WIDTH) - 1;
    s.frame.cells[index].modifier |= SOFT_WRAP;
}

fn colour(s: &mut PaneSurfaceFrame, row: u16, columns: std::ops::Range<u16>) {
    for column in columns {
        s.frame.cells[usize::from(row) * usize::from(WIDTH) + usize::from(column)].fg = 7;
    }
}

/// The path of row 1, which fills the row, is read alone and is no guess.
fn ends_at_the_edge(s: &PaneSurfaceFrame, start: u16, why: &str) {
    let link = pane_link_at(s, start + 2, 1, true).unwrap_or_else(|| panic!("{why}"));
    assert_eq!(link.target, Target::Refused(Refusal::Path), "{why}");
    assert_eq!(rows_of(&link), vec![(1, start..WIDTH)], "{why}");
    assert!(!link.guessed && !link.unproven, "{why}");
}

/// The emulator wrapped it, so it is one path for certain.
#[test]
fn issue_1898_a_path_the_emulator_wrapped_is_no_guess() {
    let (mut s, start) = broken(HEAD, "me/image.png");
    wrap(&mut s, 1);
    for (column, row) in [(start + 2, 1), (2, 2)] {
        let link = pane_link_at(&s, column, row, true).unwrap_or_else(|| panic!("no path"));
        assert_eq!(rows_of(&link), vec![(1, start..WIDTH), (2, 0..12)]);
        assert!(!link.guessed && !link.unproven);
    }
}

/// A program that breaks its own lines writes none that is too long: where
/// the emulator had to wrap the line of the path or the next one, the path
/// ends at the edge.
#[test]
fn issue_1898_beside_a_line_the_emulator_wrapped_a_path_ends_at_the_edge() {
    let long = "words of the next line, which is too long for one row";
    let (upper, rest) = long.split_at(usize::from(WIDTH));
    let (mut s, start) = broken(HEAD, upper);
    write(&mut s, 0, 3, rest);
    assert!(
        pane_link_at(&s, start + 2, 1, true).is_some_and(|link| link.guessed),
        "without a mark nothing tells"
    );
    wrap(&mut s, 2);
    ends_at_the_edge(&s, start, "the next line is wrapped");

    // The path itself comes from the row above.
    let mut s = surface();
    let head = format!("cat {HEAD}");
    write(&mut s, 0, 0, "$");
    let start = WIDTH - 20;
    write(&mut s, start, 1, &head[..20]);
    wrap(&mut s, 1);
    let tail = "x".repeat(usize::from(WIDTH) - 4);
    write(&mut s, 0, 2, &format!("{tail}.txt"));
    write(&mut s, 0, 3, "user@host");
    for (column, row) in [(WIDTH - 2, 1), (3, 2)] {
        let link = pane_link_at(&s, column, row, true).unwrap_or_else(|| panic!("no path"));
        assert_eq!(rows_of(&link), vec![(1, start + 4..WIDTH), (2, 0..WIDTH)]);
        assert!(!link.guessed && !link.unproven);
    }
    assert_eq!(pane_link_at(&s, 2, 3, true), None, "the prompt is no path");
}

/// A program draws one path in one look, so another colour starts another
/// word: a coloured prompt after `pwd`.
#[test]
fn issue_1898_text_in_another_look_does_not_go_on_with_a_path() {
    let (mut s, start) = broken(HEAD, "user@host:~$ ls");
    colour(&mut s, 2, 0..9);
    ends_at_the_edge(&s, start, "a coloured prompt");
    let (mut s, start) = broken(HEAD, "me/image.png");
    colour(&mut s, 1, start..WIDTH);
    ends_at_the_edge(&s, start, "a coloured path");
    colour(&mut s, 2, 0..12);
    let link = pane_link_at(&s, start + 2, 1, true).unwrap_or_else(|| panic!("no path"));
    assert_eq!(rows_of(&link), vec![(1, start..WIDTH), (2, 0..12)]);
    assert!(link.guessed, "the same look on both rows");
}

/// A path broken twice ends where the look changes, and stays a guess.
#[test]
fn issue_1898_only_the_rows_that_can_go_on_are_joined() {
    let mut s = surface();
    let middle = "m".repeat(usize::from(WIDTH));
    write(&mut s, WIDTH - 10, 1, "/home/user");
    write(&mut s, 0, 2, &middle);
    write(&mut s, 0, 3, "user@host");
    colour(&mut s, 3, 0..9);
    for (column, row) in [(WIDTH - 2, 1), (3, 2)] {
        let link = pane_link_at(&s, column, row, true).unwrap_or_else(|| panic!("no path"));
        assert_eq!(rows_of(&link), vec![(1, WIDTH - 10..WIDTH), (2, 0..WIDTH)]);
        assert!(link.guessed);
    }
}

/// `HEAD` at the end of row 4 and `lower` in colour `fg` from the start of
/// row 5, in a Herdr 2 terminal; returns a point on `HEAD`.
fn draw_above(this: &mut crate::app::Smoke, lower: &str, fg: u32) -> gpui::Point<gpui::Pixels> {
    this.terminal.core_mode = true;
    let Some(shown) = this.terminal.live.surface.as_ref() else {
        panic!("surface");
    };
    let mut surface = (**shown).clone();
    let width = usize::from(surface.frame.width);
    for cell in &mut surface.frame.cells {
        cell.modifier &= !SOFT_WRAP;
    }
    let mut put = |at: usize, text: &str, fg: u32| {
        for (index, c) in text.chars().enumerate() {
            let cell = &mut surface.frame.cells[at + index];
            (cell.symbol, cell.hyperlink, cell.skip) = (c.to_string(), None, false);
            (cell.fg, cell.bg, cell.modifier) = (fg, 0, 0);
        }
    };
    put(5 * width - HEAD.len() - 1, &format!(" {HEAD}"), 0);
    put(5 * width, lower, fg);
    this.terminal.live.surface = Some(std::sync::Arc::new(surface));
    let g = this.terminal.geometry;
    let column = width as f32 - 3.5;
    g.grid.origin
        + gpui::point(
            gpui::px(column * g.cell_width),
            gpui::px(4.5 * g.cell_height),
        )
}

/// Copy Path takes a path that ends at the edge, and still no guess.
#[gpui::test]
fn issue_1898_a_path_that_ends_at_the_edge_can_be_copied(cx: &mut gpui::TestAppContext) {
    use crate::terminal_links::copy::Copies;
    let (view, cx, _wire) = touch::connected(cx);
    for (fg, shown, copied) in [
        (7, HEAD.to_owned(), Some(Copies::Path(HEAD))),
        (0, format!("{HEAD}me/image.png"), None),
    ] {
        let at = view.update(cx, |this, cx| {
            cx.notify();
            draw_above(this, "me/image.png ", fg)
        });
        cx.run_until_parked();
        touch::hold(cx, at);
        touch::lift(cx, at);
        let card = touch::card(&view, cx).unwrap_or_else(|| panic!("no card"));
        assert!(card.names_path());
        assert_eq!(card.shown_target(), Some(&*shown));
        assert_eq!(card.copies(), copied);
    }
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
