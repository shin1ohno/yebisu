//! Rows that count, as a program draws them.

use super::{
    super::play::{Play, START, folded},
    lead, roughly,
};
use crate::{extract::Line, model::Moment};

/// A spinner that turns and counts beside a tool that counts its seconds.
fn work(play: &mut Play, states: u64) -> Vec<(u64, String)> {
    let mut shown = Vec::new();
    play.show("\x1b[?1049h\x1b[Hthe plan\r\n", 2_000);
    for state in 0..states {
        let sign = ["·", "✢", "*", "✶", "✻", "✽"][state as usize % 6];
        let row = format!("Brewing… ({}s · ↓ {} tokens)", state / 3, 100 + state * 7);
        shown.push((play.now - START, row.clone()));
        let blinks = if state % 2 == 0 { "●" } else { " " };
        play.show(
            format!(
                "\x1b[3H{sign} {row}\x1b[K\x1b[5H{blinks} Running tests · {}s",
                state / 9
            ),
            113,
        );
    }
    shown
}

#[test]
fn every_state_is_found_at_its_moment() {
    let mut play = Play::new(80, 12);
    let shown = work(&mut play, 400);
    let lines = play.end();
    for (at, row) in &shown {
        let found: Vec<&Line> = lines
            .iter()
            .filter(|line| line.text.contains(row))
            .collect();
        assert_eq!(found.len(), 1, "{row}");
        let [from, until] = [found[0].place.at, found[0].until].map(|at| at.0 - START);
        assert_eq!(from, *at, "{row}");
        // The first state and the last one leave with the text around them.
        assert!(until > from && until <= from + 113, "{row}: {from} {until}");
    }
}

#[test]
fn states_of_a_row_leave_together_and_with_one_sign() {
    let mut play = Play::new(80, 12);
    work(&mut play, 400);
    let lines = play.end();
    let brews: Vec<bool> = lines
        .iter()
        .map(|line| line.text.contains("Brewing"))
        .collect();
    let turns = brews.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(turns < 12, "{turns}");
    let signs = lines.iter().filter(|line| line.text.contains("Brewing"));
    let mut signs: Vec<&str> = signs.map(|line| lead(&line.text)).collect();
    signs.dedup();
    assert!(signs.len() < 8, "{signs:?}");
}

#[test]
fn a_spinner_that_turns_says_nothing_new() {
    let mut play = Play::new(80, 12);
    play.show("\x1b[?1049h", 10);
    for turn in 0..600 {
        let sign = ["·", "✢", "*", "✶", "✻", "✽"][turn % 6];
        play.show(
            format!("\x1b[2H{sign} Brewing… ({}s)\x1b[K", turn / 10),
            110,
        );
    }
    let count = play.spans("Brewing").len();
    assert!((60..=62).contains(&count), "{count}");
}

#[test]
fn a_bullet_is_found() {
    let mut play = Play::new(80, 12);
    play.show("  main\r\n* topic\r\n* a thing of its own\r\n", 2_000);
    assert!(play.finds("* topic") && play.finds("* a thing"));
}

#[test]
fn a_state_that_comes_back_at_once_is_written_once() {
    let mut play = Play::new(80, 12);
    play.show("\x1b[?1049h", 10);
    for turn in 0..60 {
        play.show(format!("\x1b[2H{} of 9 done\x1b[K", turn % 3), 300);
    }
    for done in 0..3 {
        let count = play.spans(&format!("{done} of 9 done")).len();
        // Once with the others, and once as the first and the last of all.
        assert!((1..=3).contains(&count), "{done}: {count}");
    }
}

#[test]
fn a_sentence_beside_a_count_stays_whole() {
    let mut play = Play::new(42, 12);
    play.show("\x1b[?1049h", 10);
    for left in (1..50).rev() {
        // Words that run on below the number.
        let text = format!("\x1b[2H{left:>3} files are left, and the next one that");
        play.show(format!("{text}\x1b[3Hwill be read is long\x1b[K"), 400);
    }
    for left in 2..49 {
        let whole = format!("{left} files are left, and the next one that will be read");
        assert!(play.finds(&whole), "{whole}");
    }
}

/// Who opens a hit looks for these words there.
#[test]
fn every_line_is_on_the_screen_of_its_place() {
    let mut play = Play::new(80, 12);
    play.show("\x1b[?1049h", 10);
    let mut screens = vec![Vec::new(); 2];
    for turn in 0..900_usize {
        // The first sign is the one that search knows.
        let sign = ["*", "✶", "✻", "✽", "·", "✢"][turn % 6];
        let choice = [" ", ">", "*", "| *", " "][turn / 7 % 5];
        let rows = [
            format!("{sign} Galloping… ({}s)", turn / 4),
            format!("{choice} {} of 9 chosen", turn / 30 % 9),
            format!("{} a thing that stays", ["✻", "*"][turn / 50 % 2]),
        ];
        let drawn: String = (2..)
            .zip(&rows)
            .map(|(at, row)| format!("\x1b[{}H{row}\x1b[K", at * 2))
            .collect();
        play.show(drawn, 130);
        screens.push(rows.to_vec());
    }
    let signs = |text: &str| text.matches(['>', '|']).count();
    for line in play.end() {
        let shows = screens[line.place.seq as usize].iter().any(|row| {
            folded(row).contains(&folded(&line.text)) && signs(row) >= signs(&line.text)
        });
        assert!(shows, "{line:?}");
    }
    for second in 0..225 {
        assert!(play.finds(&format!("Galloping… ({second}s)")), "{second}");
    }
}

#[test]
fn a_bullet_that_all_states_have_stays() {
    let mut play = Play::new(80, 12);
    play.show("\x1b[?1049h", 10);
    for left in 0..40 {
        play.show(format!("\x1b[2H* {left} files are left\x1b[K"), 400);
    }
    for left in 0..40 {
        assert!(play.finds(&format!("* {left} files are")), "{left}");
    }
}

/// Six uploads, each so long after the one before, beside a clock.
fn uploads(screen: &str, pause: u64) -> Vec<(u64, u64)> {
    let mut play = Play::new(80, 12);
    play.show(format!("{screen}\x1b[2J\x1b[9Hthe lowest row"), 1_000);
    let mut runs = Vec::new();
    for _ in 0..6 {
        runs.push(play.now - START + 4 * 600);
        for part in 1..=8 {
            play.show(format!("\x1b[2HUploading part {part} of 8\x1b[K"), 600);
        }
        play.show("\x1b[2H\x1b[K", 0);
        let back = play.now + pause;
        while play.now < back {
            let second = play.now / 1_000;
            play.show(format!("\x1b[4HWaiting… ({second}s)\x1b[K"), 500);
        }
    }
    let spans = play.spans("part 5 of 8");
    assert_eq!(spans.iter().map(|span| span.0).collect::<Vec<_>>(), runs);
    spans
}

#[test]
fn a_state_that_was_away_is_news() {
    for (from, until) in uploads("\x1b[?1049h", 75_000) {
        assert!((300..=600).contains(&(until - from)), "{from} {until}");
    }
    uploads("\x1b[?1049h", 9_000);
    // Nobody pages to and fro on the normal screen.
    uploads("", 2_000);
}

#[test]
fn a_phrase_beside_a_count_is_never_far_from_its_place() {
    let mut play = Play::new(66, 12);
    play.show("\x1b[?1049h", 10);
    let count = "goes on with so many words that no number is near the joint";
    for state in 0..1_500 {
        play.show(
            format!("\x1b[2HA sentence that is too long for one row of this screen, so it\x1b[3H{count} {state}\x1b[K"),
            400,
        );
    }
    let until = play.now;
    let phrase = folded("of this screen, so it goes on with so many");
    let mut hits = Vec::new();
    for pair in play.end().windows(2) {
        let across = folded(&pair[0].text) + &folded(&pair[1].text);
        if pair[0].joins_next && across.contains(&phrase) {
            hits.push((pair[0].place.at.max(pair[1].place.at)).0);
        }
    }
    hits.sort_unstable();
    assert!(hits.len() < 20, "{}", hits.len());
    hits.push(until);
    for pair in hits.windows(2) {
        assert!(pair[1] - pair[0] <= 61_000, "{hits:?}");
    }
}

#[test]
fn what_stands_before_the_words_is_no_sign() {
    assert_eq!(lead("  ✻ Brewing"), "  ✻ ");
    assert_eq!(lead("│ ● 5s"), "│ ● ");
    assert_eq!(lead("  > 5s"), "  ");
    assert_eq!(lead(" ｜5s"), " ");
    assert_eq!(lead("5s"), "");
    assert_eq!(lead("● "), "● ");
    assert_eq!(lead(" * Brewing"), " * ");
    assert_eq!(lead(" *.rs"), " ");
    assert_eq!(lead(" ** 5s"), " ");
    assert_eq!(lead(" | * 5s"), " ");
}

#[test]
fn a_rough_moment_is_one_at_which_the_state_stood() {
    for (ms, rough) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 2),
        (113, 64),
        (128, 128),
        (1_017, 512),
    ] {
        let from = Moment(START);
        assert_eq!(roughly(from, from.plus(ms)), from.plus(rough), "{ms}");
    }
}
