use super::{
    Extractor,
    play::{Dice, Play, folded},
};
use crate::model::{Event, PaintReason, TerminalUid};

#[test]
fn plain_output_is_written_once_and_in_order() {
    let mut play = Play::new(40, 5);
    for number in 0..100 {
        play.show(format!("行 {number} の記録\r\n"), 30);
    }
    let expected: Vec<String> = (0..100)
        .map(|number| format!("行 {number} の記録"))
        .collect();
    assert_eq!(play.texts(), expected);
}

#[test]
fn a_line_that_grows_is_written_at_its_last_form() {
    let mut play = Play::new(60, 5);
    for piece in ["Hel", "lo wo", "rld, ", "こんに", "ちは"] {
        play.show(piece, 60);
    }
    play.show("\r\n", 5_000);
    assert_eq!(play.texts(), ["Hello world, こんにちは"]);
}

#[test]
fn wrapped_rows_are_one_line() {
    let text = "夜の間に二十体のエージェントが働いた記録を、朝の一分で正しく読む。";
    let mut play = Play::new(20, 6);
    play.show(text, 3_000);
    assert_eq!(play.texts(), [text]);
}

#[test]
fn a_redraw_writes_nothing() {
    let frame = |tick: usize| {
        format!(
            "\x1b[H\x1b[2J見出し\r\n本文の一行目\r\n本文の二行目\r\n{} 考え中",
            ["⠋", "⠙", "⠹"][tick % 3]
        )
    };
    let mut play = Play::new(40, 6);
    for tick in 0..200 {
        play.show(frame(tick), 80);
    }
    assert_eq!(play.texts().len(), 4);
}

#[test]
fn a_new_width_writes_nothing_again() {
    let text =
        "a paragraph that is long enough to be wrapped by the terminal at any of these widths";
    let mut play = Play::new(30, 10);
    play.show(format!("{text}\r\n$ "), 2_000);
    for cols in [50, 25, 80, 30] {
        play.event(Event::Size { cols, rows: 10 }, 2_000);
    }
    let book = play.book();
    assert_eq!(book.matches("paragraph").count(), 1, "{book}");
}

#[test]
fn every_wording_of_a_counter_is_found() {
    let mut play = Play::new(50, 4);
    for second in 0..60 {
        play.show(format!("\r\x1b[K✻ Thinking… ({second}s · esc)"), 1_000);
    }
    let book = play.book();
    for second in 0..60 {
        assert!(
            book.contains(&format!("thinking...({second}sesc)")),
            "{second}"
        );
    }
}

#[test]
fn a_phrase_across_a_programs_own_wrap_is_found() {
    let mut play = Play::new(44, 12);
    play.show(
        "╭────────────────────────────────────────╮\r\n\
         │ 記録は端末の画面を一行ずつ保存し、後で │\r\n\
         │ 検索と再生の両方に使えるようにします。 │\r\n\
         ╰────────────────────────────────────────╯\r\n",
        2_000,
    );
    let book = play.book();
    assert!(book.contains(&folded("後で検索と再生")), "{book}");
}

#[test]
fn a_place_shows_the_words() {
    let mut play = Play::new(40, 5);
    play.show("first\r\n", 100)
        .show("sec", 100)
        .show("ond\r\n", 3_000);
    let lines = play.end();
    let places: Vec<(&str, u64)> = lines
        .iter()
        .map(|line| (line.text.as_str(), line.place.seq))
        .collect();
    assert_eq!(places, [("first", 1), ("second", 3)]);
    assert!(lines.iter().all(|line| line.until >= line.place.at));
}

#[test]
fn the_same_result_twice_is_two_lines() {
    let mut play = Play::new(40, 20);
    for _ in 0..2 {
        play.show("$ cargo test\r\n", 500)
            .show("error: test failed\r\n", 2_000);
    }
    let texts = play.texts();
    let failed = texts.iter().filter(|text| text.contains("test failed"));
    assert_eq!(failed.count(), 2, "{texts:?}");
}

#[test]
fn a_repeated_history_writes_only_what_is_missing() {
    let mut play = Play::new(40, 4);
    let rows = |to: usize| -> String { (0..to).map(|row| format!("old row {row}\r\n")).collect() };
    play.show(rows(30), 500);
    play.event(
        Event::Paint {
            reason: PaintReason::AttachedAgain,
            bytes: rows(40).into_bytes(),
        },
        3_000,
    );
    let texts = play.texts();
    assert_eq!(
        texts,
        (0..40)
            .map(|row| format!("old row {row}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn flushing_in_between_repeats_nothing() {
    let mut play = Play::new(40, 6);
    play.show("one\r\ntwo\r\n", 100);
    play.end();
    play.show("three\r\n", 100);
    play.end();
    assert_eq!(play.texts(), ["one", "two", "three"]);
}

/// Pieces of output, most of which a well-behaved program never writes.
const NOISE: &[&str] = &[
    "\x1b[2J",
    "\x1b[H",
    "\x1b[3J",
    "\x1b[J",
    "\x1b[K",
    "\x1b[1K",
    "\x1b[999S",
    "\x1b[999T",
    "\x1b[5L",
    "\x1b[5M",
    "\x1b[9999;9999H",
    "\x1b[3;2H",
    "\x1b[2;5r",
    "\x1b[r",
    "\x1bM",
    "\x1bD",
    "\x1b#8",
    "\x1bc",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[?2026h",
    "\x1b[?2026l",
    "\x1b[?7l",
    "\x1b[?7h",
    "\x1b[?6h",
    "\x1b[2000b",
    "\x1b[4h",
    "\x1b[99@",
    "\x1b[99P",
    "\x1b[99X",
    "\r",
    "\n",
    "\t",
    "\x08",
    "漢字",
    "カ\u{3099}",
    "👩\u{200d}👧",
    "\u{301}\u{301}",
    "word ",
    "| ",
    "│",
    "────",
    "> ",
    "123",
    "\u{feff}",
];

#[test]
fn any_output_leaves_the_extractor_whole() {
    let mut dice = Dice(0x51ab_c0de_1234_5677);
    for round in 0..8 {
        let mut play = Play::new(1 + dice.roll(40) as u16, 1 + dice.roll(12) as u16);
        for _ in 0..200 {
            let stood = dice.roll(1_500) as u64;
            match dice.roll(20) {
                0 => {
                    let (cols, rows) = (dice.roll(60) as u16, dice.roll(20) as u16);
                    play.event(Event::Size { cols, rows }, stood);
                }
                1 => {
                    let reason = PaintReason::AttachedAgain;
                    let bytes = NOISE[dice.roll(NOISE.len())].repeat(5).into_bytes();
                    play.event(Event::Paint { reason, bytes }, stood);
                }
                2 => {
                    play.end();
                }
                _ => {
                    let mut bytes = Vec::new();
                    for _ in 0..dice.roll(30) {
                        bytes.extend_from_slice(NOISE[dice.roll(NOISE.len())].as_bytes());
                    }
                    // Bytes that are no text, and sequences cut in the middle.
                    bytes.truncate(dice.roll(bytes.len() + 1));
                    bytes.push(dice.roll(256) as u8);
                    play.show(bytes, stood);
                }
            }
        }
        for line in play.end() {
            assert!(line.until >= line.place.at, "round {round} {line:?}");
            assert!(line.text.len() < 32 << 10, "round {round}");
        }
    }
}

#[test]
fn output_that_fills_screens_does_not_fill_memory() {
    let mut play = Play::new(80, 24);
    play.show("\x1b#8\x1b[99S".repeat(500), 100);
    play.show("\x1b[?2026h", 0);
    play.show("\x1b#8\x1b[99S".repeat(500), 100);
    play.show("ab\x1b[65535b".repeat(20), 100);
    play.show("\x1b[?2026l", 100);
    let bytes: usize = play.end().iter().map(|line| line.text.len()).sum();
    assert!(bytes < 1 << 20, "{bytes}");
}

#[test]
fn an_unfinished_update_is_seen_after_a_while() {
    let mut play = Play::new(40, 5);
    play.show("\x1b[?2026hhalf an update", 400).show("", 400);
    assert_eq!(play.texts(), ["half an update"]);
}

#[test]
fn a_keyframe_adds_nothing_unless_entries_are_missing() {
    let keyframe = |text: &str| Event::Paint {
        reason: PaintReason::Keyframe,
        bytes: text.as_bytes().to_vec(),
    };
    let mut play = Play::new(40, 5);
    play.show("known\r\n", 2_000);
    play.event(keyframe("known\r\n"), 2_000);
    assert_eq!(play.texts(), ["known"]);
    play.seq += 100;
    play.event(keyframe("known\r\nmissed\r\n"), 2_000);
    assert_eq!(play.texts(), ["known", "missed"]);
}

#[test]
fn a_list_that_scrolls_inside_a_program_is_written_once() {
    let mut play = Play::new(40, 12);
    play.show("\x1b[?1049h", 10);
    for first in 0..80 {
        let mut frame = String::from("\x1b[Htitle bar\r\n");
        for row in first..first + 9 {
            frame.push_str(&format!("entry number {row}\x1b[K\r\n"));
        }
        play.show(frame, 60);
    }
    let texts = play.texts();
    for entry in 0..88 {
        let text = format!("entry number {entry}");
        assert_eq!(
            texts.iter().filter(|line| **line == text).count(),
            1,
            "{text}"
        );
    }
}

#[test]
fn panes_are_read_one_after_the_other() {
    let left = [
        "この文は左の区画の端で折り返され",
        "て次の行に続いています。",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
    ];
    let mut play = Play::new(60, 10);
    play.show("\x1b[?1049h", 10);
    for tick in 0..30 {
        let mut frame = String::from("\x1b[H");
        for (row, text) in left.iter().enumerate() {
            frame.push_str(&format!(
                "{text}\x1b[K\x1b[{};33H│ job {row} step {tick}\r\n",
                row + 1
            ));
        }
        frame.push_str("[0] status");
        play.show(frame, 300);
    }
    let book = play.book();
    let text = "この文は左の区画の端で折り返されて次の行に続いています。";
    assert_eq!(book.matches(text).count(), 1, "{book}");
    assert!((0..30).all(|tick| book.contains(&format!("job3step{tick}"))));
}

#[test]
fn a_table_is_not_divided() {
    let mut play = Play::new(60, 14);
    let mut frame = String::from("\x1b[?1049h\x1b[H┌──────────┬────────────┐\r\n");
    for row in 0..10 {
        frame.push_str(&format!("│ name {row}   │ value {row}    │\r\n"));
    }
    frame.push_str("└──────────┴────────────┘");
    play.show(frame, 3_000);
    assert!(play.book().contains("name4value4"));
}

/// After an interruption the history that was missed comes as drawings, a screen at a
/// time and all at one moment. Every line is on the screen of its place.
#[test]
fn a_line_of_missed_history_is_on_the_screen_of_its_place() {
    use crate::{
        model::{Entry, Moment},
        screen::Screen,
    };
    let rows = |numbers: std::ops::Range<u32>| -> Vec<String> {
        numbers
            .map(|number| format!("W{number:08} is said by t3"))
            .collect()
    };
    for (height, missed) in [(40_usize, 31_u32), (40, 39), (40, 75), (24, 200), (5, 9)] {
        let mut entries = Vec::new();
        let mut push = |at: u64, event| {
            let seq = entries.len() as u64;
            let at = Moment(at);
            entries.push(Entry { at, seq, event });
        };
        let size = Event::Size {
            cols: 80,
            rows: height as u16,
        };
        push(0, size);
        push(
            0,
            Event::Paint {
                reason: PaintReason::Attached,
                bytes: Vec::new(),
            },
        );
        for (at, row) in (1..).zip(rows(0..60)) {
            push(at * 70, Event::Output(format!("{row}\r\n").into_bytes()));
        }
        let end = 60 + missed;
        let all = rows(60..end + height as u32 - 1);
        let (history, screen) = all.split_at(missed as usize);
        for (at, part) in history.chunks(height - 1).enumerate() {
            let text = part.join("\r\n").into_bytes();
            let scroll = "\n".repeat(height).into_bytes();
            if at == 0 {
                let reason = PaintReason::AttachedAgain;
                push(
                    20_000,
                    Event::Paint {
                        reason,
                        bytes: text,
                    },
                );
            } else {
                push(
                    20_000,
                    Event::Output([scroll, b"\r".to_vec(), text].concat()),
                );
            }
        }
        let scroll = "\n".repeat(height);
        let drawing = format!("{scroll}\x1b[H\x1b[2J{}\r\n", screen.join("\r\n"));
        push(20_000, Event::Output(drawing.into_bytes()));
        push(22_000, Event::Output(b"$ ".to_vec()));
        let mut extractor = Extractor::new(TerminalUid([1; 16]));
        let mut lines = Vec::new();
        for entry in &entries {
            extractor.feed(entry, &mut |line| lines.push(line));
        }
        extractor.flush(Moment(40_000), &mut |line| lines.push(line));
        assert!(lines.len() >= 60 + all.len(), "{} lines", lines.len());
        let mut wrong = Vec::new();
        for line in &lines {
            let mut screen = Screen::new(80, height as u16);
            let until = entries.iter().take_while(|one| one.seq <= line.place.seq);
            until.for_each(|entry| screen.apply(&entry.event));
            if !screen.text().contains(&line.text) {
                wrong.push((line.place.seq, line.text.clone()));
            }
        }
        assert!(wrong.is_empty(), "{height}, {missed}: {wrong:#?}");
    }
}
