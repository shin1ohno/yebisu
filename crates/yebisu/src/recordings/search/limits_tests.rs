//! What a hostile or a newer recorder can make the search do.
use super::{
    tests::{NOW, answer, go},
    *,
};
use crate::recordings::{
    Recordings, Run,
    shared::lock,
    state::{Host as Saved, Sync, Why},
    test_support::{
        HOST, Host, Pad, TARGET, end, lines, ok, record, store_of, text_file, texts_of, uid, until,
    },
};
use std::{thread, time::Instant};
use yebisu_recall::{
    index::IndexFile,
    model::HostId,
    sync::{Action, Ask, FileName},
};

fn index(id: u64) -> FileName {
    FileName::Index { id }
}

fn crc32(bytes: &[u8]) -> u32 {
    let step = |crc: u32, byte: &u8| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    };
    !bytes.iter().fold(!0, step)
}

/// An index file whose directory names so many terminals, with one line each that
/// does not read, and so many frequent words.
fn directory(terminals: u32, words: u32, seed: u8) -> Vec<u8> {
    let number = |out: &mut Vec<u8>, mut value: u64| {
        while value >= 0x80 {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    };
    let mut out = Vec::new();
    number(&mut out, u64::from(terminals));
    for n in 0..terminals {
        let mut uid = [seed; 16];
        uid[..4].copy_from_slice(&n.to_be_bytes());
        out.extend_from_slice(&uid);
        out.push(0);
    }
    number(&mut out, u64::from(terminals));
    for n in 0..terminals {
        // No bytes that would unpack to a line.
        number(&mut out, 0);
        number(&mut out, 8);
        out.extend_from_slice(&[seed; 4]);
        number(&mut out, u64::from(n));
        number(&mut out, 0);
        number(&mut out, 1);
        number(&mut out, if n == 0 { NOW.0 } else { 0 });
        number(&mut out, 0);
    }
    number(&mut out, u64::from(words));
    out.extend(std::iter::repeat_n(0, words as usize));
    number(&mut out, 0);
    let (len, sum) = (out.len() as u32, crc32(&out));
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&sum.to_le_bytes());
    out.push(1);
    out.extend_from_slice(b"YRIX");
    ok(IndexFile::open(out.as_slice()));
    out
}

fn sync(recordings: &Recordings) -> Option<Sync> {
    let state = recordings.state();
    state.hosts.first().map(|one| one.sync.clone())
}

fn rests(recordings: &mut Recordings, why: Why) {
    recordings.reconcile(&saved(), Some(TARGET), Run::On);
    until("the rest is here", || {
        sync(recordings)
            == Some(Sync::Waiting {
                why: why.clone(),
                until: None,
            })
    });
}

fn saved() -> [Saved; 1] {
    [Saved {
        target: TARGET.into(),
        name: "host".into(),
    }]
}

/// The app leaves the screen and comes back.
fn comes_back(recordings: &mut Recordings, why: Why) {
    recordings.reconcile(&saved(), Some(TARGET), Run::Off);
    until("no line is open", || recordings.is_resting());
    rests(recordings, why);
}

fn gets(host: &Host, wanted: &FileName) -> usize {
    host.count(|ask| matches!(ask, Ask::Get { name, offset: 0, .. } if name == wanted))
}

#[test]
fn open_index_files_take_no_more_memory_than_they_may() {
    let host = Host::new(HOST, NOW);
    // Two megabytes in memory each.
    for id in 1..=40 {
        let bytes = directory(1, 1 << 19, id as u8);
        host.add(index(id), bytes, Moment(1), NOW);
    }
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let library = &recordings.shared.hunt.library;
    let (open, known) = library.bytes_of_indexes();
    assert!(
        (40 << 20..=64 << 20).contains(&open),
        "{open} bytes are open"
    );
    assert!(known < 100_000);
    // None of them has a line that reads, so all of them go.
    let found = answer(&recordings, "anything", 1);
    assert!(found.hits.is_empty() && found.damaged > 0);
    until("nothing of them is open", || {
        recordings.shared.hunt.library.bytes_of_indexes() == (0, 0)
    });
    rests(&mut recordings, Why::Damaged);
    for id in 1..=40 {
        assert_eq!(gets(&host, &index(id)), 1);
    }
}

#[test]
fn a_host_that_names_terminals_without_end_is_heard_so_far() {
    let host = Host::new(HOST, NOW);
    for id in 1..=4 {
        let bytes = directory(1 << 17, 0, id as u8);
        host.add(index(id), bytes, Moment(1), NOW);
    }
    // Another one is searched all the same.
    let good = Host::new(HostId([1; 16]), NOW);
    let words = lines("alpha", 30);
    let made = record(good.id, uid(1), Moment(NOW.0 - 90_000), 1000, 30, &words);
    good.index(&texts_of(&made), &[]);
    let pad = Pad::new(&[(TARGET, &host), ("me@good", &good)]);
    let mut recordings = pad.start();
    let both = [
        saved()[0].clone(),
        Saved {
            target: "me@good".into(),
            name: "good".into(),
        },
    ];
    recordings.reconcile(&both, Some(TARGET), Run::On);
    until("all is here", || {
        let state = recordings.state();
        let rests = |one: &crate::recordings::state::HostState| {
            matches!(one.sync, Sync::UpToDate | Sync::Waiting { .. })
        };
        state.hosts.len() == 2 && state.hosts.iter().all(rests)
    });
    let (_, known) = recordings.shared.hunt.library.bytes_of_indexes();
    assert!(known <= 17 << 20, "{known} bytes are known");
    assert_eq!(answer(&recordings, "alpha", 1).hits.len(), 30);
}

#[test]
fn files_that_are_closed_in_between_are_searched_all_the_same() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 200);
    let start = Moment(NOW.0 - 3_600_000);
    let made = record(HOST, uid(1), start, 1000, 20, &words);
    host.add_segments(uid(1), &made);
    for text in texts_of(&made) {
        host.index(&[text], &[]);
    }
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    recordings.shared.hunt.library.open_at_most(1);
    go(&mut recordings, &[TARGET]);
    for (generation, query) in (1..).zip(["a", "al", "alpha", "alpha line 1", "line 150"]) {
        let found = answer(&recordings, query, generation);
        let count = words.iter().filter(|line| line.contains(query)).count();
        assert_eq!((found.hits.len(), found.damaged), (count, 0), "{query}");
    }
    let pages = recordings.pages(uid(1));
    until("the text opens", || {
        pages.page().is_some_and(|page| page.lines.len() == 200)
    });
}

/// A host with a night and an index file that says it has another version.
fn newer() -> (Arc<Host>, u64) {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 40);
    let made = record(HOST, uid(1), Moment(NOW.0 - 90_000), 1000, 20, &words);
    host.add_segments(uid(1), &made);
    let mut bytes = text_file(5, 10, Moment(1), NOW);
    let version = bytes.len() - 5;
    bytes[version] = 2;
    host.add(index(900), bytes, Moment(1), NOW);
    (host, 900)
}

#[test]
fn files_of_a_newer_recorder_stay_and_are_said_to_be_so() {
    let (host, id) = newer();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    rests(&mut recordings, Why::Newer);
    for generation in 1..=2 {
        let found = answer(&recordings, "alpha", generation);
        assert_eq!((found.hits.len(), found.damaged), (40, 0));
        comes_back(&mut recordings, Why::Newer);
    }
    end(recordings);
    let mut recordings = pad.start();
    rests(&mut recordings, Why::Newer);
    assert!(store_of(&recordings).holds(HOST, &index(id)));
    assert_eq!(gets(&host, &index(id)), 1);
}

#[test]
fn text_that_only_a_newer_app_reads_does_not_replace_what_is_here() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 40);
    let made = record(HOST, uid(1), Moment(NOW.0 - 90_000), 1000, 40, &words);
    let old = host.index(&texts_of(&made), &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    assert_eq!(answer(&recordings, "alpha", 1).hits.len(), 40);
    // The host is updated, and merges what it has.
    let mut bytes = text_file(5, 10, Moment(1), NOW);
    let version = bytes.len() - 5;
    bytes[version] = 2;
    host.add(index(900), bytes, Moment(1), NOW);
    host.gone(&index(old));
    comes_back(&mut recordings, Why::Newer);
    assert_eq!(answer(&recordings, "alpha", 2).hits.len(), 40);
    end(recordings);
    let mut recordings = pad.start();
    rests(&mut recordings, Why::Newer);
    assert_eq!(answer(&recordings, "alpha", 1).hits.len(), 40);
}

#[test]
fn what_came_as_announced_and_does_not_read_is_not_fetched_again() {
    let host = Host::new(HOST, NOW);
    host.add(index(1), vec![7; 5_000], Moment(1), NOW);
    let made = record(HOST, uid(5), Moment(NOW.0 - 9_000), 10, 9, &lines("x", 9));
    // Segments of another terminal.
    host.add_segments(uid(6), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    rests(&mut recordings, Why::Damaged);
    comes_back(&mut recordings, Why::Damaged);
    end(recordings);
    let mut recordings = pad.start();
    rests(&mut recordings, Why::Damaged);
    let segment = FileName::Segment {
        uid: uid(6),
        index: 0,
    };
    assert_eq!((gets(&host, &index(1)), gets(&host, &segment)), (1, 1));
    // The owner can ask for it once more.
    recordings.retry(TARGET);
    recordings.redial();
    until("they are tried again", || {
        (gets(&host, &index(1)), gets(&host, &segment)) == (2, 2)
    });
    // Not a file that did read, whatever the time.
    rests(&mut recordings, Why::Damaged);
}

#[test]
fn the_screen_never_waits_for_the_store() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 20);
    let made = record(HOST, uid(1), Moment(NOW.0 - 90_000), 1000, 20, &words);
    host.add_segments(uid(1), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    assert_eq!(answer(&recordings, "alpha", 1).hits.len(), 20);
    let store = store_of(&recordings);
    let shared = Arc::clone(&recordings.shared);
    thread::scope(|scope| {
        let (store, shared) = (&store, &shared);
        // Something takes the store for a while, as making room can.
        let (begins, began) = std::sync::mpsc::sync_channel(1);
        scope.spawn(move || {
            store.with(HOST, |_| {
                ok(begins.send(()));
                thread::sleep(Duration::from_millis(1200));
            })
        });
        ok(began.recv());
        scope.spawn(move || shared.hunt.forget(shared, store));
        let mut longest = Duration::ZERO;
        let until = Instant::now() + Duration::from_millis(900);
        while Instant::now() < until {
            let one = Instant::now();
            let _ = (recordings.found(), recordings.state(), recordings.report());
            recordings.search("alph", 2);
            recordings.control(TARGET, uid(9), Action::Pause);
            drop((recordings.player(uid(1)), recordings.pages(uid(1))));
            recordings.reconcile(&saved(), Some(TARGET), Run::On);
            longest = longest.max(one.elapsed());
            thread::sleep(Duration::from_millis(10));
        }
        assert!(longest < Duration::from_millis(600), "{longest:?}");
    });
    drop(lock(&host.asked));
}
