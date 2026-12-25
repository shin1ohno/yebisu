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
    events.iter().for_each(|event| shown.feed(Moment(1), event));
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
