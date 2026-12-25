use super::*;
use crate::recordings::{
    Host as Saved, Recordings, Run,
    shared::lock,
    state::Shelf,
    sync::{
        link::Broken,
        plan::After,
        tests::{NOW, add_text, go, host, index, is, saved, state, synced},
    },
    test_support::{HOST, Host, Pad, ok, some, store_of, uid, until},
};
use std::{sync::Arc, time::Duration};
use yebisu_recall::{model::Moment, sync::Ask};

const ID: HostId = HostId([1; 16]);

fn plan(names: &[&str], selected: &str) -> Plan {
    let mut plan = Plan::default();
    plan.ready = true;
    plan.reconcile(&all(names), Some(selected), Run::On);
    plan
}

fn all(names: &[&str]) -> Vec<Saved> {
    let host = |name: &&str| Saved {
        target: (*name).to_owned(),
        name: (*name).to_owned(),
    };
    names.iter().map(host).collect()
}

/// Dials the host that is due, which must be this one.
fn dials(plan: &mut Plan, target: &str) {
    assert_eq!(ok(plan.next(Instant::now())), target);
}

fn stands_for(plan: &mut Plan, target: &str) -> Option<String> {
    plan.host(target)?.twin().map(str::to_owned)
}

fn wishes(plan: &mut Plan, target: &str) -> Vec<Action> {
    let one = some(plan.host(target));
    one.wishes.iter().map(|(_, action)| *action).collect()
}

#[test]
fn a_name_that_works_takes_over_from_one_that_does_not() {
    let mut plan = plan(&["lan", "vpn", "third"], "lan");
    dials(&mut plan, "lan");
    dials(&mut plan, "vpn");
    assert_eq!(plan.claim("lan", ID), None);
    assert_eq!(plan.claim("vpn", ID).as_deref(), Some("lan"));
    plan.finished("vpn", After::AtOnce, NOW);
    dials(&mut plan, "third");
    assert_eq!(plan.claim("third", ID).as_deref(), Some("lan"));
    plan.finished("third", After::AtOnce, NOW);
    assert_eq!(plan.next(Instant::now()), Err(None));

    // The house is left behind, and what was asked of the machine with it.
    plan.wish("vpn", uid(1), Action::Pause);
    assert_eq!(wishes(&mut plan, "lan"), [Action::Pause]);
    plan.finished("lan", After::Unreachable, NOW);
    dials(&mut plan, "vpn");
    assert_eq!(plan.claim("vpn", ID), None);
    assert_eq!(stands_for(&mut plan, "lan").as_deref(), Some("vpn"));
    assert_eq!(stands_for(&mut plan, "third").as_deref(), Some("vpn"));
    assert_eq!(wishes(&mut plan, "vpn"), [Action::Pause]);
    assert!(wishes(&mut plan, "lan").is_empty());
    // The first one is not dialled as long as the second one works.
    let due = plan.host("lan").and_then(|one| one.due);
    assert_eq!(due, None);

    // And back.
    plan.finished("vpn", After::Unreachable, NOW);
    dials(&mut plan, "lan");
    assert_eq!(plan.claim("lan", ID), None);
    assert_eq!(stands_for(&mut plan, "vpn").as_deref(), Some("lan"));
}

#[test]
fn a_dial_that_takes_long_does_not_hold_up_the_name_that_works() {
    let mut plan = plan(&["lan", "vpn"], "lan");
    plan.know([("lan".to_owned(), ID), ("vpn".to_owned(), ID)].into());
    dials(&mut plan, "lan");
    assert_eq!(plan.claim("lan", ID), None);
    dials(&mut plan, "vpn");
    assert_eq!(plan.claim("vpn", ID).as_deref(), Some("lan"));
    plan.finished("vpn", After::AtOnce, NOW);
    // The iPad goes to sleep and wakes up somewhere else.
    plan.finished("lan", After::AtOnce, NOW);
    plan.reconcile(&all(&["lan", "vpn"]), Some("vpn"), Run::Off);
    plan.reconcile(&all(&["lan", "vpn"]), Some("vpn"), Run::On);
    dials(&mut plan, "vpn");
    dials(&mut plan, "lan");
    assert_eq!(plan.claim("vpn", ID), None);
    // Now the other dial ends as well.
    plan.finished("lan", After::Unreachable, NOW);
    assert_eq!(stands_for(&mut plan, "lan").as_deref(), Some("vpn"));
    assert_eq!(plan.next(Instant::now()), Err(None));
}

#[test]
fn a_name_that_is_another_machine_by_now_is_dialled_once() {
    let mut plan = plan(&["b", "a"], "b");
    plan.know([("a".to_owned(), ID), ("b".to_owned(), ID)].into());
    dials(&mut plan, "b");
    assert_eq!(plan.claim("b", ID), None);
    assert_eq!(stands_for(&mut plan, "a"), None);
    dials(&mut plan, "a");
    assert_eq!(plan.claim("a", HostId([2; 16])), None);
}

#[test]
fn a_host_that_refuses_the_key_says_so_while_another_name_works() {
    let mut plan = plan(&["a", "b"], "a");
    dials(&mut plan, "a");
    assert_eq!(plan.claim("a", ID), None);
    dials(&mut plan, "b");
    assert_eq!(plan.claim("b", ID).as_deref(), Some("a"));
    plan.finished("b", After::AtOnce, NOW);
    plan.finished("a", After::Auth, NOW);
    let sync = some(plan.host("a")).sync.clone();
    let why = Why::Auth;
    assert_eq!(sync, Sync::Waiting { why, until: None });
    dials(&mut plan, "b");
}

#[test]
fn a_wish_is_known_under_every_name_and_goes_by_the_one_that_answers() {
    let mut plan = plan(&["a", "b", "other"], "b");
    plan.know([("a".to_owned(), ID), ("b".to_owned(), ID)].into());
    // Nothing answers yet.
    plan.wish("a", uid(1), Action::Pause);
    dials(&mut plan, "b");
    assert_eq!(plan.claim("b", ID), None);
    assert_eq!(wishes(&mut plan, "b"), [Action::Pause]);
    plan.wish("a", uid(1), Action::Resume);
    assert_eq!(wishes(&mut plan, "b"), [Action::Resume]);
    let step = |plan: &mut Plan, target: &str| {
        let one = some(plan.host(target));
        one.controls.get(&uid(1)).map(|control| control.step)
    };
    // An answer to what is no longer asked changes nothing.
    plan.granted("b", uid(1), Action::Pause);
    let done = |action| Control {
        action,
        step: Step::Done,
    };
    plan.tell("b", uid(1), done(Action::Pause));
    assert_eq!(step(&mut plan, "a"), Some(Step::Asking));
    plan.granted("b", uid(1), Action::Resume);
    plan.tell("b", uid(1), done(Action::Resume));
    assert_eq!(step(&mut plan, "a"), Some(Step::Done));
    assert_eq!(step(&mut plan, "b"), Some(Step::Done));
    assert_eq!(step(&mut plan, "other"), None);
    assert!(wishes(&mut plan, "b").is_empty());
}

const NAMES: [&str; 2] = ["lan", "vpn"];

/// Both names have answered, and the first one is synced.
fn both(pad: &Pad) -> Recordings {
    let mut recordings = pad.start();
    recordings.reconcile(&saved(&["lan"]), Some("lan"), Run::On);
    until("the first is synced", || {
        is(&recordings, "lan", &Sync::UpToDate)
    });
    recordings.reconcile(&saved(&NAMES), Some("lan"), Run::On);
    until("the second is known", || is_twin(&recordings, "vpn"));
    recordings
}

fn is_twin(recordings: &Recordings, target: &str) -> bool {
    let sync = state(recordings, target).map(|one| one.sync);
    matches!(
        sync,
        Some(Sync::Waiting {
            why: Why::SameAs(_),
            ..
        })
    )
}

fn cannot_reach(pad: &Pad, target: &str) {
    lock(&pad.net.hosts).insert(target.into(), Err(Broken::Unreachable));
}

#[test]
fn recordings_stay_as_long_as_one_name_of_their_machine_is_saved() {
    let host = host();
    let pad = Pad::new(&[("lan", &host), ("vpn", &host)]);
    let mut recordings = both(&pad);
    let stored = recordings.state().stored_bytes;
    assert!(stored > 0);
    cannot_reach(&pad, "vpn");
    *lock(&pad.net.saved) = Some(vec!["vpn".into()]);
    recordings.reconcile(&saved(&["vpn"]), Some("vpn"), Run::On);
    until("the other name is tried", || {
        let sync = state(&recordings, "vpn").map(|one| one.sync);
        matches!(sync, Some(Sync::Waiting { until: Some(_), .. }))
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(recordings.state().stored_bytes, stored);
    *lock(&pad.net.saved) = Some(vec![]);
    recordings.reconcile(&saved(&[]), None, Run::On);
    until("the last name is gone", || {
        recordings.state().stored_bytes == 0
    });
}

#[test]
fn away_from_home_the_other_name_goes_on() {
    let host = host();
    let pad = Pad::new(&[("lan", &host), ("vpn", &host)]);
    let mut recordings = both(&pad);
    recordings.reconcile(&saved(&NAMES), Some("lan"), Run::Off);
    until("no line is open", || recordings.is_resting());
    cannot_reach(&pad, "lan");
    add_text(&host, 9, 10, Moment(5), NOW);
    recordings.redial();
    recordings.reconcile(&saved(&NAMES), Some("vpn"), Run::On);
    until("the new file is here", || {
        store_of(&recordings).holds(HOST, &index(9))
    });
    until("the first name rests", || is_twin(&recordings, "lan"));
}

#[test]
fn forgetting_reaches_the_machine_whatever_name_it_is_asked_under() {
    let host = host();
    let pad = Pad::new(&[("lan", &host), ("vpn", &host)]);
    drop(both(&pad));
    cannot_reach(&pad, "lan");
    let mut recordings = pad.start();
    recordings.reconcile(&saved(&NAMES), Some("vpn"), Run::On);
    until("the second name is synced", || {
        is(&recordings, "vpn", &Sync::UpToDate)
    });
    // As the screens do: the first host that has the terminal.
    let seen = recordings.state();
    let shows = |number| {
        let has = |one: &&crate::recordings::state::HostState| {
            one.terminals.iter().any(|one| one.uid == uid(number))
        };
        some(seen.hosts.iter().find(has)).target.clone()
    };
    assert_eq!(shows(1), "lan");
    recordings.control(&shows(1), uid(1), Action::Forget);
    until("it is forgotten", || {
        store_of(&recordings).is_forgotten(uid(1))
    });
    for target in ["lan", "vpn"] {
        until("it is said under both names", || {
            let state = some(state(&recordings, target));
            let one = state.terminals.iter().find(|one| one.uid == uid(1));
            one.is_some_and(|one| {
                one.forgotten && one.control.is_some_and(|one| one.step == Step::Done)
            })
        });
    }
}

fn controls(host: &Host) -> usize {
    host.count(|ask| matches!(ask, Ask::Control { .. }))
}

/// The way to the host and back takes a moment, in which the keeper writes.
fn far(host: &Host) {
    *lock(&host.twist) = Some(Box::new(|ask, answer| {
        if !matches!(ask, Ask::Get { .. }) {
            std::thread::sleep(Duration::from_millis(40));
        }
        Some(answer)
    }));
}

#[test]
fn what_the_host_answered_is_never_asked_again() {
    const TARGET: &str = crate::recordings::test_support::TARGET;
    let host = host();
    far(&host);
    let pad = Pad::new(&[(TARGET, &host)]);
    for round in 0..6 {
        let mut recordings = pad.start();
        go(&mut recordings, &[TARGET]);
        synced(&recordings);
        lock(&host.asked).clear();
        recordings.control(TARGET, uid(1), Action::Pause);
        until("it is paused", || {
            let state = some(state(&recordings, TARGET));
            let mut controls = state.terminals.iter().filter_map(|one| one.control);
            controls.any(|control| control.step == Step::Done)
        });
        std::thread::sleep(Duration::from_millis(20 * round));
        // Somebody lets it go on at the host, and pauses another one there. The
        // app comes back, or is started again.
        *lock(&host.paused) = [uid(2)].into();
        if round % 2 == 0 {
            crate::recordings::test_support::end(recordings);
            recordings = pad.start();
        } else {
            recordings.reconcile(&saved(&[TARGET]), Some(TARGET), Run::Off);
            until("no line is open", || recordings.is_resting());
        }
        lock(&host.asked).clear();
        go(&mut recordings, &[TARGET]);
        until("the host is asked for the rest", || {
            host.count(|ask| matches!(ask, Ask::List { .. })) > 0
        });
        synced(&recordings);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(controls(&host), 0, "round {round}");
        assert_eq!(*lock(&host.paused), [uid(2)].into());
    }
}

#[test]
fn an_answer_counts_when_the_line_ends_right_after_it() {
    const TARGET: &str = crate::recordings::test_support::TARGET;
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    let answered = std::sync::atomic::AtomicBool::new(false);
    *lock(&host.twist) = Some(Box::new(move |ask, answer| {
        use std::sync::atomic::Ordering;
        let ends = answered.load(Ordering::Acquire);
        if matches!(ask, Ask::Control { .. }) {
            answered.store(true, Ordering::Release);
        }
        if ends && matches!(ask, Ask::Hello { .. }) {
            answered.store(false, Ordering::Release);
        }
        (!ends).then_some(answer)
    }));
    recordings.control(TARGET, uid(1), Action::Pause);
    until("it is paused", || lock(&host.paused).contains(&uid(1)));
    until("a new line is made", || lock(&pad.net.dials).len() == 2);
    synced(&recordings);
    assert_eq!(controls(&host), 1);
}

#[test]
fn a_wish_is_written_down_once_the_disk_has_room_again() {
    const TARGET: &str = crate::recordings::test_support::TARGET;
    use crate::recordings::test_support::Mortal;
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    crate::recordings::test_support::end(recordings);
    cannot_reach(&pad, TARGET);
    let disk = Arc::new(Mortal::new(usize::MAX));
    let mut recordings = pad.start_on(Arc::clone(&disk) as Arc<_>);
    go(&mut recordings, &[TARGET]);
    until("the store is open", || {
        recordings.state().shelf == Shelf::Open
            && state(&recordings, TARGET).is_some_and(|one| !one.terminals.is_empty())
    });
    std::thread::sleep(Duration::from_millis(100));
    disk.die_in(0);
    let before = disk.steps.load(std::sync::atomic::Ordering::Acquire);
    recordings.control(TARGET, uid(1), Action::Forget);
    until("the disk refused", || {
        disk.steps.load(std::sync::atomic::Ordering::Acquire) > before
    });
    disk.revive();
    // Nothing else happens: the keeper comes back to it on its own.
    std::thread::sleep(Duration::from_millis(2600));
    let (store, _) = crate::recordings::sync::tests::opened(&pad);
    let wishes = store.with(HOST, |shelf| shelf.catalog.wishes.clone());
    assert_eq!(some(wishes), [(uid(1), Action::Forget)].into());
}
