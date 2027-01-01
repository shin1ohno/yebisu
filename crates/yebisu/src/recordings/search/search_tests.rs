use super::*;
use crate::recordings::{
    Host as Saved, Recordings, Run,
    shared::lock,
    state::Sync,
    test_support::{HOST, Host, Pad, TARGET, end, lines, ok, record, record_as, some, uid, until},
};
use std::time::Instant;
use yebisu_recall::{model::HostId, sync::Action};

pub(super) const HOUR: u64 = 3600 * 1000;
pub(super) const NOW: Moment = Moment(1000 * HOUR);

pub(super) fn go(recordings: &mut Recordings, targets: &[&str]) {
    let host = |target: &&str| Saved {
        target: (*target).into(),
        name: "host".into(),
    };
    let hosts: Vec<_> = targets.iter().map(host).collect();
    recordings.reconcile(&hosts, targets.first().copied(), Run::On);
    until("all is here", || {
        let state = recordings.state();
        state.hosts.len() == targets.len()
            && state.hosts.iter().all(|one| one.sync == Sync::UpToDate)
    });
}

pub(super) fn answer(recordings: &Recordings, query: &str, generation: u64) -> Arc<Found> {
    recordings.search(query, generation);
    until("the search is over", || {
        let found = recordings.found();
        found.is_some_and(|found| found.generation == generation && found.complete)
    });
    some(recordings.found())
}

#[test]
fn text_of_every_host_is_found_without_a_connection() {
    let (host, other) = (Host::new(HOST, NOW), Host::new(HostId([8; 16]), NOW));
    let start = Moment(NOW.0 - HOUR);
    host.add_segments(
        uid(1),
        &record(host.id, uid(1), start, 1000, 30, &lines("alpha", 100)),
    );
    let later = start.plus(500);
    other.add_segments(
        uid(2),
        &record(other.id, uid(2), later, 1000, 30, &lines("beta", 50)),
    );
    let pad = Pad::new(&[(TARGET, &host), ("me@other", &other)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET, "me@other"]);
    end(recordings);
    lock(&pad.net.hosts).clear();
    let recordings = pad.start();
    until("the store is open", || recordings.state().stored_bytes > 0);

    let found = answer(&recordings, "LINE 4", 1);
    // 4 and 40 to 49 in both.
    assert_eq!(found.hits.len(), 22);
    assert!(found.hits.is_sorted_by_key(|hit| std::cmp::Reverse(hit.at)));
    assert!(!found.more && found.damaged == 0);
    let hit = &found.hits[0];
    assert_eq!(
        (&*hit.target, &*hit.name, &*hit.program),
        ("me@other", "terminal 2", "agent")
    );
    assert_eq!(
        (&*hit.text, &hit.text[hit.range.clone()]),
        ("beta line 49", "line 4")
    );
    assert!(hit.replayable && hit.until >= hit.at);

    // What was found opens where it was shown.
    let player = recordings.player(hit.uid);
    let generation = player.send(crate::recordings::play::Command::SeekPlace {
        place: hit.place(),
        quote: Some(hit.text.clone()),
    });
    until("it is shown", || {
        player
            .picture()
            .is_some_and(|one| one.generation == generation)
    });
    assert_eq!(some(player.picture()).marks.len(), 1);

    assert!(answer(&recordings, "gamma", 2).hits.is_empty());
    // Text of a terminal nobody has any more is not found, although it is in
    // memory.
    let store = some(recordings.shared.store());
    ok(store.forget(HOST, uid(1)));
    let found = answer(&recordings, "line 4", 3);
    assert!(found.hits.len() == 11 && found.hits.iter().all(|hit| hit.uid == uid(2)));
}

#[test]
fn more_than_can_be_shown_ends_the_search() {
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    host.add_segments(
        uid(1),
        &record(HOST, uid(1), start, 1000, 400, &lines("many", 1200)),
    );
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let found = answer(&recordings, "many", 1);
    assert_eq!((found.hits.len(), found.more), (MAX_HITS, true));
}

#[test]
fn typing_gets_answers_to_the_newest_query_only() {
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    for number in 1..=8 {
        let made = record(
            HOST,
            uid(number),
            start,
            1000,
            50,
            &lines("needle in hay", 400),
        );
        host.add_segments(uid(number), &made);
    }
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    // The screen asks for nothing when it opens, which reads the text ahead.
    recordings.search("", 1);
    let began = Instant::now();
    let word = "needle in hay line 39";
    let mut newest = 0;
    for (generation, end) in (2..).zip(1..=word.len()) {
        recordings.search(&word[..end], generation);
        if let Some(found) = recordings.found() {
            assert!(found.generation >= newest && found.generation <= generation);
            newest = found.generation;
        }
    }
    let last = 1 + word.len() as u64;
    until("the last one is answered", || {
        recordings
            .found()
            .is_some_and(|found| found.generation == last && found.complete)
    });
    let found = some(recordings.found());
    assert_eq!(found.hits.len(), 8 * 11);
    assert!(found.took <= began.elapsed());
    // Nothing of an older one comes after it.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(some(recordings.found()).generation, last);
    // With the text in memory.
    let mut slowest = Duration::ZERO;
    for generation in 100..120 {
        slowest = slowest.max(answer(&recordings, "line 39", generation).took);
    }
    println!("slowest of 20 searches in memory: {slowest:?}");
}

#[test]
fn a_file_that_does_not_read_is_counted_and_fetched_again() {
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    host.add_segments(
        uid(1),
        &record(HOST, uid(1), start, 1000, 30, &lines("alpha", 90)),
    );
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let files = pad.folder.files();
    let name = some(files.keys().find(|name| name.ends_with("/1.0")));
    ok(std::fs::write(pad.folder.path().join(name), b"short"));
    let found = answer(&recordings, "alpha", 1);
    assert_eq!((found.damaged, found.hits.len()), (1, 60));
    until("it is here again", || {
        let store = some(recordings.shared.store());
        store.stored() == recordings.state().hosts[0].terminals[0].offered_bytes
    });
    assert_eq!(answer(&recordings, "alpha", 2).hits.len(), 90);
}

#[test]
fn an_imported_record_opens_as_text_and_stands_behind_the_terminal() {
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    let words = lines("same words", 3);
    host.add_segments(uid(1), &record(HOST, uid(1), start, 1000, 30, &words));
    // The record has them a little later than the screen.
    let times = (start.plus(300), 1000, 30);
    let made = record_as(Origin::ClaudeRecord, HOST, uid(2), times, &words);
    host.add_segments(uid(2), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let found = answer(&recordings, "same words", 1);
    let hits: Vec<_> = found
        .hits
        .iter()
        .map(|hit| (hit.uid, hit.replayable, hit.text.to_string()))
        .collect();
    let expected: Vec<_> = words
        .iter()
        .rev()
        .flat_map(|text| [(uid(1), true, text.clone()), (uid(2), false, text.clone())])
        .collect();
    assert_eq!(hits, expected);
    let player = recordings.player(uid(2));
    let text = crate::recordings::play::Stage::Text(Origin::ClaudeRecord);
    until("it says that it is text", || player.stage() == text);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(player.stage(), text);
    let pages = recordings.pages(uid(2));
    until("it opens as text", || {
        pages
            .page()
            .is_some_and(|page| page.lines.len() == 3 && page.origin == Origin::ClaudeRecord)
    });
}

#[test]
fn a_scope_leaves_out_other_hosts_and_older_text() {
    let (host, other) = (Host::new(HOST, NOW), Host::new(HostId([8; 16]), NOW));
    let start = Moment(NOW.0 - HOUR);
    for (host, number) in [(&host, 1), (&other, 2)] {
        let made = record(host.id, uid(number), start, 1000, 10, &lines("alpha", 40));
        host.add_segments(uid(number), &made);
    }
    let pad = Pad::new(&[(TARGET, &host), ("me@other", &other)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET, "me@other"]);
    let count = |scope: Scope, generation| {
        recordings.search_in("alpha", scope, generation);
        until("the search is over", || {
            let found = recordings.found();
            found.is_some_and(|found| found.generation == generation && found.complete)
        });
        some(recordings.found()).hits.len()
    };
    let target = Some("me@other".into());
    let from = Some(start.plus(25_000));
    assert_eq!(count(Scope::default(), 1), 80);
    let one = Scope {
        target: target.clone(),
        from: None,
    };
    assert_eq!(count(one, 2), 40);
    let newest = count(Scope { target, from }, 3);
    // Lines stay on the screen for a while after they came.
    assert!((16..40).contains(&newest), "{newest}");
    let nobody = Scope {
        target: Some("me@nobody".into()),
        from: None,
    };
    assert_eq!(count(nobody, 4), 0);
}

#[test]
fn the_queries_used_last_are_kept_sealed() {
    let pad = Pad::new(&[]);
    let recordings = pad.start();
    until("the store is open", || {
        recordings.state().shelf == crate::recordings::state::Shelf::Open
    });
    for query in ["one", " two ", "", "one"] {
        recordings.remember(query);
    }
    assert_eq!(*recordings.recent(), ["one", "two"]);
    until("they are written down", || {
        pad.folder
            .files()
            .keys()
            .any(|name| name.ends_with("recent"))
    });
    end(recordings);
    let recordings = pad.start();
    until("they are read", || recordings.recent().len() == 2);
    (0..50).for_each(|number| recordings.remember(&format!("query {number}")));
    assert_eq!(recordings.recent().len(), 20);
    assert_eq!(recordings.recent()[0], "query 49");
}

#[test]
fn a_query_waits_for_the_store_to_open() {
    use crate::recordings::store::vault::Refused;
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    let made = record(HOST, uid(1), start, 1000, 30, &lines("alpha", 30));
    host.add_segments(uid(1), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    end(recordings);
    *lock(&pad.vault.refuses) = Some(Refused::Locked);
    let recordings = pad.start();
    recordings.search("alpha", 1);
    std::thread::sleep(Duration::from_millis(100));
    assert!(recordings.found().is_none());
    *lock(&pad.vault.refuses) = None;
    until("it is answered", || {
        recordings
            .found()
            .is_some_and(|found| found.complete && found.hits.len() == 30)
    });
}

#[test]
fn a_forgotten_terminal_is_found_no_more() {
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    host.add_segments(
        uid(1),
        &record(HOST, uid(1), start, 1000, 30, &lines("alpha", 30)),
    );
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    assert_eq!(answer(&recordings, "alpha", 1).hits.len(), 30);
    recordings.control(TARGET, uid(1), Action::Forget);
    until("it is forgotten", || {
        recordings.state().hosts[0]
            .terminals
            .iter()
            .all(|one| one.forgotten)
    });
    assert!(answer(&recordings, "alpha", 2).hits.is_empty());
}

#[test]
fn what_counts_for_nothing_is_answered_at_once() {
    let pad = Pad::new(&[]);
    let recordings = pad.start();
    for (generation, typed) in (1..).zip(["|", " ", "│ >", "　"]) {
        recordings.search(typed, generation);
        let found = some(recordings.found());
        assert!(found.generation == generation && found.complete && found.hits.is_empty());
    }
    // An empty query only ends the one before.
    recordings.search("", 9);
    assert_eq!(some(recordings.found()).generation, 4);
}
