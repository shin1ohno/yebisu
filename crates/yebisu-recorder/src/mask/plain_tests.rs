//! Both ways through the masker give the same recording.

use super::*;
use crate::mask::{
    Rules,
    leak::Planted,
    scenarios::{ANT, GH, JWT, PEM},
    tests::rules,
};
use std::sync::Arc;
use yebisu_recall::model::{Event, Moment};

/// Masks `text` in pieces of `size` bytes, the short way or not, followed by
/// a program that draws on the screen the text left.
fn masked(rules: &Arc<Rules>, text: &str, size: usize, short_way: bool) -> (String, Vec<String>) {
    rules.forget_values();
    let mut masker = Masker::new(rules.clone(), 60, 12);
    masker.short_way = short_way;
    let mut out = Vec::new();
    let mut keep = |_, event| {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    };
    let after = format!("\x1b[A\x1b[3Cover {GH}\r\n\x1b[1;1Htop\x1b[12;1Hbottom");
    for (at, piece) in text
        .as_bytes()
        .chunks(size)
        .chain([after.as_bytes()])
        .enumerate()
    {
        masker.push(Moment(at as u64), Event::Output(piece.to_vec()));
        masker.poll(Moment(at as u64), &mut keep);
    }
    masker.catch_up();
    let grid = masker.tap.grid();
    let screen = (0..12).map(|line| {
        let mut row = String::new();
        yebisu_recall::tap::row_text(&grid[Line(line)][..], &mut row);
        row
    });
    let screen = screen.collect();
    masker.finish(&mut keep);
    (
        String::from_utf8(out).unwrap_or_else(|e| panic!("{e}")),
        screen,
    )
}

fn log(secrets: bool) -> String {
    let mut text = String::from("$ make\r\n");
    for line in 0..3_000 {
        text += &match line % 9 {
            0 => format!("\x1b[1;32m   Compiling\x1b[0m crate-{line} v0.1.{line}\r\n"),
            1 => format!(
                "a line that is longer than the screen is wide, number {line}, and goes on for a while\r\n"
            ),
            2 => "\r\n".to_owned(),
            3 => format!("name\tvalue\t{line}  \r\n"),
            4 => format!("日本語の行 {line} 🚀 e\u{301}\r\n"),
            _ => format!("test number_{line} ... \x1b[32mok\x1b[m\r\n"),
        };
        if secrets && line % 500 == 250 {
            // Blanks at the end that a colour begins in are no part of the row,
            // and must not be taken for the start of the next one.
            text += &format!("removed \x1b[41m   \x1b[m  \r\n{GH}\r\n");
            text += "removed  \x1b[41m  \x1b[m\r\n日本語の行\r\n";
            text += &format!("key {GH}\r\n{}\x1b[1m{}\x1b[0m\r\n", &ANT[..20], &ANT[20..]);
            text += &format!("│ {} │\r\n│ {:<30} │\r\n", &ANT[..30], &ANT[30..]);
            text += &format!(
                "-----BEGIN RSA PRIVATE KEY-----\r\n{}\r\n-----END RSA PRIVATE KEY-----\r\n",
                PEM.join("\r\n")
            );
            text += &format!("got the {JWT}\tand ghp_\u{200b}{}\r\n", &GH[4..]);
        }
    }
    text
}

#[test]
fn the_short_way_covers_the_same_bytes() {
    let rules = rules();
    for (text, size) in [
        (log(true), 200_000),
        (log(true), 30_011),
        (log(false), 64 << 10),
    ] {
        let (short, screen) = masked(&rules, &text, size, true);
        let (long, same_screen) = masked(&rules, &text, size, false);
        assert_eq!(screen, same_screen, "pieces of {size}");
        let differs = short
            .lines()
            .zip(long.lines())
            .find(|(short, long)| short != long);
        assert!(differs.is_none(), "pieces of {size}: {differs:#?}");
        assert!(short.starts_with(&text[..40]));
        let planted = Planted::new([GH, ANT, JWT, PEM[0], PEM[1], PEM[2], PEM[3]]);
        assert_eq!(planted.in_bytes(short.as_bytes(), "output"), Vec::new());
    }
}

#[test]
fn only_whole_lines_that_scroll_take_it() {
    let line = "words and words\r\n";
    let skipped = |before: &str, text: &str| {
        let mut masker = Masker::new(rules(), 60, 12);
        masker.push(Moment(0), Event::Output(before.as_bytes().to_vec()));
        masker.catch_up();
        let start = masker
            .held
            .push(Moment(1), Event::Output(text.as_bytes().to_vec()));
        masker.read_lines(start, 0)
    };
    let plain = line.repeat(1_000);
    let used = skipped("", &plain);
    assert_eq!(used, plain.len() - 13 * line.len());
    for before in [
        "\x1b[?1049h",
        "\x1b[2;5r",
        "\x1b[4h",
        "\x1b[?7l",
        "\x1b[3;3H\x1b7",
        "\x1b[3",
        "\u{e9}",
    ] {
        let cut = if before == "\u{e9}" {
            &before[..0]
        } else {
            before
        };
        let expected = if cut.is_empty() { used } else { 0 };
        assert_eq!(skipped(cut, &plain), expected, "{before:?}");
    }
    // Up to where something else happens.
    let mixed = format!("{plain}\x1b[2A{plain}");
    assert_eq!(skipped("", &mixed), used);
    for stop in ["\x08", "\r", "\x1b]0;t\x07", "\n", "\x1b[K"] {
        let text = format!("{}{stop}{plain}", line.repeat(20));
        assert_eq!(skipped("", &text), 0, "{stop:?}");
    }
}

#[test]
fn colours_are_recognised() {
    assert_eq!(colour(b"\x1b[0m"), Some(4));
    assert_eq!(colour(b"\x1b[38;2;1:2;3mx"), Some(13));
    for other in [
        &b"\x1b[2K"[..],
        b"\x1b[?25h",
        b"\x1b]0;m",
        b"x",
        b"\x1b[3",
        b"",
    ] {
        assert_eq!(colour(other), None);
    }
}
