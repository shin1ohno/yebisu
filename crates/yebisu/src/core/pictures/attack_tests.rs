//! Output made to hurt: every byte is a program's, or a file's someone prints.
use super::{
    MAX_ANCHORS, MAX_ITEMS,
    board::tests::Screen,
    marks,
    same_tests::{Dice, output},
};
use std::time::{Duration, Instant};

const DOT: &str = "f=24,s=1,v=1;AAAA";

/// The text after an attack is read, and the terminal still takes a picture.
fn lives(screen: &mut Screen, what: &str) {
    screen.feed("\x18\x1bcSTILL HERE\r\n");
    screen.settle();
    screen.answers();
    screen.feed("\x1b_Ga=T,c=2,r=1,i=4242,f=24,s=1,v=1;AAAJ\x1b\\");
    screen.settle();
    assert_eq!(screen.seen(), [(0., 1., 2., 1., 9)], "{what}");
    assert!(screen.text().starts_with("STILL HERE "), "{what}");
    assert_eq!(screen.answers(), ["\x1b_Gi=4242;OK\x1b\\"], "{what}");
}

/// The longest symbol of a cell: marks may not pile up in one.
fn longest(screen: &Screen) -> usize {
    let frame = screen.emulator.frame();
    let longest = frame.cells.iter().map(|cell| cell.symbol.len()).max();
    longest.unwrap_or_default()
}

#[test]
fn f39_numbers_at_every_limit_are_refused_or_drawn_and_never_panic() {
    let numbers = [
        "0",
        "1",
        "-1",
        "2000",
        "2001",
        "10000",
        "65535",
        "65536",
        "2147483647",
        "2147483648",
        "4294967295",
        "4294967296",
        "-2147483648",
        "99999999999999999999",
        "",
        "1e9",
        "+1",
        " 1",
    ];
    for key in "svcrxywhXYzipIqmCUPS".chars() {
        let mut screen = Screen::new(20, 6);
        for action in ["T", "t", "q", "p", "d", "f"] {
            for number in numbers {
                screen.feed(&format!("\x1b_Ga=T,i=3,{DOT}\x1b\\"));
                screen.feed(&format!("\x1b_Ga={action},i=3,{key}={number},{DOT}\x1b\\"));
                screen.feed(&format!(
                    "\x1b_Ga={action},i=3,c=1,r=1,{key}={number};\x1b\\"
                ));
                screen.seen();
            }
        }
        lives(&mut screen, &format!("key {key}"));
    }
}

#[test]
fn f39_random_commands_between_random_output_never_panic() {
    let keys = b"atfosviIpdxywhXYcrCUPzqm";
    let values = [
        "0",
        "1",
        "2",
        "3",
        "7",
        "24",
        "32",
        "100",
        "900",
        "T",
        "t",
        "p",
        "q",
        "d",
        "f",
        "z",
        "A",
        "c",
        "x",
        "r",
        "-5",
        "4294967295",
    ];
    for seed in 0..60 {
        let mut dice = Dice::new(seed);
        let mut screen = Screen::new(20, 6);
        let mut mixed = Vec::new();
        for piece in output(seed, 300, true).chunks(9) {
            mixed.extend_from_slice(piece);
            let command: Vec<String> = (0..dice.roll(8))
                .map(|_| {
                    let key = char::from(keys[dice.roll(keys.len())]);
                    format!("{key}={}", values[dice.roll(values.len())])
                })
                .collect();
            let data = ["", "AAAA", "A", "%", "eJxjYGBgAAAABAAB"][dice.roll(5)];
            let end = ["\x1b\\", "\x1b\\", "\x1b\\", "", "\x18"][dice.roll(5)];
            let start = ["a=T,s=1,v=1,f=24,", "a=T,U=1,i=1,s=1,v=1,f=24,", ""][dice.roll(3)];
            mixed.extend_from_slice(
                format!("\x1b_G{start}{};{data}{end}", command.join(",")).as_bytes(),
            );
        }
        for piece in mixed.chunks(1 + dice.roll(200)) {
            screen.feed_bytes(piece);
            screen.board.poll();
            assert!(screen.seen().len() <= MAX_ITEMS);
            if dice.roll(20) == 0 {
                screen.resize(2 + dice.roll(60) as u16, 1 + dice.roll(20) as u16);
            }
        }
        for answer in screen.answers() {
            assert_answer(&answer);
        }
        screen.resize(20, 6);
        lives(&mut screen, &format!("seed {seed}"));
    }
}

/// An answer is numbers and fixed text: nothing a shell runs or a program
/// can have chosen, and no line break.
fn assert_answer(answer: &str) {
    let body = answer
        .strip_prefix("\x1b_G")
        .and_then(|rest| rest.strip_suffix("\x1b\\"))
        .unwrap_or_else(|| panic!("{answer:?}"));
    let (ids, text) = body.split_once(';').unwrap_or_else(|| panic!("{answer:?}"));
    for id in ids.split(',') {
        let (key, number) = id.split_once('=').unwrap_or_else(|| panic!("{answer:?}"));
        assert!(["i", "I", "p"].contains(&key), "{answer:?}");
        assert!(number.parse::<u32>().is_ok(), "{answer:?}");
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == ' ' || c == ':';
    assert!(text.chars().all(plain), "{answer:?}");
}

#[test]
fn f39_a_picture_cut_at_every_byte_shows_no_text_and_swallows_none() {
    let picture = format!("\x1b_Ga=T,i=1,{DOT}\x1b\\");
    for cut in 3..picture.len() {
        for after in ["\x1b[31m", "\x18", "\x1b\\", "\x1b]0;t\x07", "\x1bc"] {
            let mut screen = Screen::new(20, 4);
            screen.feed(&format!("{}{after}text", &picture[..cut]));
            // Only a whole picture moves the cursor on.
            let whole = picture[..cut].ends_with("AAAA") && after == "\x1b\\";
            let expected = if whole { " text" } else { "text" };
            assert_eq!(screen.text().trim_end(), expected, "{cut} {after:?}");
        }
    }
}

/// Images nobody can see any more are not kept waiting for the decoder.
#[test]
fn f39_a_flood_of_small_images_keeps_a_bounded_queue() {
    for keys in ["a=T", "a=T,i=1", "a=q,i=1,q=2", "a=q,i=1"] {
        let mut screen = Screen::new(20, 6);
        let flood = format!("\x1b[H\x1b_G{keys},{DOT}\x1b\\").repeat(500);
        for _ in 0..20 {
            screen.feed(&flood);
            assert!(screen.board.waiting() <= 2048, "{keys}");
        }
        screen.board.poll();
        let waiting = screen.board.waiting();
        assert!(waiting <= 2 * 256 + 512, "{keys}: {waiting}");
        assert!(screen.answers().len() <= 512);
        lives(&mut screen, keys);
    }
}

/// A scroll region keeps the screen from moving under a picture.
#[test]
fn f39_a_picture_that_a_scroll_region_stops_is_right_or_not_there() {
    let picture = format!("\x1b_Ga=T,c=2,r=4,{DOT}\x1b\\");
    // Below the region the cursor stays in the last row, and all text too.
    let mut screen = Screen::new(10, 8);
    let seen = screen.print(&format!("\x1b[1;3r\x1b[7;1H{picture}"));
    assert_eq!(seen, [(0., 6., 2., 4., 0)]);
    // Again and again, the cell there does not fill up.
    for _ in 0..50 {
        screen.feed(&format!("\x1b[8;1H{picture}"));
    }
    assert!(longest(&screen) < 64, "{}", longest(&screen));
    // In a region it scrolls with it ...
    let mut screen = Screen::new(10, 8);
    let seen = screen.print(&format!("top\x1b[3;8r\x1b[7;1H{picture}"));
    assert_eq!(seen, [(0., 4., 2., 4., 0)]);
    // ... and one taller than the region has lost its place: its first row
    // is gone and the text above did not move.
    let mut screen = Screen::new(10, 8);
    let seen = screen.print(&format!("top\x1b[6;8r\x1b[7;1H{picture}"));
    assert_eq!(seen, []);
    assert!(screen.text().starts_with("top "));
}

#[test]
fn f39_a_picture_taller_than_the_screen_keeps_its_place_in_history() {
    use sheprd_terminal::Scroll;
    let mut screen = Screen::new(10, 4);
    let seen = screen.print(&format!("a\r\n\x1b_Ga=T,c=2,r=20,{DOT}\x1b\\"));
    assert_eq!(seen, [(0., -16., 2., 20., 0)]);
    for up in 1..=16 {
        screen.emulator.scroll(Scroll::Bottom);
        screen.emulator.scroll(Scroll::Lines(up));
        assert_eq!(screen.seen(), [(0., up as f32 - 16., 2., 20., 0)], "{up}");
    }
}

/// Many placements of one image over a screen of placeholders are one
/// picture in each place, and drawing them takes no time to speak of.
#[test]
fn f39_placeholders_and_placements_do_not_multiply() {
    let mut screen = Screen::new(100, 50);
    screen.feed(&format!("\x1b_Ga=t,i=1,{DOT}\x1b\\"));
    screen.settle();
    for placement in 1..=1024 {
        screen.feed(&format!("\x1b_Ga=p,U=1,i=1,p={placement},c=1,r=1\x1b\\"));
    }
    let one = "\x1b[H\x1b[38;5;1m\u{10eeee}\u{305}\u{305}\x1b[H";
    assert_eq!(screen.print(one).len(), 1, "one place, one picture");
    let holders = "\x1b[38;5;1m".to_owned() + &"\u{10eeee}\u{305}\u{305}".repeat(5000);
    let since = Instant::now();
    let seen = screen.print(&holders);
    assert_eq!(seen.len(), MAX_ITEMS);
    assert!(
        since.elapsed() < Duration::from_secs(5),
        "{:?}",
        since.elapsed()
    );
}

#[test]
fn f39_the_rows_of_all_placements_have_one_bound() {
    let mut screen = Screen::new(20, 6);
    screen.feed(&format!("\x1b_Ga=t,i=1,{DOT}\x1b\\"));
    for placement in 1..=60 {
        screen.feed(&format!("\r\x1b_Ga=p,i=1,p={placement},c=1,r=1000\x1b\\"));
    }
    let (rows, placements) = screen.board.anchors();
    assert!(
        rows <= MAX_ANCHORS && placements >= 8,
        "{rows} {placements}"
    );
    // The newest is the one on the screen.
    screen.settle();
    assert_eq!(screen.seen().last(), Some(&(0., -994., 1., 1000., 0)));
}

/// In the last column marks join another cell: they do not pile up either.
#[test]
fn f39_pictures_drawn_again_at_the_right_edge_leave_one_mark() {
    for keys in ["a=T,c=1,r=3", "a=T,c=1,r=3,C=1"] {
        for before in ["", "x", "\x1b[2;9H語"] {
            let mut screen = Screen::new(10, 8);
            for _ in 0..40 {
                screen.feed(&format!("\x1b[2;10H{before}\x1b_G{keys},{DOT}\x1b\\"));
            }
            screen.settle();
            let seen = screen.seen();
            assert_eq!(seen.last(), Some(&(9., 1., 1., 3., 0)), "{keys} {before}");
            assert!(
                longest(&screen) < 40,
                "{keys} {before}: {}",
                longest(&screen)
            );
        }
    }
}

/// The emulator tells the first cell of a wide character for a cursor on its
/// second: the picture begins, and the text goes on, where the cursor is.
#[test]
fn f39_a_picture_beside_a_wide_character_leaves_the_text_alone() {
    let stay = format!("\x1b_Ga=T,c=1,r=2,C=1,{DOT}\x1b\\");
    for (before, at, text) in [
        ("\x1b[1;9H語", 9., "        語x"),
        ("語語\x1b[1;4H", 3., "語 x"),
        ("語語\x1b[1;3H", 2., "語x"),
        ("語\x1b[1;2H", 1., " x"),
        ("語\x1b[1;1H", 0., "x"),
    ] {
        let mut screen = Screen::new(10, 2);
        let seen = screen.print(&format!("{before}{stay}"));
        assert_eq!((seen.len(), seen[0].0), (1, at), "{before:?}");
        let mut pinned = Screen::new(10, 2);
        pinned.feed(&format!("{before}x"));
        screen.feed("x");
        assert_eq!(screen.text(), pinned.text(), "{before:?}");
        assert_eq!(screen.text().trim_end(), text, "{before:?}");
    }
}

/// A minute of a picture replaced sixty times a second.
#[test]
fn f39_a_picture_replaced_for_a_minute_keeps_one_image_and_one_mark() {
    let mut screen = Screen::new(20, 6);
    for blue in 0..3600 {
        screen.feed(&format!("\x1b[H\x1b_Ga=T,i=1,q=2,c=4,r=3,{DOT}\x1b\\"));
        screen.board.poll();
        assert!(screen.seen().len() <= 1, "{blue}");
    }
    assert!(longest(&screen) <= 16);
    assert!(screen.board.waiting() <= 1);
    assert_eq!(screen.board.anchors(), (3, 1));
    lives(&mut screen, "replaced");
}

#[test]
fn f39_chunks_of_two_images_mixed_make_no_wrong_image() {
    let mut screen = Screen::new(20, 6);
    screen.feed("\x1b_Ga=T,i=1,f=24,s=1,v=2,m=1;AAAA\x1b\\");
    screen.feed("\x1b_Ga=T,i=2,f=24,s=1,v=2,m=1;AAAA\x1b\\");
    screen.feed("\x1b_Gm=0;AAAA\x1b\\\x1b_Gm=0;AAAA\x1b\\after");
    screen.settle();
    assert_eq!(screen.answers(), ["\x1b_Gi=2;OK\x1b\\"]);
    assert_eq!(screen.seen().len(), 1);
    assert!(screen.text().contains("after"));
}

/// Marks a program prints itself move its own pictures at most.
#[test]
fn f39_marks_a_program_prints_itself_are_not_shown() {
    let mut screen = Screen::new(20, 6);
    let mut forged = Vec::new();
    for id in 0..40 {
        forged.push(b'x');
        marks::write(id, &mut forged);
    }
    screen.feed_bytes(&forged);
    screen.feed(&format!("\x1b_Ga=T,c=1,r=1,{DOT}\x1b\\"));
    screen.settle();
    assert!(screen.seen().len() <= 1);
    assert!(screen.text().starts_with(&"x".repeat(40)));
    lives(&mut screen, "forged marks");
}
