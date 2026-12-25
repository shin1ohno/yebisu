#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{
    keys::{self, Stroke},
    runs::screen,
};
use crate::origin::Run;

fn run(text: &str) -> Run {
    Run {
        text: text.to_owned(),
        ..Run::default()
    }
}

#[test]
fn styles_become_runs() {
    let shown = screen(
        "\x1b[0m\x1b[1m\x1b[38;5;1mred\x1b[0m plain \x1b[38;5;208morange\x1b[0m\r\n\
         \x1b[48;2;10;20;30;7mbg\x1b[0m\x1b[2;3;4;9;8mall\x1b[22;23;24;28;29m none",
    );
    let red = Run {
        fg: Some("red".to_owned()),
        bold: true,
        ..run("red")
    };
    let orange = Run {
        fg: Some("#ff8700".to_owned()),
        ..run("orange")
    };
    assert_eq!(shown.rows[0], [red, run(" plain "), orange]);
    let bg = Run {
        bg: Some("#0a141e".to_owned()),
        inverse: true,
        ..run("bg")
    };
    let all = Run {
        dim: true,
        italic: true,
        underline: true,
        strike: true,
        hidden: true,
        ..run("all")
    };
    assert_eq!(shown.rows[1], [bg, all, run(" none")]);
}

#[test]
fn a_width_counts_columns_and_hidden_characters_are_shown() {
    let shown = screen("日本\nabc\u{202e}\u{200b}");
    assert_eq!(shown.columns, 5);
    assert_eq!(shown.rows[1], [run("abc\u{fffd}\u{fffd}")]);
    // Titles, links, modes and charsets leave nothing.
    let quiet = screen("\x1b]0;title\x07a\x1b]8;;http://x\x1b\\b\x1b[?25l\x1b(Bc\x18\x1bH\x07");
    assert_eq!(quiet.rows, [[run("abc")]]);
}

/// The app refuses a screen that is wider than any window, so it gets the left
/// part of it and is told.
#[test]
fn a_screen_has_at_most_a_thousand_columns() {
    let row = "x".repeat(1_000);
    let shown = screen(&format!("{row}\nb"));
    assert_eq!((shown.columns, shown.cut), (1_000, false));
    assert!(serde_json::to_value(&shown).unwrap().get("cut").is_none());

    // The style that begins out of sight counts for the next line.
    let wide = screen(&format!("{row}y\x1b[1mzz\nb"));
    assert_eq!((wide.columns, wide.cut), (1_000, true));
    assert_eq!(wide.rows[0], [run(&row)]);
    assert!(wide.rows[1][0].bold);
    assert_eq!(serde_json::to_value(&wide).unwrap()["cut"], true);
    assert_ne!(wide.rev, screen(&format!("{row}\n\x1b[1mb")).rev);

    // A character of two columns is not halved, and nothing fills its place.
    let half = screen(&format!("{}日本x", "x".repeat(997)));
    assert_eq!((half.columns, half.cut), (999, true));
    // Rows are left out at the top.
    let long = screen(&format!("{}last", "x\n".repeat(500)));
    assert_eq!((long.rows.len(), long.cut), (500, true));
    assert_eq!(long.rows[499], [run("last")]);
}

#[test]
fn equal_screens_have_equal_revisions() {
    let first = screen("a\n\x1b[1mb");
    assert_eq!(first.rev, screen("a\r\n\x1b[1mb\x1b[0m").rev);
    assert_ne!(first.rev, screen("a\nb").rev);
    assert_ne!(first.rev, screen("a\n\x1b[1mb\n").rev);
    assert!(first.rev < 1 << 53);
}

#[test]
fn a_hostile_screen_stays_below_the_size_of_an_answer() {
    let cell = |number: usize| format!("\x1b[1;2;3;4;7;9;38;2;1;2;{}m\"", number % 256);
    let row = |row: usize| (row * 990..(row + 1) * 990).map(cell).collect::<String>() + "\n";
    let colors: String = (0..60).map(row).collect();
    let rows = "x".repeat(900) + "\n";
    let screens = [
        colors,
        format!("{}last", rows.repeat(2_000)),
        "\n".repeat(100_000),
        "\x1b[".repeat(200_000),
    ];
    for text in screens {
        let shown = screen(&text);
        let size = serde_json::to_vec(&shown).unwrap().len();
        assert!(size < 512 * 1024, "{size}");
    }
    // What does not fit is lost at the top.
    let shown = screen(&format!("{}last", rows.repeat(260)));
    assert_eq!(shown.rows.last().unwrap(), &[run("last")]);
}

#[test]
fn styles_go_before_text_and_the_bottom_stays_longest() {
    // 40 rows of 40 KiB with all styles, and 1 KiB without.
    let row = (0..300).map(|number| format!("\x1b[{};1;3m{:>3}", 31 + number % 2, number % 1_000));
    let row: String = row.collect();
    let shown = screen(&vec![row; 40].join("\n"));
    let styled: Vec<bool> = shown.rows.iter().map(|row| row.len() > 1).collect();
    let first = styled.iter().position(|styled| *styled).unwrap();
    assert!(first > 0 && styled[first..].iter().all(|styled| *styled));
    let text = |row: &[Run]| row.iter().map(|run| run.text.as_str()).collect::<String>();
    assert_eq!(shown.rows.len(), 40);
    assert_eq!(text(&shown.rows[0]), text(&shown.rows[39]));
    let size = serde_json::to_vec(&shown).unwrap().len();
    assert!((400 * 1024..512 * 1024).contains(&size), "{size}");
}

#[test]
fn keys_are_named_as_herdr_names_them() {
    for key in [
        "enter",
        "ctrl+c",
        "ctrl+shift+f12",
        "f1",
        "é",
        "語",
        "?",
        "A",
    ] {
        assert!(keys::valid(key), "{key}");
    }
    for key in [
        "", "f0", "f13", "ctrl", "ctrl+", "+", "ab", " ", "\n", "hyper+x", "enter+a",
    ] {
        assert!(!keys::valid(key), "{key}");
    }
}

#[test]
fn keys_for_herdr_core_keep_their_meaning() {
    let key = |name: &str| Some(Stroke::Key(name.to_owned()));
    let text = |text: &str| Some(Stroke::Text(text.to_owned()));
    for (name, stroke) in [
        ("enter", key("enter")),
        ("ctrl+c", key("ctrl+c")),
        ("slash", key("/")),
        ("ctrl+minus", key("ctrl+-")),
        ("1", key("1")),
        ("A", key("shift+a")),
        ("ctrl+A", key("ctrl+shift+a")),
        ("plus", text("+")),
        ("?", text("?")),
        ("語", text("語")),
        ("alt+語", None),
        ("f5", key("f5")),
    ] {
        assert_eq!(keys::stroke(name), stroke, "{name}");
    }
}
