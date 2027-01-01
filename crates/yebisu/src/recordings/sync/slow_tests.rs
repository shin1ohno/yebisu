//! Hosts that take long, lines that are slow, and who has to wait for them.
use super::tests::{HOUR, NOW, add_text, go, host, index, is, saved, state, synced};
use crate::recordings::{
    Recordings, Run,
    shared::lock,
    state::{Step, Sync},
    test_support::{Host, Pad, TARGET, ok, some, store_of, text_file, uid, until},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::{HostId, Moment},
    report::Report,
    sync::{Action, Ask, FileName, MAX_GET},
};

/// A host that takes `long` for its report.
fn slow(long: Duration) -> Arc<Host> {
    let host = host();
    host.set_report(ok(serde_json::to_value(Report {
        version: 1,
        from: Moment(1),
        to: NOW,
        ..Report::default()
    })));
    *lock(&host.report_takes) = long;
    host
}

fn asked_for_reports(host: &Host) -> usize {
    host.count(|ask| matches!(ask, Ask::Report { .. }))
}

#[test]
fn a_report_that_takes_long_comes_after_all_else() {
    let host = slow(Duration::from_millis(900));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.patience = [200, 20_000, 0].map(Duration::from_millis);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    assert!(recordings.report().is_none(), "all else is here before");
    let has_report = |recordings: &Recordings| {
        let night = recordings.report();
        night.is_some_and(|night| night.hosts.iter().any(|one| one.report.is_some()))
    };
    until("the report is here too", || has_report(&recordings));
    assert_eq!(asked_for_reports(&host), 2);
    // A new period is asked for in the same way, and without a new line.
    let dials = lock(&pad.net.dials).len();
    recordings.request_report(Moment(5), NOW);
    until("the other period is answered", || {
        asked_for_reports(&host) == 3
            && recordings
                .report()
                .is_some_and(|night| night.hosts.iter().all(|one| !one.asking))
    });
    assert_eq!(lock(&pad.net.dials).len(), dials);
}

#[test]
fn an_opened_recording_does_not_wait_for_a_slow_report() {
    let host = slow(Duration::from_secs(4));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.patience = [100, 20_000, 1500].map(Duration::from_millis);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    until("the report is asked for again", || {
        asked_for_reports(&host) == 2
    });
    let began = Instant::now();
    recordings.control(TARGET, uid(1), Action::Pause);
    until("the wish is granted", || {
        let state = state(&recordings, TARGET);
        let mut shown = state.iter().flat_map(|one| one.terminals.iter());
        shown.any(|one| {
            one.control
                .is_some_and(|control| control.step == Step::Done)
        })
    });
    let took = began.elapsed();
    assert!(took < Duration::from_secs(3), "{took:?}");
    // The host may still be at it: it is not asked again at once.
    std::thread::sleep(Duration::from_millis(1000).saturating_sub(took));
    assert_eq!(asked_for_reports(&host), 2);
    until("it is asked after a pause", || {
        asked_for_reports(&host) == 3
    });
}

#[test]
fn a_report_that_never_comes_is_not_asked_for_for_ever() {
    let host = slow(Duration::from_millis(700));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.patience = [100, 200, 0].map(Duration::from_millis);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("it was asked for twice", || asked_for_reports(&host) == 2);
    std::thread::sleep(Duration::from_millis(1500));
    synced(&recordings);
    assert_eq!(asked_for_reports(&host), 2);
    recordings.request_report(Moment(5), NOW);
    until("the owner asks", || asked_for_reports(&host) == 3);
    until("the screen no longer waits", || {
        let night = recordings.report();
        night.is_none_or(|night| night.hosts.iter().all(|one| !one.asking))
    });
}

fn has_report(recordings: &Recordings) -> bool {
    let night = recordings.report();
    night.is_some_and(|night| night.hosts.iter().any(|one| one.report.is_some()))
}

/// The files asked for, in order, and the looks at the list as `None`.
fn asked_for(host: &Host) -> Vec<Option<FileName>> {
    let asked = lock(&host.asked);
    let files = asked.iter().filter_map(|ask| match ask {
        Ask::Get { name, .. } => Some(Some(name.clone())),
        Ask::List { .. } => Some(None),
        _ => None,
    });
    files.collect()
}

#[test]
fn a_report_that_ends_the_line_does_not_keep_the_rest_away() {
    let host = slow(Duration::ZERO);
    // The process that makes it dies each time.
    *lock(&host.twist) = Some(Box::new(|ask, answer| {
        (!matches!(ask, Ask::Report { .. })).then_some(answer)
    }));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.patience = [400, 20_000, 200].map(Duration::from_millis);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    // A line can end for other reasons too, so it is tried again, and given up.
    until("the report is given up", || asked_for_reports(&host) == 4);
    std::thread::sleep(Duration::from_millis(1500));
    synced(&recordings);
    assert_eq!(asked_for_reports(&host), 4);
    // The owner asks, and the host is well again.
    *lock(&host.twist) = None;
    recordings.request_report(Moment(5), NOW);
    until("the report is here", || has_report(&recordings));
}

#[test]
fn a_line_that_broke_once_costs_no_report() {
    let host = slow(Duration::ZERO);
    let first = std::sync::atomic::AtomicBool::new(true);
    *lock(&host.twist) = Some(Box::new(move |ask, answer| {
        let breaks = matches!(ask, Ask::Report { .. }) && first.swap(false, Ordering::AcqRel);
        (!breaks).then_some(answer)
    }));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.patience = [800, 60_000, 60_000].map(Duration::from_millis);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("the report is here", || has_report(&recordings));
    assert_eq!(asked_for_reports(&host), 2);
}

#[test]
fn coming_back_to_the_app_does_not_ask_for_a_slow_report_again() {
    let host = slow(Duration::from_secs(4));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.patience = [
        Duration::from_millis(200),
        Duration::from_secs(60),
        Duration::from_secs(60),
    ];
    let mut recordings = pad.start();
    let on = |recordings: &mut Recordings, run| {
        recordings.reconcile(&saved(&[TARGET]), Some(TARGET), run);
    };
    on(&mut recordings, Run::On);
    until("it is asked for with patience", || {
        asked_for_reports(&host) == 2
    });
    for _ in 0..5 {
        on(&mut recordings, Run::Off);
        until("no line is open", || recordings.is_resting());
        let lists = asked_for(&host).len();
        on(&mut recordings, Run::On);
        until("the host is asked for the rest", || {
            asked_for(&host).len() > lists
        });
        synced(&recordings);
    }
    assert_eq!(asked_for_reports(&host), 2);
    // Neither is one that came asked for again at once.
    recordings.request_report(Moment(5), NOW);
    until("the owner has it", || has_report(&recordings));
    let count = asked_for_reports(&host);
    for _ in 0..2 {
        on(&mut recordings, Run::Off);
        until("no line is open", || recordings.is_resting());
        on(&mut recordings, Run::On);
        synced(&recordings);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(asked_for_reports(&host), count);
}

#[test]
fn the_selected_host_does_not_wait_for_the_reports_of_others() {
    let hosts: Vec<_> = (1..=3)
        .map(|n| {
            let host = Host::new(HostId([n; 16]), NOW);
            add_text(&host, 1, 10, Moment(5), NOW);
            host.set_report(serde_json::json!({"version": 1, "from": 5, "to": 9}));
            host
        })
        .collect();
    for host in &hosts[..2] {
        *lock(&host.report_takes) = Duration::from_secs(15);
    }
    let mut pad = Pad::new(&[("a", &hosts[0]), ("b", &hosts[1]), ("c", &hosts[2])]);
    pad.patience = [
        Duration::from_millis(200),
        Duration::from_secs(60),
        Duration::from_secs(60),
    ];
    let mut recordings = pad.start();
    recordings.reconcile(&saved(&["a", "b"]), Some("a"), Run::On);
    until("both have been asked for theirs", || {
        hosts[..2].iter().all(|host| asked_for_reports(host) >= 1)
            && hosts[..2].iter().any(|host| asked_for_reports(host) == 2)
    });
    let dialled = |target: &str| {
        lock(&pad.net.dials)
            .iter()
            .filter(|one| *one == target)
            .count()
    };
    let began = Instant::now();
    recordings.reconcile(&saved(&["a", "b", "c"]), Some("c"), Run::On);
    until("the selected one is dialled", || dialled("c") == 1);
    // A worker that waits for a report gives way after 3 seconds (GRACE); the
    // reports themselves take 15.
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn a_late_report_gives_way_when_the_other_worker_is_stuck() {
    let slow = slow(Duration::from_secs(40));
    let silent = Host::new(HostId([2; 16]), NOW);
    *lock(&silent.twist) = Some(Box::new(|_, answer| {
        std::thread::sleep(Duration::from_secs(40));
        Some(answer)
    }));
    let other = Host::new(HostId([3; 16]), NOW);
    let mut pad = Pad::new(&[("slow", &slow), ("silent", &silent), ("other", &other)]);
    pad.patience = [
        Duration::from_millis(200),
        Duration::from_secs(60),
        Duration::from_secs(60),
    ];
    let mut recordings = pad.start();
    recordings.reconcile(&saved(&["slow", "silent"]), Some("slow"), Run::On);
    let dialled = |target: &str| lock(&pad.net.dials).iter().any(|one| one == target);
    until("both workers wait", || {
        let late = recordings.shared.plan(|plan| plan.late.clone());
        late.as_deref() == Some("slow") && dialled("silent")
    });
    let began = Instant::now();
    let all = saved(&["slow", "silent", "other"]);
    recordings.reconcile(&all, Some("other"), Run::On);
    until("the selected one is dialled", || dialled("other"));
    let took = began.elapsed();
    assert!(took < Duration::from_secs(8), "{took:?}");
}

#[test]
fn a_long_file_does_not_hold_up_the_selected_host() {
    let long = |n: u8| {
        let host = Host::new(HostId([n; 16]), NOW);
        let bytes = text_file(9, 14 * MAX_GET as usize, NOW, NOW.plus(1));
        host.add(index(9), bytes, NOW, NOW.plus(1));
        *lock(&host.twist) = Some(Box::new(|ask, answer| {
            if matches!(ask, Ask::Get { .. }) {
                std::thread::sleep(Duration::from_millis(400));
            }
            Some(answer)
        }));
        host
    };
    let (a, b, c) = (long(1), long(2), host());
    let pad = Pad::new(&[("a", &a), ("b", &b), (TARGET, &c)]);
    let mut recordings = pad.start();
    let gets = |host: &Host| host.count(|ask| matches!(ask, Ask::Get { .. }));
    recordings.reconcile(&saved(&["a", "b"]), Some("a"), Run::On);
    until("both are at it", || gets(&a) > 0 && gets(&b) > 0);
    recordings.reconcile(&saved(&["a", "b", TARGET]), Some(TARGET), Run::On);
    let began = Instant::now();
    until("the selected one is synced", || {
        is(&recordings, TARGET, &Sync::UpToDate)
    });
    assert!(gets(&a).max(gets(&b)) < 14, "{:?}", began.elapsed());
    // What was fetched of the file is not fetched again.
    until("all is here", || {
        is(&recordings, "a", &Sync::UpToDate) && is(&recordings, "b", &Sync::UpToDate)
    });
    let count = text_file(9, 14 * MAX_GET as usize, NOW, NOW.plus(1))
        .len()
        .div_ceil(MAX_GET as usize);
    assert_eq!((gets(&a), gets(&b)), (count, count));
}

/// A line that moves so many bytes in a millisecond.
fn narrow(host: &Host, rate: usize) {
    *lock(&host.twist) = Some(Box::new(move |ask, answer| {
        if matches!(ask, Ask::Get { .. }) {
            std::thread::sleep(Duration::from_millis((answer.len() / rate) as u64));
        }
        Some(answer)
    }));
}

#[test]
fn a_terminal_in_use_has_most_of_a_slow_line() {
    let host = Host::new(HostId([7; 16]), NOW);
    let bytes = text_file(9, 14 * MAX_GET as usize, NOW, NOW.plus(1));
    host.add(index(9), bytes, NOW, NOW.plus(1));
    // 5 Mbit/s.
    let rate = 640;
    narrow(&host, rate);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    let bytes = || -> usize {
        let asked = lock(&host.asked);
        let lens = asked.iter().filter_map(|ask| match ask {
            Ask::Get { len, .. } => Some(*len as usize),
            _ => None,
        });
        lens.sum()
    };
    go(&mut recordings, &[TARGET]);
    until("it is being fetched", || bytes() > MAX_GET as usize);
    let measured = |uses: bool| {
        let (before, began) = (bytes(), Instant::now());
        let count = lock(&host.asked).len();
        let mut most = 0;
        while began.elapsed() < Duration::from_secs(4) {
            if uses {
                recordings.note_use();
            }
            std::thread::sleep(Duration::from_millis(33));
            for ask in lock(&host.asked).iter().skip(count) {
                if let Ask::Get { len, .. } = ask {
                    most = most.max(*len as usize / rate);
                }
            }
        }
        let busy = (bytes() - before) / rate;
        (busy as u128 * 100 / began.elapsed().as_millis(), most)
    };
    recordings.note_use();
    std::thread::sleep(Duration::from_millis(1000));
    let (busy, longest) = measured(true);
    println!("the line is busy for {busy}% of the time, {longest} ms at once");
    // A fifth of the time. A pause of fixed length would leave it a third.
    assert!((2..=25).contains(&busy), "{busy}% busy");
    assert!(longest <= 60, "what is typed waits {longest} ms");
    std::thread::sleep(Duration::from_millis(1600));
    let (busy, _) = measured(false);
    assert!(busy > 60, "{busy}% busy while nobody types");
}

#[test]
fn text_that_comes_up_during_a_long_sync_is_fetched_before_the_older() {
    let host = Host::new(HostId([7; 16]), NOW);
    for id in 1..=30 {
        add_text(&host, id, 10, Moment(id), Moment(id * HOUR));
    }
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    *lock(&host.twist) = Some(Box::new(|ask, answer| {
        if matches!(ask, Ask::Get { .. }) {
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(answer)
    }));
    go(&mut recordings, &[TARGET]);
    until("it began", || asked_for(&host).len() > 5);
    add_text(&host, 100, 10, NOW, NOW);
    // What is forgotten is told in the list, which is then read at once.
    recordings.control(TARGET, uid(9), Action::Forget);
    synced(&recordings);
    let asked = asked_for(&host);
    let new = some(asked.iter().position(|one| *one == Some(index(100))));
    let list = some(asked[..new].iter().rposition(Option::is_none));
    assert_eq!(new, list + 1, "{asked:?}");
    assert!(new < asked.len() - 5);
}

#[test]
fn the_list_is_read_while_a_long_file_is_fetched() {
    let host = host();
    let long = text_file(9, 14 * MAX_GET as usize, NOW, NOW.plus(1));
    let count = long.len().div_ceil(MAX_GET as usize);
    host.add(index(9), long, NOW, NOW.plus(1));
    let mut pad = Pad::new(&[(TARGET, &host)]);
    pad.relist = Duration::from_millis(200);
    *lock(&host.twist) = Some(Box::new(|ask, answer| {
        if matches!(ask, Ask::Get { .. }) {
            std::thread::sleep(Duration::from_millis(60));
        }
        Some(answer)
    }));
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("the long file is on its way", || asked_for(&host).len() > 3);
    host.forget(uid(1));
    until("it is gone here", || {
        store_of(&recordings).is_forgotten(uid(1))
    });
    assert!(!store_of(&recordings).holds(host.id, &index(9)));
    synced(&recordings);
    let gets = host.count(|ask| matches!(ask, Ask::Get { name, .. } if *name == index(9)));
    assert_eq!(gets, count, "it went on where it was");
}

#[test]
fn a_list_that_goes_in_circles_is_given_up_at_once() {
    use crate::recordings::state::Why;
    use yebisu_recall::sync::{self, Tell};
    let host = host();
    // It does not know the cursor that it gave a moment ago.
    *lock(&host.twist) = Some(Box::new(|ask, answer| match ask {
        Ask::List { after } => {
            let tell = Tell::Changes {
                changes: vec![],
                next: 2_000,
                more: true,
                reset: after.is_some(),
                named: vec![],
            };
            Some(ok(sync::tell(&tell)))
        }
        _ => Some(answer),
    }));
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("it is given up", || {
        let sync = state(&recordings, TARGET).map(|one| one.sync);
        matches!(
            sync,
            Some(Sync::Waiting {
                why: Why::Damaged,
                ..
            })
        )
    });
    let lists = host.count(|ask| matches!(ask, Ask::List { .. }));
    assert!(lists <= 6, "{lists} looks at the list");
}
