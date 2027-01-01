use super::*;
use crate::recordings::test_support::{HOST, ok, record_events, some, uid};
use yebisu_recall::model::{Moment, Origin};

fn row(frame: &FrameData, mark: &Mark) -> String {
    let width = usize::from(frame.width);
    let cells = &frame.cells[usize::from(mark.row) * width..][..width];
    let row: String = cells.iter().map(|cell| cell.symbol.as_str()).collect();
    row.trim_end().to_owned()
}

fn segment(events: Vec<(u64, Event)>) -> Segment {
    let made = record_events(Origin::Core, HOST, uid(1), Moment(1000), &[events]);
    ok(Segment::decode(&made[0].bytes))
}

/// The entry with these bytes in it.
fn entry_of(segment: &Segment, words: &str) -> u64 {
    let mut entries = segment.entries().map(ok);
    let found = entries.find(|entry| {
        let bytes = match &entry.event {
            Some(Event::Output(bytes)) => bytes.as_slice(),
            _ => &[],
        };
        String::from_utf8_lossy(bytes).contains(words)
    });
    some(found).seq
}

#[test]
fn every_line_of_one_long_piece_is_found_on_a_screen_of_its_own() {
    let burst: String = (0..200)
        .map(|n| format!("\x1b[3{}mburst\x1b[0m item {n:03} 夜の報告 end\r\n", n % 8))
        .collect();
    let segment = segment(vec![
        (10, Event::Output(b"before\r\n".to_vec())),
        (10, Event::Output(burst.into_bytes())),
        (10, Event::Output(b"after\r\n".to_vec())),
    ]);
    let seq = entry_of(&segment, "item 057");
    for n in [0, 1, 11, 12, 57, 176, 199] {
        let quote = format!("item {n:03} 夜の報告");
        let (frame, marks) = some(find(&segment, seq, &quote));
        assert_eq!(marks.len(), 1);
        assert_eq!(
            row(&frame, &marks[0]),
            format!("burst item {n:03} 夜の報告 end")
        );
    }
    assert!(find(&segment, seq, "item 200").is_none());
    assert!(find(&segment, seq, " │ ").is_none());
    // Words of another entry are not this one's.
    assert!(find(&segment, seq, "after").is_none());
    assert!(find(&segment, seq + 100, "item 057").is_none());
}

#[test]
fn a_screen_that_was_drawn_over_in_one_piece_is_found_too() {
    let screens: String = (0..5)
        .map(|n| {
            let rows: String = (1..=24)
                .map(|row| format!("\x1b[{row};1H\x1b[2Kpage {n} row {row:02}"))
                .collect();
            format!("{rows}{}", "\x1b[m".repeat(1500))
        })
        .collect();
    let segment = segment(vec![(10, Event::Output(screens.into_bytes()))]);
    let seq = entry_of(&segment, "page 0");
    for n in 0..5 {
        let quote = format!("page {n} row 05");
        let (frame, marks) = some(find(&segment, seq, &quote));
        assert_eq!(row(&frame, &marks[0]), quote);
    }
}
