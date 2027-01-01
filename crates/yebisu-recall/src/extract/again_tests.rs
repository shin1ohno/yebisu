//! Words that come back: news, or only drawn again.

use super::play::{Play, START};
use crate::model::{Event, PaintReason};

const MINUTE: u64 = 60_000;

#[test]
fn a_failure_that_comes_back_in_its_place_is_written_again() {
    for full_screen in ["", "\x1b[?1049h"] {
        let mut play = Play::new(60, 12);
        play.show(full_screen, 100);
        for result in ["build: FAILED", "build: ok", "build: FAILED"] {
            play.show(format!("\x1b[H\x1b[K{result}\r\n"), 10 * MINUTE);
        }
        let ten = 10 * MINUTE;
        let failed = [(100, 100 + ten), (100 + 2 * ten, 100 + 3 * ten)];
        assert_eq!(play.spans("FAILED"), failed, "{full_screen:?}");
    }
}

#[test]
fn a_watcher_that_clears_the_screen_writes_every_result() {
    let mut play = Play::new(60, 12);
    for result in ["1 failed", "3 passed", "1 failed", "1 failed"] {
        play.show("\x1b[2J\x1b[Hrunning 3 tests\r\n", 700);
        play.show(format!("test result: {result}\r\nwatching\r\n"), MINUTE);
    }
    // The third says what the second did, and could be a redraw of it; the
    // one after another result could not.
    assert!(play.spans("1 failed").len() >= 2, "{:?}", play.lines);
    assert_eq!(play.spans("3 passed").len(), 1);
}

#[test]
fn a_command_under_a_box_that_closed_is_written_again() {
    // An agent asks below its transcript, then the box goes and the command
    // with its result is printed where it was: the lowest row moves up.
    let ask = "\x1b[K\r\n\x1b[KBash command\r\n\x1b[Kcargo test\r\n\
        \x1b[KAllow this?\r\n\x1b[K> 1. Yes\r\n\x1b[K  2. No";
    let mut play = Play::new(80, 30);
    play.show("start\r\n", 1_000);
    for result in ["1 failed", "3 passed", "1 failed"] {
        play.show(ask, 3_000);
        play.show("\r\x1b[5A\x1b[J", 0);
        play.show(
            format!("\r\n* Bash(cargo test)\r\n  tests: {result}\r\n* 0s"),
            200,
        );
        for second in 1..20 {
            play.show(format!("\r\x1b[K* {second}s"), 1_000);
        }
        play.show("\r\x1b[K", 100);
    }
    let mut asked = play.spans("Bash(cargo test)");
    asked.dedup_by_key(|(from, _)| *from);
    assert_eq!(asked.len(), 3, "{asked:?}");
    // The same place twice is a row that was kept with its neighbour.
    let mut failed = play.spans("1 failed");
    failed.dedup_by_key(|(from, _)| *from);
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(
        failed
            .iter()
            .all(|(from, _)| failed[0].0 == *from || *from > 40_000)
    );
}

#[test]
fn turning_pages_to_and_fro_writes_each_once() {
    let page = |number: usize| -> String {
        (0..10)
            .map(|row| format!("page {number} line {row}\x1b[K\r\n"))
            .collect()
    };
    let mut play = Play::new(40, 12);
    play.show("\x1b[?1049h", 10);
    for turn in 0..40 {
        play.show(format!("\x1b[H{}", page(turn % 2)), 700);
    }
    assert_eq!(play.texts().len(), 20);
}

#[test]
fn a_sign_that_blinks_all_night_does_not_fill_the_text() {
    let mut play = Play::new(40, 12);
    play.show("title\r\n", 100);
    // It is away for a second each time, too long for a flicker.
    for _ in 0..5_000 {
        play.show("\r\x1b[KWaiting for your answer", 1_000);
        play.show("\r\x1b[K", 1_000);
    }
    let count = play.spans("Waiting").len() as u64;
    let allowed = super::news::RETURNS + 2 * 5_000 * 1_000 / super::news::RETURN_MS;
    assert!((2..=allowed + 2).contains(&count), "{count}");
}

#[test]
fn a_line_that_grows_is_published_once_it_is_whole() {
    let text = "The quick brown fox jumps over the lazy dog and runs away from the farmer";
    let mut play = Play::new(100, 10);
    play.show("before\r\n", 1_500).publish();
    let first: Vec<&str> = play.lines.iter().map(|line| &*line.text).collect();
    // What stood for a second is there at once.
    assert_eq!(first, ["before"]);
    for (at, word) in text.split_inclusive(' ').enumerate() {
        play.show(word, 400);
        if at % 3 == 0 {
            play.publish();
        }
    }
    play.show("\r\n", 1_500).publish();
    assert_eq!(play.lines.len(), 2, "{:?}", play.lines);
    assert_eq!(play.texts(), ["before", text]);
}

#[test]
fn until_is_the_last_moment_a_line_was_there() {
    let mut play = Play::new(40, 5);
    play.show("stays\r\n", 100);
    play.show("goes", 2_000);
    play.show("\r\x1b[Kother", 700);
    play.show("\r\x1b[K", 5_000);
    assert_eq!(play.spans("goes"), [(100, 2_100)]);
    assert_eq!(play.spans("other"), [(2_100, 2_800)]);
    assert_eq!(play.spans("stays"), [(0, 7_800)]);
}

#[test]
fn until_does_not_follow_a_line_above_the_screen() {
    // An old transcript is drawn again and scrolls away while that goes on.
    let mut play = Play::new(40, 5);
    play.show("\x1b[2J\x1b[Hfirst\r\n", 50);
    for row in 0..10 {
        play.show(format!("row {row}\r\n"), 50);
    }
    play.show("ready", 3_000);
    // `first` stood until the fourth row pushed it out.
    assert_eq!(play.spans("first"), [(0, 200)]);
    let ran = "ran through\r\n".to_owned() + &"x\r\n".repeat(20);
    let at = play.now - START;
    play.show(ran, 3_000);
    assert_eq!(play.spans("ran through"), [(at, at)]);
}

/// After an interruption the core draws what was printed meanwhile, far more than
/// a screen, and then the screen again. Nobody draws any of it a second time, so
/// nothing may wait for that.
#[test]
fn the_history_of_a_drawing_is_written() {
    let row = |number: usize| format!("row {number} of a long night\r\n");
    let rows = |range: std::ops::Range<usize>| range.map(row).collect::<String>();
    // In one piece, and as the recorder stores it.
    for cut in [usize::MAX, 20] {
        let mut play = Play::new(80, 24);
        play.show(rows(0..100), 2_000);
        // The rows on the screen come once more, for the drawing begins with
        // nothing.
        let bytes = rows(60..3_000) + "\x1b[H\x1b[2J" + rows(2_977..3_000).trim_end();
        let lines: Vec<&str> = bytes.split_inclusive('\n').collect();
        for (at, part) in lines.chunks(cut).enumerate() {
            let bytes = part.concat().into_bytes();
            let reason = PaintReason::AttachedAgain;
            let event = match at {
                0 => Event::Paint { reason, bytes },
                _ => Event::Output(bytes),
            };
            play.event(event, 0);
        }
        play.now += 20;
        play.show("\r\n".to_owned() + &rows(3_000..3_100), 5_000);
        let lines = play.end();
        for number in 0..3_100 {
            let row = row(number);
            let mut places: Vec<u64> = lines
                .iter()
                .filter(|line| line.text == row.trim_end())
                .map(|line| line.place.seq)
                .collect();
            places.dedup();
            // The last row before goes with the first new one, for a phrase may run
            // from one into the other.
            let most = if number == 99 { 2 } else { 1 };
            let fine = (1..=most).contains(&places.len());
            assert!(fine, "{} {places:?}", row.trim_end());
        }
    }
}

/// Segments of one recording are read by an extractor each, which begins some time
/// before its own: there it only has to know what the screen shows.
#[test]
fn what_was_skimmed_is_not_written_and_all_that_follows_is() {
    let full_screen = |skims: bool| {
        let mut play = Play::new(80, 12);
        play.skims = skims;
        play.show("\x1b[?1049h\x1b[Hthe plan of the night\r\n", 2_000);
        for second in 0..300 {
            // A step is done every ten seconds, and the older ones move up.
            let step = second / 10;
            if second % 10 == 0 {
                let steps: String = (step..step + 4)
                    .map(|step| format!("\x1b[Kstep {step} of thirty is done\r\n"))
                    .collect();
                play.show(format!("\x1b[3H{steps}"), 20);
            }
            play.show(format!("\x1b[9H* Working… ({second}s)\x1b[K"), 1_000);
            // Some time before those that are wanted it begins to read.
            play.skims &= second < 130;
            if second == 150 {
                play.publish().lines.clear();
            }
        }
        play
    };
    let (mut skimmed, mut read) = (full_screen(true), full_screen(false));
    let text = skimmed.book();
    assert!(
        text.contains("(299s)") && !text.contains("theplan"),
        "{text}"
    );
    let missing = read.texts().into_iter().find(|text| !skimmed.finds(text));
    assert_eq!(missing, None);
    let more = skimmed.texts().len().abs_diff(read.texts().len());
    assert!(more <= 2, "{more}");
}

#[test]
fn a_transcript_that_was_skimmed_is_still_known() {
    let mut play = Play::new(80, 30);
    play.skims = true;
    let transcript: String = (0..25).map(|row| format!("result {row}\r\n")).collect();
    play.show(&transcript, 5_000);
    play.skims = false;
    play.publish().lines.clear();
    play.show(format!("\x1b[2J\x1b[H{transcript}"), 5_000);
    play.show("the next result\r\n", 5_000);
    assert_eq!(play.texts(), ["the next result"]);
}
