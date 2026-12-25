use super::*;
use yebisu_recall::model::Moment;

fn output(text: &str) -> Event {
    Event::Output(text.as_bytes().to_vec())
}

fn lines(count: usize) -> String {
    (0..count).map(|line| format!("line {line}\r\n")).collect()
}

#[test]
fn the_tail_is_history_and_then_the_whole_screen() {
    let mut shown = Shown::new(20, 4);
    shown.feed(Moment(1), &output(&lines(300)));
    let tail = shown.tail();
    assert_eq!(tail.len(), HISTORY + 4);
    assert_eq!(
        tail[tail.len() - 4..],
        ["line 297", "line 298", "line 299", ""]
    );
    assert_eq!(tail[0], "line 97");
    shown.feed(Moment(2), &output("\x1b[?1049h\x1b[Hfull screen"));
    assert_eq!(shown.tail(), ["full screen", "", "", ""]);
}

#[test]
fn a_screen_alone_has_nothing_above_it() {
    let mut shown = Shown::new(20, 4);
    shown.feed(Moment(1), &output(&lines(9)));
    let paint = shown.screen_alone();
    let mut other = Shown::new(20, 4);
    other.feed(Moment(1), &paint);
    assert_eq!(other.tail(), ["line 6", "line 7", "line 8", ""]);
    // It goes on where the other one is.
    for shown in [&mut shown, &mut other] {
        shown.feed(Moment(2), &output("next"));
    }
    assert_eq!(other.tail()[3], "next");
    assert_eq!(shown.tail()[shown.tail().len() - 4..], other.tail());
}

#[test]
fn a_recording_is_followed_from_its_last_keyframe() {
    let mut shown = Shown::new(20, 4);
    let entry = |seq, event| Entry {
        at: Moment(seq),
        seq,
        event,
    };
    let first = shown.keyframe();
    let size = Event::Size { cols: 30, rows: 3 };
    let events = [first, output("one\r\n"), size, output("two\r\n")];
    for event in &events {
        shown.feed(Moment(1), event);
    }
    let key = shown.keyframe();
    let entries: Vec<Entry> = events
        .into_iter()
        .chain([key, output("three\r\n")])
        .zip(0..)
        .map(|(event, seq)| entry(seq, event))
        .collect();
    let mut after = Shown::after(&entries);
    assert_eq!(after.size(), (30, 3));
    assert_eq!(after.tail(), ["one", "two", "three", ""]);
}

/// Whoever rests is not seen to: the screen, what is above it, and what a program
/// had set stay as they were.
#[test]
fn a_screen_that_rested_goes_on_as_before() {
    let mut rested = Shown::new(20, 4);
    let mut other = Shown::new(20, 4);
    let steps = [
        lines(30),
        "\x1b[1;31mred \x1b[?25l\x1b[2;3r".to_owned(),
        "still red\r\nmore\r\nand more\r\n".to_owned(),
        "\x1b[?1049h\x1b[Hfull screen".to_owned(),
        "\x1b[?1049lback".to_owned(),
    ];
    for (at, step) in steps.iter().enumerate() {
        let at = Moment(at as u64);
        for shown in [&mut rested, &mut other] {
            shown.feed(at, &output(step));
        }
        rested.rest();
        assert!(!rested.is_awake() && other.is_awake());
        assert_eq!(rested.size(), other.size());
        assert_eq!(rested.keyframe(), other.keyframe(), "after {step:?}");
        assert_eq!(rested.tail(), other.tail());
        // Whoever asked woke it, if output waited. A fact draws nothing.
        rested.rest();
        rested.feed(at, &Event::Title("title".to_owned()));
        assert!(!rested.is_awake());
    }
}

#[test]
fn an_update_under_way_keeps_the_screen_awake() {
    let mut shown = Shown::new(20, 4);
    shown.feed(Moment(1), &output("\x1b[?2026hhalf"));
    shown.rest();
    assert!(shown.is_awake());
    shown.feed(Moment(2), &output(" whole\x1b[?2026l"));
    shown.rest();
    assert!(!shown.is_awake());
    assert_eq!(shown.tail()[0], "half whole");
}

/// Output waits until there is enough of it, and nobody can tell.
#[test]
fn drawing_later_draws_the_same() {
    let mut late = Shown::new(20, 4);
    let mut other = Shown::new(20, 4);
    let mut drew = 0;
    for at in 0..40_u64 {
        let event = match at % 10 {
            7 => Event::Title("title".to_owned()),
            8 => Event::Size {
                cols: 20 + at as u16,
                rows: 5,
            },
            // One of these ends with the time alone.
            _ => output(&format!("\x1b[?2026h{}", lines(200))),
        };
        drew += usize::from(late.feed(Moment(at * 100), &event));
        other.feed(Moment(at * 100), &event);
        other.is_settled();
        assert_eq!(late.size(), other.size());
        if at % 9 == 0 {
            late.rest();
        }
    }
    assert!((4..20).contains(&drew), "{drew}");
    assert_eq!(late.keyframe(), other.keyframe());
}

#[test]
fn a_resting_screen_does_not_wake_for_a_few_words() {
    let mut shown = Shown::new(20, 4);
    shown.feed(Moment(1), &output("one\r\n"));
    shown.rest();
    assert!(!shown.is_awake());
    assert!(!shown.feed(Moment(2), &output("two\r\n")));
    assert!(!shown.is_awake());
    assert_eq!(shown.tail()[..2], ["one", "two"]);
}
