use super::*;
use crate::store::support::{Bench, Hand, ok, some, uid};
use yebisu_recall::segment::{Segment, digest};

#[test]
fn a_person_names_a_terminal_in_many_ways() {
    let bench = Bench::new();
    let store = bench.store();
    // `t1`, `t2` and an ended `t3`.
    for terminal in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        if terminal == 3 {
            hand.end();
        }
    }
    bench.pass(3_000);
    store.beat();
    let reader = bench.reader();
    for (text, wanted) in [
        ("t1", 1),
        ("default:t2", 2),
        ("t3", 3),
        ("0202", 2),
        ("01010101010101010101010101010101", 1),
    ] {
        assert_eq!(ok(reader.find(text)), uid(wanted), "{text}");
    }
    for text in ["t9", "other:t1", "02", "", "default"] {
        assert!(reader.find(text).is_err(), "{text}");
    }
}

#[test]
fn an_address_in_two_sessions_is_not_guessed() {
    let bench = Bench::new();
    let store = bench.store();
    for (number, session) in [(1, "one"), (2, "two")] {
        let mut hand = Hand::new(&bench, &store, uid(number));
        let mut record = crate::store::support::record("t1");
        record.session = session.to_owned();
        ok(hand.give(yebisu_recall::model::Event::Record(Box::new(record))));
        hand.print("words");
    }
    bench.pass(3_000);
    store.beat();
    let reader = bench.reader();
    let why = match reader.find("t1") {
        Ok(uid) => panic!("took {uid}"),
        Err(error) => error.to_string(),
    };
    assert!(why.contains("one:t1") && why.contains("two:t1"), "{why}");
    assert_eq!(ok(reader.find("two:t1")), uid(2));
}

#[test]
fn an_export_is_every_segment_in_the_clear() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    bench.pass(11 * 60_000);
    store.tick();
    hand.print("two\r\n");
    bench.pass(3_000);
    store.beat();
    let to = bench.path().with_file_name("export");
    assert_eq!(ok(bench.reader().export(uid(1), &to)), 2);
    let first = ok(fs::read(to.join("0.seg")));
    let second = ok(Segment::decode(&ok(fs::read(to.join("1.seg")))));
    ok(Segment::decode(&first));
    assert_eq!(second.head().previous, Some(digest(&first)));
    assert!(bench.reader().export(uid(2), &to).is_err());
}

#[test]
fn a_file_is_read_in_pieces() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.end();
    let mut reader = bench.reader();
    let name = FileName::Segment {
        uid: uid(1),
        index: 0,
    };
    let whole = some(ok(reader.read(&name, 0, 1 << 20)));
    let mut pieces = Vec::new();
    while let Some(piece) = ok(reader.read(&name, pieces.len() as u64, 100)) {
        if piece.is_empty() {
            break;
        }
        pieces.extend(piece);
    }
    assert_eq!(pieces, whole);
    assert_eq!(ok(reader.read(&name, whole.len() as u64 + 1, 100)), None);
    // Forgotten between two pieces.
    ok(store.forget(uid(1)));
    assert_eq!(ok(reader.read(&name, 0, 100)), None);
}
