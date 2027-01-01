//! What is held in memory has bounds, whatever a program writes; and what a
//! person could read is seen, however busy the program is.

use super::{
    Extractor,
    chain::{CHAINS, FULL, LONGEST},
    credit::{Credit, KINDS},
    news::{COUNTED, LEFT},
    pass::{MAX_BYTES, MAX_LOST, MAX_ROWS, Passing},
    past::{KEEP, KEEP_ROWS},
    play::Play,
    row::Prints,
};
use crate::{
    model::{Moment, Place, TerminalUid},
    tap::Tap,
};
use std::fmt::Write;

const ROWS: usize = 24;

fn check(extractor: &Extractor, longest: usize) {
    let (bytes, marks) = extractor.past.size();
    // Twice as much is kept until the older half goes, and one more row.
    assert!(bytes <= 2 * KEEP + 2 * longest + 2, "{bytes}");
    assert!(marks <= 2 * KEEP_ROWS, "{marks}");
    let (chains, bytes) = extractor.chains.size();
    assert!(chains <= CHAINS, "{chains}");
    // One look adds the rows that call for it, and a screen.
    let look = (super::CROWD + super::PIECE + ROWS) * longest;
    assert!(bytes <= CHAINS * (FULL + look), "{bytes}");
    assert!(extractor.shown.len() <= 1 + super::ALOFT + ROWS);
    let news = extractor.news.size();
    assert!(news <= LEFT + 2 * COUNTED + KINDS, "{news}");
    assert!(extractor.glimpses.kinds() <= KINDS);
}

#[test]
fn a_flood_of_different_rows_is_held_within_bounds() {
    let word = |number: usize| -> String {
        let letter = |at: u32| char::from(b'a' + (number / 26_usize.pow(at) % 26) as u8);
        (0..4).map(letter).collect()
    };
    let mut play = Play::new(80, ROWS as u16);
    let mut row = 0;
    let mut peak = 0;
    for step in 0..2_000 {
        let mut bytes = String::new();
        for _ in 0..40 {
            row += 1;
            let _ = write!(bytes, "{} row {row}\r\n", word(row));
        }
        // Drawn over at once, and in many places.
        let _ = write!(
            bytes,
            "\x1b[{};1H{} here{step}\x1b[24;1H",
            1 + step * 7 % 24,
            word(step)
        );
        play.show(bytes, 25);
        play.lines.clear();
        check(&play.extractor, 40);
        peak = peak.max(play.extractor.past.size().1);
    }
    // The test reaches what it tests.
    assert!(peak > KEEP_ROWS, "{peak}");
}

#[test]
fn many_kinds_of_short_lived_rows_are_counted_within_bounds() {
    let mut credit = Credit::new(2, 1_000);
    let mut peak = 0;
    for kind in 0..10 * KINDS as u64 {
        // Each kind has its own credit, whatever the others spent.
        let now = Moment(kind);
        let spent = [(); 3].map(|()| credit.spend(kind, now));
        assert_eq!(spent, [true, true, false], "{kind}");
        peak = peak.max(credit.kinds());
    }
    assert_eq!(peak, KINDS);
    // It comes back with time, and no more than was there.
    let mut credit = Credit::new(2, 1_000);
    let given = (0..100).filter(|second| credit.spend(1, Moment(second * 100)));
    assert_eq!(given.count(), 2 + 9);
}

#[test]
fn a_transcript_that_is_drawn_again_waits_within_bounds() {
    let mut play = Play::new(80, ROWS as u16);
    let mut peak = 0;
    for round in 0..3 {
        play.show("\x1b[2J\x1b[H", 0);
        for step in 0..60 {
            let mut bytes = String::new();
            for row in 0..200 {
                let _ = write!(bytes, "round {round} step {step} row {row}\r\n");
            }
            play.show(bytes, 11);
            check(&play.extractor, 40);
            peak = peak.max(play.extractor.shown.len());
        }
        play.show("", 1_000);
    }
    assert!(peak > super::ALOFT, "{peak}");
}

#[test]
fn many_places_that_change_at_once_open_few_chains() {
    let mut play = Play::new(80, 200);
    let mut peak = 0;
    for step in 0..5 {
        for row in 0..40 {
            play.show(
                format!("\x1b[{};1Hplace {row} says {step}\x1b[K", 1 + row * 5),
                30,
            );
            peak = peak.max(play.extractor.chains.size().0);
        }
        play.show("", 2_000);
    }
    assert_eq!(peak, CHAINS);
}

#[test]
fn a_long_text_leaves_in_parts_that_join() {
    let text: String = (0..40_000).map(|word| format!("w{word} ")).collect();
    let mut play = Play::new(500, 200);
    let mut left = 0;
    for piece in text.as_bytes().chunks(3_000) {
        play.show(piece, 20);
        left = left.max(play.lines.len());
    }
    // Full chains leave while the text still runs.
    assert!(left > 2, "{left}");
    let lines = play.end();
    assert!(lines.iter().all(|line| line.text.len() <= LONGEST));
    assert!(lines.iter().any(|line| line.text.len() > LONGEST / 2));
    let whole: String = lines.iter().map(|line| &*line.text).collect();
    // Where a chain was full, its last row is repeated in the next one.
    assert!(whole.len() >= text.trim_end().len());
    assert!(whole.len() < text.len() + 20 * 500, "{}", whole.len());
}

fn tap(cols: u16) -> Tap<Passing> {
    let start = Place {
        uid: TerminalUid([1; 16]),
        at: Moment(0),
        seq: 0,
    };
    Tap::new(cols, ROWS as u16, 0, Passing::new(Prints::new(), start))
}

#[test]
fn one_piece_of_output_is_caught_within_bounds() {
    let mut many = tap(20);
    many.feed("a\r\n".repeat(MAX_ROWS + 5_000).as_bytes());
    assert_eq!(many.observer().passed.len(), MAX_ROWS);

    let mut wide = tap(500);
    let row = "漢".repeat(250);
    wide.feed(format!("{row}\r\n").repeat(MAX_BYTES / 1_000).as_bytes());
    let bytes: usize = wide
        .observer()
        .passed
        .iter()
        .map(|passed| passed.row.text.len() + passed.row.folded.len())
        .sum();
    assert!((MAX_BYTES / 2..=MAX_BYTES).contains(&bytes), "{bytes}");

    let mut lost = tap(20);
    let screen = "b\r\n".repeat(ROWS - 1) + "\x1b[2J\x1b[H";
    lost.feed(screen.repeat(500).as_bytes());
    let rows: usize = lost.observer().lost.iter().map(Vec::len).sum();
    assert!((MAX_LOST..MAX_LOST + ROWS).contains(&rows), "{rows}");
}

#[test]
fn a_screen_that_was_erased_before_a_look_is_written() {
    let mut play = Play::new(60, 8);
    play.show("start\r\n", 1_000);
    let erased = "error: the disk is full\r\n\x1b[2J\x1b[Hall is well\r\n";
    play.show(erased, 3_000);
    assert_eq!(
        play.texts(),
        ["start", "error: the disk is full", "all is well"]
    );
    // Nobody saw it, and the line says so.
    assert_eq!(play.spans("disk"), [(1_000, 1_000)]);
}

#[test]
fn a_text_that_stood_beside_a_busy_counter_is_written() {
    for stood in [100, 200, 400, 1_000] {
        for own_row in [true, false] {
            let mut play = Play::new(80, 10);
            let words =
                |number: u64| format!("手順{} fetching layer {}", number % 9, number * 7_919);
            let mut bytes = 0;
            for number in 0..40 {
                if own_row {
                    play.show(format!("\x1b[2;1H\x1b[K{}", words(number)), 0);
                }
                for _ in 0..stood / 5 {
                    bytes += 1;
                    let label = if own_row {
                        String::new()
                    } else {
                        words(number)
                    };
                    play.show(format!("\x1b[H\x1b[K{bytes} B  {label}"), 5);
                }
            }
            for number in 0..40 {
                let words = words(number);
                assert!(play.finds(&words), "{stood} ms, {own_row}: {words}");
            }
        }
    }
}

#[test]
fn a_counter_does_not_use_up_what_names_may_cost() {
    let mut play = Play::new(80, 10);
    for item in 0..2_000 {
        play.show(format!("\r\x1b[Kitem {item} of 2000"), 60);
    }
    let name = |number: usize| -> String { format!("unpacking pkg{}-lib", number * 7_919) };
    for number in 0..100 {
        play.show(format!("\r\x1b[K{}", name(number)), 90);
    }
    let missing = (0..100).filter(|number| !play.finds(&name(*number)));
    assert_eq!(missing.count(), 0);
}

#[test]
fn a_voiced_mark_on_the_next_row_joins_its_letter() {
    let mut play = Play::new(80, 10);
    play.show(
        "ﾃﾞｰﾀを消す前に結果を確かめます。次のﾊ\r\nﾞｯﾁは明日の朝に始まります。\r\n",
        3_000,
    );
    assert!(play.finds("次のﾊﾞｯﾁは明日"), "{:?}", play.lines);
    // Two rows that only look so stay two rows.
    let mut play = Play::new(80, 10);
    play.show("短い\r\n次の行\r\n", 3_000);
    assert_eq!(play.texts(), ["短い", "次の行"]);
}

#[test]
fn the_bounds_allow_a_recorder_many_terminals() {
    // The text that is kept and the rows on their way out, for one terminal.
    let kept = 2 * KEEP + 2 * KEEP_ROWS * 64 + CHAINS * FULL;
    assert!(kept <= 8 << 20, "{kept}");
    // What one hostile piece of output may hold until the next look.
    let caught = MAX_BYTES + (MAX_ROWS + MAX_LOST) * 160;
    assert!(caught <= 32 << 20, "{caught}");
}
