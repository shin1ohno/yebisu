use super::*;
use crate::recordings::{
    Host as Saved, Recordings, Run,
    state::Sync,
    test_support::{HOST, Host, Pad, TARGET, end, lines, ok, record, some, uid, until},
};
use yebisu_recall::{
    model::{Moment, Place},
    report::{By, Evidence, Fact, Lane, NamedBy, Span, State, Statement, Supervisor},
    sync::Action,
};

const NOW: Moment = Moment(3_600_000_000);
const START: Moment = Moment(NOW.0 - 3_600_000);

fn row(number: u8, outcome: Outcome, facts: &[u8]) -> Row {
    let fact = |of: &u8| Statement {
        fact: Fact::Exited { code: 1 },
        evidence: Evidence {
            place: Place {
                uid: uid(*of),
                at: START.plus(9000),
                seq: 9,
            },
            quote: format!("secret{of}"),
            by: By::Screen,
        },
    };
    Row {
        outcome,
        uid: uid(number),
        task: format!("task{number}"),
        named_by: NamedBy::Title,
        terminal: format!("terminal{number}"),
        program: String::new(),
        under: (number > 1).then_some(uid(1)),
        from: START,
        until: NOW,
        not_before: None,
        unknown_since: None,
        commits: 2,
        pull_requests: 0,
        facts: facts.iter().map(fact).collect(),
    }
}

/// Terminal 1 watches over 2 and 3.
fn report() -> Report {
    let lane = |number: u8| Lane {
        uid: uid(number),
        terminal: format!("terminal{number}"),
        host: "host".into(),
        under: (number > 1).then_some(uid(1)),
        spans: vec![Span(State::Working, START, NOW)],
    };
    Report {
        version: 1,
        from: START,
        to: NOW,
        counts: Counts {
            terminals: 3,
            unwatched: 1,
            failed: 1,
            finished: 1,
            commits: 6,
            ..Counts::default()
        },
        rows: vec![
            row(1, Outcome::Unwatched, &[1, 2]),
            row(2, Outcome::Failed, &[2]),
            row(3, Outcome::Finished, &[3]),
        ],
        lanes: [1, 2, 3].map(lane).into(),
        supervisors: vec![Supervisor {
            uid: uid(1),
            terminal: "terminal1".into(),
            helpers: vec![uid(2), uid(3)],
            counts: Counts::default(),
            last_shown: None,
        }],
        ..Report::default()
    }
}

fn says(report: &Report, words: &str) -> bool {
    ok(serde_json::to_string(report)).contains(words)
}

#[test]
fn a_report_without_a_terminal_says_nothing_of_it() {
    let whole = report();
    assert!(without(&whole, &BTreeSet::new()).is_none());
    assert!(without(&whole, &[uid(9)].into()).is_none());

    let rest = some(without(&whole, &[uid(2)].into()));
    for words in ["secret2", "task2", "terminal2", &uid(2).to_string()] {
        assert!(says(&whole, words) && !says(&rest, words), "{words}");
    }
    let counts = rest.counts;
    assert_eq!((counts.terminals, counts.failed), (2, 0));
    assert_eq!(
        (counts.unwatched, counts.finished, counts.commits),
        (1, 1, 4)
    );
    assert_eq!((rest.rows.len(), rest.rows[0].facts.len()), (2, 1));

    // The one that watched is gone: the others stand on their own.
    let rest = some(without(&whole, &[uid(1)].into()));
    assert!(rest.supervisors.is_empty());
    assert!(rest.rows.iter().all(|row| row.under.is_none()));
    assert!(rest.lanes.iter().all(|lane| lane.under.is_none()));

    // A task of which nothing can be shown is no task.
    let mut whole = report();
    whole.rows[2].facts[0].evidence.place.uid = uid(2);
    let rest = some(without(&whole, &[uid(2)].into()));
    assert_eq!((rest.rows.len(), rest.counts.finished), (1, 0));
}

fn saved() -> Saved {
    Saved {
        target: TARGET.into(),
        name: "host".into(),
    }
}

fn go(recordings: &mut Recordings) {
    recordings.reconcile(&[saved()], Some(TARGET), Run::On);
    until("all is here", || {
        let state = recordings.state();
        let mut hosts = state.hosts.iter();
        hosts.any(|one| one.sync == Sync::UpToDate) && recordings.report().is_some()
    });
}

fn shows(recordings: &Recordings, words: &str) -> bool {
    recordings.report().is_some_and(|night| {
        says(&night.joined, words) || {
            let mut hosts = night.hosts.iter().filter_map(|host| host.report.as_ref());
            hosts.any(|report| says(report, words))
        }
    })
}

/// A host whose last report is older than the wish to forget.
fn host() -> Arc<Host> {
    let host = Host::new(HOST, NOW);
    for number in 1..=3 {
        let words = lines("alpha", 20);
        host.add_segments(
            uid(number),
            &record(HOST, uid(number), START, 1000, 20, &words),
        );
    }
    host.set_report(ok(serde_json::to_value(report())));
    host
}

#[test]
fn forgetting_takes_the_quotes_out_of_the_report_on_the_screen_and_on_the_disk() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    until("the report is shown", || shows(&recordings, "secret2"));
    // The host answers with the report it made before.
    recordings.control(TARGET, uid(2), Action::Forget);
    until("the quotes are gone", || !shows(&recordings, "secret2"));
    assert!(shows(&recordings, "secret3"));
    let store = some(recordings.shared.store());
    until("they are gone from the disk", || {
        let (_, json) = ok(store.load_report(HOST));
        !String::from_utf8_lossy(&json).contains("secret2")
    });
    // The host may have sent it again in the meantime.
    until("the screen has the report that is on the disk", || {
        let (at, _) = ok(store.load_report(HOST));
        let night = some(recordings.report());
        night.hosts[0].received_at == Some(at)
    });
    let (at, _) = ok(store.load_report(HOST));
    drop(store);
    end(recordings);

    // An app that ended before the report was written does it when it starts.
    let recordings = pad.start();
    until("the store is open", || recordings.shared.store().is_some());
    let store = some(recordings.shared.store());
    ok(store.save_report(HOST, at, &ok(serde_json::to_vec(&report()))));
    drop(store);
    end(recordings);
    // Without a host that would send another one.
    lock(&pad.net.hosts).clear();
    let mut recordings = pad.start();
    recordings.reconcile(&[saved()], Some(TARGET), Run::On);
    until("the last report is shown", || recordings.report().is_some());
    assert!(shows(&recordings, "secret3") && !shows(&recordings, "secret2"));
    let (_, json) = ok(some(recordings.shared.store()).load_report(HOST));
    assert!(!String::from_utf8_lossy(&json).contains("secret2"));
}

#[test]
fn a_new_report_is_asked_for_after_forgetting() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    let mut newer = some(without(&report(), &[uid(2)].into()));
    newer.counts.commits = 77;
    host.set_report(ok(serde_json::to_value(newer)));
    recordings.control(TARGET, uid(2), Action::Forget);
    until("the host's own words are here", || {
        let night = recordings.report();
        night.is_some_and(|night| night.joined.counts.commits == 77)
    });
}

#[test]
fn a_host_without_a_newer_report_leaves_the_one_that_is_here() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    until("the report is shown", || shows(&recordings, "secret2"));
    host.set_no_report();
    recordings.control(TARGET, uid(2), Action::Forget);
    until("the quotes are gone", || !shows(&recordings, "secret2"));
    assert!(shows(&recordings, "secret3"));
}

#[test]
fn a_host_that_lost_its_list_may_have_forgotten_what_it_does_not_name() {
    let host = host();
    let texts = [1, 2, 3].map(|number| {
        let words = lines("alpha", 20);
        crate::recordings::test_support::text_of(&record(
            HOST,
            uid(number),
            START,
            1000,
            20,
            &words,
        ))
    });
    host.index(&texts, &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    until("the report is shown", || shows(&recordings, "secret2"));
    recordings.reconcile(&[saved()], Some(TARGET), Run::Off);
    until("no line is open", || recordings.is_resting());
    host.forget(uid(2));
    host.begin_anew();
    host.set_no_report();
    recordings.reconcile(&[saved()], Some(TARGET), Run::On);
    let store = some(recordings.shared.store());
    until("its replay is gone", || {
        let has =
            |shelf: &crate::recordings::store::Shelf| shelf.catalog.terminals.contains_key(&uid(2));
        store.with(HOST, has) == Some(false)
    });
    until("its quotes are gone", || !shows(&recordings, "secret2"));
    assert!(shows(&recordings, "secret3"));
    let (_, json) = ok(store.load_report(HOST));
    assert!(!String::from_utf8_lossy(&json).contains("secret2"));
    let key = uid(2).to_string();
    until("its key is gone", || {
        pad.folder.files().keys().all(|name| !name.contains(&key))
    });
    until("its name is gone", || {
        store.with(HOST, |shelf| shelf.catalog.card(uid(2)).is_none()) == Some(true)
    });
    assert!(store.with(HOST, |shelf| shelf.catalog.card(uid(3)).is_some()) == Some(true));
}
