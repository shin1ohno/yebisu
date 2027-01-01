use super::{Found, search, text_at};
use crate::{
    store::{
        Cover,
        support::{Bench, Hand, ok, record, some, uid},
    },
    text::merge::merge_all,
};
use yebisu_recall::{
    extract::Line,
    index::Builder,
    model::{Event, Origin, Place},
};

fn find(bench: &Bench, words: &str) -> Found {
    some(ok(search(&mut bench.reader(), words, 50, bench.now())))
}

fn texts(found: &Found) -> Vec<(u8, &str)> {
    let hits = found.hits.iter();
    hits.map(|hit| (hit.rank.uid.0[0], hit.text.as_str()))
        .collect()
}

#[test]
fn a_phrase_is_found_wherever_its_text_is() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut old = Hand::new(&bench, &store, uid(1));
    old.begin();
    old.print("the build is green\r\n");
    old.end();
    bench.pass(30_000);
    store.tick();
    assert_eq!(ok(store.feed_text(9)), 1);
    let mut new = Hand::new(&bench, &store, uid(2));
    new.begin();
    new.print("the build is red\r\n");
    bench.pass(12_000);
    store.beat();
    // One is in an index file, the other in a segment that goes on.
    let found = find(&bench, "THE BUILD");
    assert_eq!(
        texts(&found),
        [(2, "$ the build is red"), (1, "$ the build is green")]
    );
    assert_eq!((found.unread, found.more.0), (0, 0));
    assert!(ok(search(&mut bench.reader(), " > ", 50, bench.now())).is_none());
    // Its text goes at once, whatever file it is in.
    merge_all(&store);
    ok(store.forget_soon(uid(1)));
    assert_eq!(texts(&find(&bench, "build")), [(2, "$ the build is red")]);
}

/// Each of many lines that came at once is a hit, and so is each row of a screen that
/// was drawn in one piece; a sentence in a frame is one, whatever wrote it down.
#[test]
fn lines_of_one_write_are_hits_of_their_own() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let burst = (1..=20).map(|at| format!("zorblat item {at} of the burst\r\n"));
    for part in burst.collect::<Vec<_>>().chunks(4) {
        // A moment for each screen, but one number of the recording.
        ok(hand.give(Event::Output(part.concat().into_bytes())));
    }
    bench.pass(3_000);
    hand.print("\x1b[?1049h");
    for page in 0..6 {
        let rows = (1..=4).map(|row| format!("\u{2502} walnut {page} {row} \u{2502}\r\n"));
        hand.print(&format!("\x1b[H\x1b[2J{}", rows.collect::<String>()));
        bench.pass(3_000);
    }
    hand.print("\x1b[?1049l");
    bench.pass(20_000);
    store.beat();
    let find = |words, most| some(ok(search(&mut bench.reader(), words, most, bench.now())));
    for (words, lines) in [("zorblat", 20), ("WALNUT", 24)] {
        let found = find(words, 1_000);
        let mut all: Vec<&str> = found.hits.iter().map(|hit| hit.text.as_str()).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!((all.len(), found.hits.len()), (lines, lines), "{all:#?}");
        assert_eq!(found.more, (0, true));
        for most in [1, 7, lines] {
            let found = find(words, most);
            assert_eq!(found.hits.len(), most, "{words}");
            assert!(most == lines || found.more.0 > 0, "{words}, {most}");
        }
    }
}

/// The end of a segment that others followed is in the next one's text, and that
/// one is not finished: together they say everything once.
#[test]
fn a_border_neither_hides_nor_doubles_a_line() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(12_000);
    store.beat();
    let mut count = 0;
    while bench.segments(uid(1)).len() < 3 || count % 7 != 0 {
        count += 1;
        hand.print(&format!("number {count:05} is here\r\n"));
        bench.pass(1_900);
        store.tick();
        ok(store.feed_text(9));
    }
    bench.pass(12_000);
    store.beat();
    for number in 1..=count {
        let found = find(&bench, &format!("number {number:05} is here"));
        assert_eq!(found.hits.len(), 1, "{number} of {count}");
    }
}

/// Newer records fill the first page many times over, and the terminal that showed
/// the words years before is still the first hit. Every hit opens.
#[test]
fn a_terminal_is_found_behind_any_number_of_records() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("the kiln was too hot\r\n");
    hand.end();
    bench.pass(30_000);
    store.tick();
    assert_eq!(ok(store.feed_text(9)), 1);
    bench.pass(400 * 24 * 3_600_000);
    let write = |from: u64| {
        let mut builder = ok(Builder::new());
        for at in from..from + 300 {
            let place = Place {
                uid: uid(2),
                at: bench.now(),
                seq: at,
            };
            let line = Line {
                place,
                until: place.at,
                text: format!("entry {at}: the kiln was too hot"),
                joins_next: false,
            };
            ok(builder.push(Origin::ClaudeRecord, &line));
        }
        let cover = Cover {
            bytes: Some((from, from + 299)),
            record: Some(Box::new(record("session"))),
            ..Cover::new(uid(2))
        };
        let (span, content) = ((bench.now(), bench.now()), ok(builder.finish()));
        ok(store.texts().put(span, vec![cover], &content, Vec::new()));
    };
    (0..4).for_each(|file| write(file * 1_000));
    for most in [1, 5, 50] {
        let mut reader = bench.reader();
        let found = some(ok(search(&mut reader, "kiln was", most, bench.now())));
        let order: Vec<u8> = found.hits.iter().map(|hit| hit.rank.uid.0[0]).collect();
        let wanted: Vec<u8> = [1].into_iter().chain(vec![2; most - 1]).collect();
        assert_eq!(order, wanted);
        let opens: Vec<bool> = found.hits.iter().map(|hit| found.replays(hit)).collect();
        assert!(opens[0] && !opens[1..].contains(&true), "{opens:?}");
        for hit in &found.hits[1..] {
            let (place, seq) = (hit.place(), Some(hit.rank.seq));
            let text = ok(text_at(&reader, place.uid, place.at, seq));
            assert_eq!(text, std::slice::from_ref(&hit.text));
        }
    }
    let nowhere = text_at(&bench.reader(), uid(2), bench.now(), Some(999));
    assert!(ok(nowhere).is_empty());
}
