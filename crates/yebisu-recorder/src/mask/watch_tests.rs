//! Every row is taken before it is gone, once, with its neighbours.

use super::*;
use yebisu_recall::tap::Tap;

fn tap(cols: u16, rows: u16) -> Tap<Watch> {
    Tap::new(cols, rows, 0, Watch::default()).with_origins()
}

fn taken(tap: &mut Tap<Watch>) -> Vec<String> {
    tap.observer_mut()
        .ready()
        .into_iter()
        .map(|(page, _)| page.text)
        .collect()
}

fn settled(tap: &mut Tap<Watch>) -> Vec<String> {
    tap.show(|watch, grid, marks| watch.settle(Screen { grid, marks }, 0));
    taken(tap)
}

#[test]
fn a_row_is_taken_before_it_is_erased_or_drawn_over() {
    let mut tap = tap(20, 4);
    tap.feed(b"first\x1b[2K");
    assert_eq!(taken(&mut tap), ["first"]);
    tap.feed(b"\rsecond\rth");
    assert_eq!(taken(&mut tap), ["second"]);
    tap.feed(b"\x1b[2J\x1b[H");
    assert_eq!(taken(&mut tap), ["thcond"]);
    tap.feed(b"x\x1b[?1049hfull\x1b[?1049l");
    assert_eq!(taken(&mut tap), ["x", " full"]);
}

#[test]
fn what_does_not_change_is_taken_once() {
    let mut tap = tap(20, 4);
    tap.feed(b"one\r\ntwo words\r\nthree");
    assert_eq!(settled(&mut tap), ["onetwo wordsthree"]);
    assert_eq!(settled(&mut tap), Vec::<String>::new());
    tap.feed(b"!");
    assert_eq!(settled(&mut tap), ["two wordsthree!"]);
}

#[test]
fn rows_that_scroll_away_are_taken_in_order() {
    let mut tap = tap(20, 3);
    for line in 0..2_000 {
        tap.feed(format!("line {line} of many\r\n").as_bytes());
    }
    let mut pages = taken(&mut tap);
    pages.extend(settled(&mut tap));
    let all = pages.concat();
    let mut from = 0;
    for line in 0..2_000 {
        let found = all[from..].find(&format!("line {line} of many"));
        assert!(found.is_some_and(|at| at < 64), "line {line} at {found:?}");
        from += found.unwrap_or(0);
    }
}

#[test]
fn a_lost_row_takes_its_neighbours_along() {
    let mut tap = tap(30, 6);
    tap.feed(b"\x1b[2;4r\x1b[2;1Htoken abcdefgh1234\r\n");
    settled(&mut tap);
    // The first row was judged; the second one goes on from it.
    tap.feed(b"ijklmnop5678\r\n\r\n");
    assert_eq!(taken(&mut tap), ["token abcdefgh1234ijklmnop5678"]);
}

#[test]
fn the_cursor_is_found_in_the_text() {
    let mut tap = tap(10, 3);
    let place = |tap: &mut Tap<Watch>| {
        tap.show(|watch, grid, marks| {
            let screen = Screen { grid, marks };
            let rows = watch.waiting_rows(screen, 0)?;
            cursor_in(&watch.picture(rows.clone(), screen), &rows, grid)
        })
    };
    tap.feed("a\r\n日本x".as_bytes());
    assert_eq!(place(&mut tap), Some("a日本x".len()));
    tap.feed(b"\x1b[3D");
    assert_eq!(place(&mut tap), Some("a日".len()));
    // Between the halves of a character it is nowhere.
    tap.feed(b"\x1b[1D");
    assert_eq!(place(&mut tap), None);
    tap.feed(b"\r0123456789");
    assert_eq!(place(&mut tap), Some(11));
}
