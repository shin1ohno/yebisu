use super::{Cutter, MOST};
use yebisu_recall::{model::Event, screen::Screen};

fn parts(bytes: &[u8], size: (u16, u16)) -> Vec<&[u8]> {
    let ends = Cutter::default().cut(bytes, size);
    let starts = [0].into_iter().chain(ends.iter().copied());
    starts
        .zip(&ends)
        .map(|(from, to)| &bytes[from..*to])
        .collect()
}

/// Every line stands on the screen after one of the parts.
#[track_caller]
fn all_are_seen(bytes: &[u8], lines: &[String], (cols, rows): (u16, u16)) {
    let parts = parts(bytes, (cols, rows));
    assert_eq!(parts.concat(), bytes);
    let mut screen = Screen::with_history(cols, rows, 0);
    let mut left: Vec<&String> = lines.iter().collect();
    for part in parts {
        screen.apply(&Event::Output(part.to_vec()));
        let shown = screen.text().concat();
        left.retain(|line| !shown.contains(line.as_str()));
    }
    assert!(
        left.is_empty(),
        "{} were never seen: {:?}",
        left.len(),
        left[0]
    );
}

#[test]
fn every_line_that_runs_through_is_on_a_screen() {
    let lines: Vec<String> = (0..2000).map(|n| format!("line {n:04} ends")).collect();
    for size in [(80, 24), (200, 120), (20, 2), (7, 5)] {
        all_are_seen(lines.join("\r\n").as_bytes(), &lines, size);
    }
    // Wrapped ones, in Japanese, with colours in between.
    let wide = |n| format!("第{n:04}行は端で折り返す長い文章なので画面の幅を越えて続く");
    let lines: Vec<String> = (0..300).map(wide).collect();
    let text: String = lines
        .iter()
        .map(|line| format!("\x1b[1;32m{line}\x1b[0m\r\n"))
        .collect();
    all_are_seen(text.as_bytes(), &lines, (30, 10));
}

#[test]
fn scrolling_without_a_line_feed_counts() {
    let lines: Vec<String> = (0..200).map(|n| format!("pushed {n:03}")).collect();
    let text: String = lines
        .iter()
        .map(|line| format!("\x1b[2S\x1b[23;1H{line}"))
        .collect();
    all_are_seen(text.as_bytes(), &lines, (80, 24));
}

#[test]
fn neither_a_sequence_nor_a_character_is_cut() {
    let title = format!("\x1b]0;{}\x07", "あ".repeat(3000));
    let text = format!(
        "{}{title}{}",
        "い".repeat(2000),
        "\x1b[38;5;196mう\r\n".repeat(900)
    );
    for part in parts(text.as_bytes(), (80, 24)) {
        let part = std::str::from_utf8(part).unwrap_or_else(|e| panic!("{e}"));
        assert!(part.len() <= MOST + title.len());
        assert_eq!(part.matches("\x1b]").count(), part.matches('\x07').count());
        assert!(!part.ends_with(['\x1b', '[', ';', '5', '6']), "{part:?}");
    }
}

/// The core cuts its output anywhere, so a sequence can begin in one event and
/// end in the next.
#[test]
fn a_sequence_that_goes_on_is_known() {
    let mut cutter = Cutter::default();
    assert_eq!(cutter.cut(b"\x1b]0;a ti", (80, 2)), [8]);
    assert_eq!(cutter.cut(b"\n\n\n\n\x07x\ny\n", (80, 2)), [7, 9]);
    assert_eq!(cutter.cut("あ".as_bytes().split_at(1).0, (80, 2)), [1]);
    assert_eq!(cutter.cut(&"あ\n\n".as_bytes()[1..], (80, 2)), [3, 4]);
}

#[test]
fn what_fits_stays_whole() {
    let short = b"one\r\ntwo\r\n";
    assert_eq!(parts(short, (80, 24)), [short]);
    assert_eq!(Cutter::default().cut(b"", (80, 24)), [0]);
    // A terminal without a size is none, but nobody may hang on it.
    assert_eq!(parts(b"ab\ncd\n", (0, 0)).concat(), b"ab\ncd\n");
}
