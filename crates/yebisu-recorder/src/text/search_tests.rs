use super::{Found, search, terminals_first};
use crate::{
    store::support::{Bench, Hand, ok, some, uid},
    text::merge::merge_all,
};
use yebisu_recall::{
    index::{Hit, Rank},
    model::{Moment, Origin},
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

fn hit(at: u64, origin: Origin, agrees: bool) -> Hit {
    Hit {
        rank: Rank {
            agrees,
            at: Moment(at),
            seq: at,
            uid: uid(1),
            file: 0,
            line: 0,
        },
        origin,
        until: Moment(at),
        text: String::new(),
        found: 0..0,
        cut: (false, false),
    }
}

#[test]
fn a_terminal_goes_before_the_record_that_says_the_same() {
    const MINUTE: u64 = 60_000;
    let (core, claude) = (Origin::Core, Origin::ClaudeRecord);
    let order = |hits: &[(u64, Origin, bool)]| {
        let mut hits = hits
            .iter()
            .map(|(at, origin, agrees)| hit(at * MINUTE, *origin, *agrees))
            .collect();
        terminals_first(&mut hits);
        let order = hits
            .iter()
            .map(|hit| (hit.rank.at.0 / MINUTE, hit.origin == core));
        order.collect::<Vec<_>>()
    };
    let near = [
        (100, claude, true),
        (99, core, true),
        (50, claude, true),
        (30, core, true),
    ];
    assert_eq!(
        order(&near),
        [(99, true), (100, false), (50, false), (30, true)]
    );
    // One terminal answers for one record, and signs that agree still come first.
    let two = [(100, claude, true), (99, claude, true), (98, core, true)];
    assert_eq!(order(&two), [(98, true), (100, false), (99, false)]);
    let signs = [(100, claude, true), (100, core, false)];
    assert_eq!(order(&signs), [(100, false), (100, true)]);
    assert_eq!(order(&[(5, claude, true)]), [(5, false)]);
}
