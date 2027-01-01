use crate::store::support::{Bench, Hand, ok, some, uid};
use yebisu_recall::{
    model::{Event, Foreground, PaintReason, Status},
    screen::Screen,
};

/// Nobody who opens a segment has to read the ones before it to know what the
/// terminal was doing, also after a start.
#[test]
fn every_segment_says_what_holds() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let facts = |state: &str| {
        let status = Status {
            state: state.to_owned(),
            ..Status::default()
        };
        let program = Foreground {
            name: "claude".to_owned(),
            ..Foreground::default()
        };
        vec![
            Event::Status(Some(Box::new(status))),
            Event::Title(format!("it is {state}")),
            Event::Foreground(Some(Box::new(program))),
        ]
    };
    for event in facts("working").into_iter().chain(facts("blocked")) {
        ok(hand.give(event));
    }
    bench.pass(660_000);
    store.tick();
    hand.print("one\r\n");
    bench.pass(660_000);
    store.tick();
    drop(hand);
    store.stop(bench.now());
    drop(std::sync::Arc::into_inner(store));
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("two\r\n");
    bench.pass(12_000);
    store.beat();
    let segments = bench.segments(uid(1));
    assert_eq!(segments.len(), 3);
    for segment in &segments[1..] {
        let entries = segment.entries().skip(3).take(3);
        let said: Vec<Event> = entries.map(|entry| some(ok(entry).event)).collect();
        assert_eq!(said, facts("blocked"), "{}", segment.head().index);
    }
}

/// What was printed while nobody listened comes in one drawing. Every line of it
/// can be looked at, and the end is that of the drawing.
#[test]
fn the_history_of_a_drawing_is_stored_by_screens() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(1_000);
    let rows: Vec<String> = (0..500).map(|row| format!("row {row} of many")).collect();
    let bytes = rows.join("\r\n").into_bytes();
    let reason = PaintReason::AttachedAgain;
    ok(hand.give(Event::Paint {
        reason,
        bytes: bytes.clone(),
    }));
    bench.pass(12_000);
    store.beat();
    let entries = bench.entries(uid(1));
    let from = entries.iter().rposition(
        |entry| matches!(&entry.event, Event::Paint { reason: found, .. } if *found == reason),
    );
    let parts = &entries[some(from)..];
    assert!(parts.iter().all(|part| part.at == parts[0].at));
    let mut screen = Screen::new(40, 5);
    let mut left = rows.clone();
    for part in parts {
        screen.apply(&part.event);
        let shown = screen.text();
        left.retain(|row| !shown.contains(row));
    }
    assert!(left.is_empty(), "never shown: {left:?}");
    let mut whole = Screen::new(40, 5);
    whole.apply(&Event::Paint { reason, bytes });
    assert_eq!(screen.text(), whole.text());
}

/// Somebody waits for the file of what is on the screen now.
#[test]
fn a_segment_is_closed_early_when_it_is_worth_a_file() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    bench.pass(15_000);
    store.beat();
    let closed = || some(ok(bench.reader().terminal(uid(1)))).segments.len();
    ok(store.close_early(uid(1)));
    assert_eq!(closed(), 0, "it began a moment ago");
    bench.pass(6_000);
    ok(store.close_early(uid(1)));
    ok(store.close_early(uid(1)));
    ok(store.close_early(uid(2)));
    assert_eq!(closed(), 1);
    hand.print("two\r\n");
    bench.pass(12_000);
    store.beat();
    assert_eq!(bench.output(uid(1)), "one\r\ntwo\r\n");
}
