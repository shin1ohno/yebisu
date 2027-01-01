use super::link::{Broken, command, exited};
use crate::recordings::{
    Host as Saved, Recordings, Run, shared,
    shared::lock,
    state::{HostState, Shelf, Step, Sync, Why},
    store::{self, Store, disk::System},
    test_support::{
        HOST, Host, Mortal, Pad, TARGET, end, lines, ok, record, some, text_file, uid, until,
    },
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use yebisu_recall::{
    model::{HostId, Moment},
    segment::Segment,
    sync::{self, Action, Ask, Change, FileName, Kind, MAX_GET, Refusal, Tell},
};

pub(super) const HOUR: u64 = 3600 * 1000;
pub(super) const NOW: Moment = Moment(1000 * HOUR);
/// Two pieces each.
const OLD_TEXT: usize = 260 << 10;
const NEW_TEXT: usize = 380 << 10;

/// Two terminals of the last night, one of last week, and two index files.
pub(super) fn host() -> Arc<Host> {
    let host = Host::new(HOST, NOW);
    fill(&host);
    host
}

fn fill(host: &Host) {
    let night = Moment(NOW.0 - 3 * HOUR);
    for number in [1, 2] {
        let made = record(host.id, uid(number), night, 1000, 20, &lines("night", 90));
        host.add_segments(uid(number), &made);
    }
    let week = Moment(NOW.0 - 100 * HOUR);
    let made = record(host.id, uid(3), week, 1000, 20, &lines("week", 60));
    host.add_segments(uid(3), &made);
    add_text(host, 1, OLD_TEXT, week, night);
    add_text(host, 2, NEW_TEXT, night, NOW);
}

pub(super) fn index(id: u64) -> FileName {
    FileName::Index { id }
}

pub(super) fn add_text(host: &Host, id: u64, len: usize, from: Moment, to: Moment) {
    host.add(index(id), text_file(id, len, from, to), from, to);
}

pub(super) fn saved(targets: &[&str]) -> Vec<Saved> {
    let one = |target: &&str| Saved {
        target: (*target).to_owned(),
        name: format!("name of {target}"),
    };
    targets.iter().map(one).collect()
}

pub(super) fn go(recordings: &mut Recordings, targets: &[&str]) {
    recordings.reconcile(&saved(targets), targets.first().copied(), Run::On);
}

pub(super) fn state(recordings: &Recordings, target: &str) -> Option<HostState> {
    let state = recordings.state();
    state.hosts.iter().find(|one| one.target == target).cloned()
}

pub(super) fn is(recordings: &Recordings, target: &str, sync: &Sync) -> bool {
    state(recordings, target).is_some_and(|one| one.sync == *sync)
}

pub(super) fn synced(recordings: &Recordings) {
    until("all is here", || is(recordings, TARGET, &Sync::UpToDate));
}

/// The store on the disk, opened by itself, and the files it has.
pub(super) fn opened(pad: &Pad) -> (Store, Vec<FileName>) {
    let root = pad.folder.path().join("recordings");
    let store = Store::open(&root, &*pad.vault, Arc::new(System), store::LIMIT);
    let store = ok(store);
    let names = store.with(HOST, |shelf| {
        let held = shelf.catalog.items().filter(|(_, item)| item.held());
        held.map(|(name, _)| name).collect::<Vec<_>>()
    });
    (store, names.unwrap_or_default())
}

/// What a reader does with files that do not read. Returns how many there were.
fn drop_damaged(pad: &Pad) -> usize {
    let (store, names) = opened(pad);
    let bad = names.iter().filter(|name| {
        let error = store.read(HOST, name).err();
        error.as_ref().is_some_and(store::is_damage)
    });
    bad.map(|name| ok(store.damaged(HOST, name))).count()
}

fn on_disk(pad: &Pad) -> Vec<(FileName, Vec<u8>)> {
    let (store, names) = opened(pad);
    let read = |name: FileName| {
        let bytes = ok(store.read(HOST, &name));
        (name, bytes)
    };
    names.into_iter().map(read).collect()
}

/// All of the host but the terminal of last week.
fn night_and_text(host: &Host) -> Vec<FileName> {
    let old = |name: &FileName| matches!(name, FileName::Segment { uid: of, .. } if *of == uid(3));
    host.names().into_iter().filter(|name| !old(name)).collect()
}

fn names(files: Vec<(FileName, Vec<u8>)>) -> Vec<FileName> {
    let mut names: Vec<_> = files.into_iter().map(|(name, _)| name).collect();
    names.sort();
    names
}

#[test]
fn the_report_the_text_and_the_night_come_in_that_order() {
    let host = host();
    host.set_report(serde_json::json!({"version": 1, "from": 5, "to": 9}));
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    assert!(state(&recordings, TARGET).is_none());
    go(&mut recordings, &[TARGET]);
    synced(&recordings);

    let asked = lock(&host.asked).clone();
    assert!(matches!(asked[0], Ask::Hello { .. }));
    assert!(matches!(asked[1], Ask::Report { .. }));
    let gets: Vec<_> = asked
        .iter()
        .filter_map(|ask| match ask {
            Ask::Get { name, len, .. } => {
                assert!(*len <= MAX_GET);
                Some(name.clone())
            }
            _ => None,
        })
        .collect();
    let first = |name: &FileName| some(gets.iter().position(|got| got == name));
    assert_eq!(first(&index(2)), 0);
    let segments = gets
        .iter()
        .filter(|name| matches!(name, FileName::Segment { .. }));
    let segments: Vec<_> = segments.collect();
    assert!(first(&index(1)) < first(segments[0]));
    // The newest replay first; nothing of last week, which nobody opened.
    assert!(matches!(segments[0], FileName::Segment { index: 4, .. }));
    assert_eq!(segments.len(), 10);

    let seen = some(state(&recordings, TARGET));
    assert_eq!(seen.id, Some(HOST));
    assert!(seen.health.is_some_and(|health| health.recording));
    assert!(seen.last_synced.is_some());
    let named: Vec<_> = seen.terminals.iter().map(|one| one.name.as_str()).collect();
    assert!(named.contains(&"terminal 1") && named.contains(&"terminal 2"));
    let week = some(seen.terminals.iter().find(|one| one.uid == uid(3)));
    assert_eq!((week.stored_bytes, week.name.as_str()), (0, ""));
    assert!(week.offered_bytes > 0);
    let first = &seen.terminals[0];
    assert_eq!(
        (first.address.as_str(), first.program.as_str()),
        ("t2", "agent")
    );

    let night = some(recordings.report());
    assert_eq!((night.from, night.to), (Moment(5), Moment(9)));
    assert!(night.hosts[0].received_at.is_some() && !night.hosts[0].asking);
    end(recordings);
    assert_eq!(names(on_disk(&pad)), night_and_text(&host));

    // Without a connection all of it is there after a start.
    lock(&pad.net.hosts).clear();
    let mut recordings = pad.start();
    until("the store is open", || {
        recordings.state().shelf == Shelf::Open
    });
    go(&mut recordings, &[TARGET]);
    until("the report is read", || recordings.report().is_some());
    let seen = some(state(&recordings, TARGET));
    assert_eq!(seen.terminals.len(), 3);
    assert_eq!(some(recordings.report()).to, Moment(9));
}

#[test]
fn a_kill_after_any_step_costs_nothing_but_time() {
    // Finds out how many steps there are.
    let host = host();
    let changes = |host: &Host| {
        host.gone(&index(1));
        host.forget(uid(2));
        add_text(host, 3, OLD_TEXT, Moment(5), NOW);
    };
    // Merged into a file that is not here yet, the old one stays until it is.
    let merges = |host: &Host| {
        host.gone(&index(3));
        add_text(host, 4, OLD_TEXT, Moment(5), NOW);
    };
    let run = |pad: &Pad, disk: &Arc<Mortal>| {
        let mut recordings = pad.start_on(Arc::clone(disk) as Arc<_>);
        go(&mut recordings, &[TARGET]);
        until("synced or dead", || {
            disk.is_dead() || is(&recordings, TARGET, &Sync::UpToDate)
        });
        end(recordings);
    };
    let pad = Pad::new(&[(TARGET, &host)]);
    let disk = Arc::new(Mortal::new(usize::MAX));
    run(&pad, &disk);
    changes(&host);
    run(&pad, &disk);
    merges(&host);
    run(&pad, &disk);
    let steps = disk.steps.load(Ordering::Acquire);
    assert!(steps > 60, "{steps} steps");
    println!("{steps} steps");

    let healed = AtomicUsize::new(0);
    let kill = |dies_at: usize| {
        let host = self::host();
        let pad = Pad::new(&[(TARGET, &host)]);
        let disk = Arc::new(Mortal::new(dies_at));
        run(&pad, &disk);
        changes(&host);
        run(&pad, &disk);
        merges(&host);
        run(&pad, &disk);
        let left = pad.folder.files();
        // Whatever the kill left, a later run gets to the same end.
        run(&pad, &Arc::new(Mortal::new(usize::MAX)));
        // A piece that was not on the disk yet when the iPad crashed shows when
        // it is read, and comes again.
        if drop_damaged(&pad) > 0 {
            healed.fetch_add(1, Ordering::AcqRel);
            run(&pad, &Arc::new(Mortal::new(usize::MAX)));
        }
        let stored = on_disk(&pad);
        for (name, bytes) in &stored {
            if let FileName::Segment { uid, index } = name {
                let segment = ok(Segment::decode(bytes));
                assert_eq!((segment.head().uid, segment.head().index), (*uid, *index));
            }
        }
        assert_eq!(
            names(stored),
            night_and_text(&host),
            "killed at {dies_at}: {left:?}"
        );
        let files = pad.folder.files();
        let gone = |name: &String| name.contains(&uid(2).to_string()) || name.ends_with("new");
        assert!(!files.keys().any(gone), "killed at {dies_at}: {files:?}");
    };
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let step = next.fetch_add(1, Ordering::AcqRel)
                    && step < steps
                {
                    kill(step);
                }
            });
        }
    });
    assert!(
        healed.into_inner() > 0,
        "no crash lost a piece: the test does not test that"
    );
}

#[test]
fn a_line_cut_at_any_answer_is_taken_up_again() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    // Every line dies after 7 answers, in the middle of the seventh.
    let left = AtomicUsize::new(7);
    *lock(&host.twist) = Some(Box::new(move |ask, answer| {
        if matches!(ask, Ask::Hello { .. }) {
            left.store(7, Ordering::Release);
        }
        let more = left.fetch_sub(1, Ordering::AcqRel) > 1;
        more.then_some(answer)
    }));
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    // It goes on where it was, so a few lines are enough.
    until("all is here", || {
        recordings.retry(TARGET);
        is(&recordings, TARGET, &Sync::UpToDate)
    });
    let dials = lock(&pad.net.dials).len();
    end(recordings);
    assert_eq!(names(on_disk(&pad)), night_and_text(&host));
    assert!((3..20).contains(&dials), "{dials} lines");
}

#[test]
fn hostile_answers_end_the_line_and_store_nothing() {
    let changes = |changes: Vec<Change>, next, more| Tell::Changes {
        changes,
        next,
        more,
        reset: false,
        named: vec![],
    };
    let tell = |tell: &Tell| ok(sync::tell(tell));
    let forged: Vec<Vec<u8>> = vec![
        vec![0xff; 64],
        vec![0; 64],
        ok(sync::frame(Kind::Data, &[1, 2, 3])),
        ok(sync::frame(Kind::Ask, b"{}")),
        ok(sync::frame(Kind::Tell, b"{\"changes\":")),
        ok(sync::frame(Kind::Tell, &vec![b'['; 100_000])),
        // For ever more, and nothing new.
        tell(&changes(vec![], 0, true)),
        tell(&changes(vec![Change::Gone(index(1)); 2_001], 9, false)),
        tell(&Tell::Controlled {
            uid: uid(1),
            action: Action::Forget,
        }),
    ];
    for (number, bytes) in forged.into_iter().enumerate() {
        let host = host();
        let first = AtomicBool::new(true);
        *lock(&host.twist) = Some(Box::new(move |ask, answer| {
            let list = matches!(ask, Ask::List { .. });
            // A cursor from before, so that nothing new is really nothing.
            if list && !first.swap(false, Ordering::AcqRel) {
                return Some(bytes.clone());
            }
            Some(answer)
        }));
        let pad = Pad::new(&[(TARGET, &host)]);
        let mut recordings = pad.start();
        go(&mut recordings, &[TARGET]);
        let why = || match some(state(&recordings, TARGET)).sync {
            Sync::Waiting { why, .. } => Some(why),
            _ => None,
        };
        until("the line is given up", || {
            state(&recordings, TARGET).is_some() && why().is_some()
        });
        assert_eq!(why(), Some(Why::Damaged), "answer {number}");
        assert_eq!(recordings.state().stored_bytes, 0);
    }
}

#[test]
fn files_that_are_not_what_was_announced_are_left_after_three_tries() {
    let host = host();
    *lock(&host.twist) = Some(Box::new(|ask, mut answer| {
        if matches!(ask, Ask::Get { name, offset: 0, .. } if *name == index(1)) {
            answer[9] ^= 1;
        }
        Some(answer)
    }));
    // A segment that says it is another one, with the right digest.
    let made = record(HOST, uid(5), Moment(NOW.0 - HOUR), 10, 9, &lines("x", 9));
    host.add_segments(uid(6), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let damaged = Sync::Waiting {
        why: Why::Damaged,
        until: None,
    };
    until("the rest is here", || is(&recordings, TARGET, &damaged));
    end(recordings);
    let files = names(on_disk(&pad));
    assert!(!files.contains(&index(1)) && files.contains(&index(2)));
    assert!(
        !files
            .iter()
            .any(|name| matches!(name, FileName::Segment { uid: of, .. } if *of == uid(6)))
    );
    let gets =
        host.count(|ask| matches!(ask, Ask::Get { name, offset: 0, .. } if *name == index(1)));
    assert_eq!(gets, 3);
}

#[test]
fn a_segment_that_never_reads_is_not_fetched_for_ever() {
    // Its digest is right, so only a reader finds out.
    let mut state = 1_u64;
    let noise = (0..9000).map(|_| {
        let words = (0..4).map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            format!("{state:016x}")
        });
        words.collect::<String>()
    });
    let noise: Vec<String> = noise.collect();
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - HOUR);
    let mut made = record(HOST, uid(1), start, 100, 9000, &noise);
    assert!(made[0].bytes.len() as u64 > store::PIECE);
    let short = made[0].bytes.len() - 100;
    made[0].bytes.truncate(short);
    host.add_segments(uid(1), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    let player = recordings.player(uid(1));
    go(&mut recordings, &[TARGET]);
    let damaged = Sync::Waiting {
        why: Why::Damaged,
        until: None,
    };
    until("it is given up", || is(&recordings, TARGET, &damaged));
    std::thread::sleep(Duration::from_millis(600));
    let first = |ask: &Ask| matches!(ask, Ask::Get { offset: 0, .. });
    // What it announced came, so the same would come again.
    assert_eq!(host.count(first), 1);
    drop(player);
}

#[test]
fn what_the_host_forgets_is_gone_before_anything_new_is_fetched() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    end(recordings);

    add_text(&host, 3, 10, Moment(5), NOW);
    host.forget(uid(1));
    host.gone(&index(1));
    let folder = pad.folder.path().to_owned();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sees = Arc::clone(&seen);
    *lock(&host.twist) = Some(Box::new(move |ask, answer| {
        if matches!(ask, Ask::Get { .. }) {
            let home = folder.join("recordings").join(HOST.to_string());
            let old = home.join("terminals").join(uid(1).to_string()).exists()
                || home.join("text/1.0").exists();
            lock(&sees).push(old);
        }
        Some(answer)
    }));
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    assert_eq!(*lock(&seen), [false]);
}

#[test]
fn a_recorder_that_was_set_up_anew_costs_only_what_changed() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    end(recordings);

    host.gone(&index(1));
    host.begin_anew();
    lock(&host.asked).clear();
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    assert_eq!(host.count(|ask| matches!(ask, Ask::Get { .. })), 0);
    end(recordings);
    assert_eq!(names(on_disk(&pad)), night_and_text(&host));
}

#[test]
fn the_owner_pauses_and_forgets() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    let step = |recordings: &Recordings, number| {
        let state = state(recordings, TARGET)?;
        let one = state
            .terminals
            .iter()
            .find(|one| one.uid == uid(number))?
            .clone();
        Some((one.control?.step, one.forgotten, one.name))
    };
    recordings.control(TARGET, uid(1), Action::Pause);
    until("it is paused", || {
        step(&recordings, 1).is_some_and(|(step, ..)| step == Step::Done)
    });
    recordings.control(TARGET, uid(1), Action::Forget);
    let name = "terminal 1".to_owned();
    until("it is forgotten", || {
        step(&recordings, 1) == Some((Step::Done, true, name.clone()))
    });
    let left = |pad: &Pad| {
        let files = pad.folder.files();
        files.keys().any(|name| name.contains(&uid(1).to_string()))
    };
    assert!(!left(&pad));

    // A refusal is said, and nothing is deleted for it.
    *lock(&host.twist) = Some(Box::new(|ask, answer| match ask {
        Ask::Control { .. } => Some(ok(sync::tell(&Tell::Refused {
            why: Refusal::Unavailable,
        }))),
        _ => Some(answer),
    }));
    recordings.control(TARGET, uid(2), Action::Forget);
    let refused = Step::Refused(Refusal::Unavailable);
    until("it is refused", || {
        step(&recordings, 2).is_some_and(|(step, forgotten, _)| step == refused && !forgotten)
    });
}

#[test]
fn a_wish_to_forget_outlives_the_app() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    *lock(&host.twist) = Some(Box::new(|_, _| None));
    lock(&pad.net.hosts).insert(TARGET.into(), Err(Broken::Unreachable));
    recordings.redial();
    recordings.control(TARGET, uid(1), Action::Forget);
    let asked = || {
        let store = recordings.shared.store();
        let wishes = store.and_then(|store| store.with(HOST, |shelf| shelf.catalog.wishes.len()));
        wishes == Some(1)
    };
    until("the wish is written down", asked);
    end(recordings);

    *lock(&host.twist) = None;
    lock(&pad.net.hosts).insert(TARGET.into(), Ok(Arc::clone(&host)));
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("the host was asked", || {
        host.count(|ask| {
            matches!(
                ask,
                Ask::Control {
                    action: Action::Forget,
                    ..
                }
            )
        }) == 1
    });
    synced(&recordings);
    end(recordings);
    assert_eq!(names(on_disk(&pad)), night_and_text(&host));
}

#[test]
fn an_opened_recording_comes_before_the_rest() {
    let host = host();
    // Several requests long, and the first file fetched.
    let long = text_file(9, 14 * MAX_GET as usize, NOW, NOW.plus(1));
    let requests = long.len().div_ceil(MAX_GET as usize);
    host.add(index(9), long, NOW, NOW.plus(1));
    // Slow enough that the text is still being fetched.
    *lock(&host.twist) = Some(Box::new(|_, answer| {
        std::thread::sleep(Duration::from_millis(20));
        Some(answer)
    }));
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("text is being fetched", || {
        host.count(|ask| matches!(ask, Ask::Get { .. })) > 0
    });
    let ticket = recordings.shared.change(|plan| plan.open(uid(3)));
    synced(&recordings);
    recordings.shared.change(|plan| plan.close(ticket));
    let asked = lock(&host.asked).clone();
    let place = |wanted: &FileName| {
        let last = asked
            .iter()
            .rposition(|ask| matches!(ask, Ask::Get { name, .. } if name == wanted));
        some(last)
    };
    let week = |index| FileName::Segment { uid: uid(3), index };
    assert!(place(&week(2)) < place(&index(1)));
    // It did not wait for the file that was on its way, which lost nothing.
    assert!(place(&week(2)) < place(&index(9)));
    let gets = host.count(|ask| matches!(ask, Ask::Get { name, .. } if *name == index(9)));
    assert_eq!(gets, requests);
    assert!(place(&week(0)) < place(&index(1)));
}

#[test]
fn the_app_stops_and_goes_on() {
    let host = host();
    *lock(&host.twist) = Some(Box::new(|_, answer| {
        std::thread::sleep(Duration::from_millis(10));
        Some(answer)
    }));
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    let gets = || host.count(|ask| matches!(ask, Ask::Get { .. }));
    go(&mut recordings, &[TARGET]);
    until("something comes", || gets() > 1);
    // Borrowed time: what runs goes on.
    recordings.reconcile(&saved(&[TARGET]), Some(TARGET), Run::Hold);
    let before = gets();
    until("more comes", || gets() > before);
    recordings.reconcile(&saved(&[TARGET]), Some(TARGET), Run::Off);
    until("no line is open", || recordings.is_resting());
    until("the host saw the end", || {
        host.lines.load(Ordering::Acquire) == 0
    });
    let before = gets();
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(gets(), before);
    assert!(is(&recordings, TARGET, &Sync::Off));
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    assert_eq!(lock(&pad.net.dials).len(), 2);
}

#[test]
fn a_changed_key_ends_the_line_and_makes_a_new_one() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    pad.net.revision.fetch_add(1, Ordering::AcqRel);
    until("a new line is made", || lock(&pad.net.dials).len() == 2);
    recordings.redial();
    until("and another", || lock(&pad.net.dials).len() == 3);
}

#[test]
fn every_way_not_to_connect_is_told_apart() {
    for (broken, sync) in [
        (Broken::NotInstalled, Sync::NotInstalled),
        (
            Broken::Auth,
            Sync::Waiting {
                why: Why::Auth,
                until: None,
            },
        ),
        (
            Broken::Untrusted,
            Sync::Waiting {
                why: Why::Untrusted,
                until: None,
            },
        ),
    ] {
        let pad = Pad::new(&[]);
        lock(&pad.net.hosts).insert(TARGET.into(), Err(broken));
        let mut recordings = pad.start();
        go(&mut recordings, &[TARGET]);
        until("it is said", || is(&recordings, TARGET, &sync));
        assert_eq!(lock(&pad.net.dials).len(), 1);
        recordings.retry(TARGET);
        until("it is tried again", || lock(&pad.net.dials).len() == 2);
    }
    assert_eq!(exited(Some(127)), Broken::NotInstalled);
    assert_eq!(exited(Some(1)), Broken::Unreachable);
    assert_eq!(exited(None), Broken::Unreachable);
}

#[test]
fn a_removed_host_leaves_nothing_and_a_failed_look_at_the_list_removes_nothing() {
    let (host, other) = (host(), Host::new(HostId([8; 16]), NOW));
    fill(&other);
    let pad = Pad::new(&[(TARGET, &host), ("me@other", &other)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET, "me@other"]);
    synced(&recordings);
    until("the other too", || {
        is(&recordings, "me@other", &Sync::UpToDate)
    });
    let here = |id: HostId| {
        let files = pad.folder.files();
        files.keys().any(|name| name.contains(&id.to_string()))
    };
    // The app's list is empty because its file did not read.
    *lock(&pad.net.saved) = None;
    recordings.reconcile(&[], None, Run::On);
    until("the lines are closed", || recordings.is_resting());
    std::thread::sleep(Duration::from_millis(100));
    assert!(here(HOST) && here(other.id));

    *lock(&pad.net.saved) = Some(vec![TARGET.into()]);
    go(&mut recordings, &[TARGET]);
    until("the other is gone", || !here(other.id));
    synced(&recordings);
    assert!(here(HOST));
}

#[test]
fn the_same_machine_under_two_names_is_synced_once() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host), ("me@alias", &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET, "me@alias"]);
    let done = |one: &HostState| one.sync == Sync::UpToDate;
    let same = |one: &HostState| {
        matches!(
            &one.sync,
            Sync::Waiting {
                why: Why::SameAs(_),
                until: None
            }
        )
    };
    until("one is synced and one is the same", || {
        let hosts = &recordings.state().hosts;
        hosts.iter().filter(|one| done(one)).count() == 1
            && hosts.iter().filter(|one| same(one)).count() == 1
    });
}

#[test]
fn more_hosts_than_workers_all_get_their_turn() {
    let hosts: Vec<_> = (0..5).map(|n| Host::new(HostId([n; 16]), NOW)).collect();
    hosts.iter().for_each(|host| fill(host));
    let targets = ["h0", "h1", "h2", "h3", "h4"];
    let pairs: Vec<_> = targets.iter().copied().zip(&hosts).collect();
    let pad = Pad::new(&pairs);
    let mut recordings = pad.start();
    go(&mut recordings, &targets);
    let most = std::cell::Cell::new(0);
    until("all are synced", || {
        let open = hosts.iter().map(|host| host.lines.load(Ordering::Acquire));
        most.set(most.get().max(open.sum::<usize>()));
        targets
            .iter()
            .all(|target| is(&recordings, target, &Sync::UpToDate))
    });
    // One may be closing while the next one opens.
    assert!(most.get() <= super::WORKERS + 1, "{} lines", most.get());
}

#[test]
fn a_locked_ipad_waits_and_a_lost_key_asks_the_owner() {
    use crate::recordings::store::vault::Refused;
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    *lock(&pad.vault.refuses) = Some(Refused::Locked);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("it is locked", || is(&recordings, TARGET, &Sync::Locked));
    assert!(lock(&pad.net.dials).is_empty());
    *lock(&pad.vault.refuses) = None;
    synced(&recordings);
    end(recordings);

    *lock(&pad.vault.key) = None;
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    until("the key is lost", || {
        recordings.state().shelf == Shelf::KeyLost
    });
    recordings.start_over();
    synced(&recordings);
    assert!(lock(&pad.vault.key).is_some());
}

#[test]
fn a_full_ipad_keeps_the_newest() {
    let host = host();
    let mut pad = Pad::new(&[(TARGET, &host)]);
    // The newer index file, and little more.
    let newer = text_file(2, NEW_TEXT, Moment(NOW.0 - 3 * HOUR), NOW).len();
    pad.limit = newer as u64 + 2_500;
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let full = Sync::Waiting {
        why: Why::Full,
        until: None,
    };
    until("it is full", || is(&recordings, TARGET, &full));
    assert!(recordings.state().stored_bytes <= pad.limit);
    end(recordings);
    let files = names(on_disk(&pad));
    assert!(files.contains(&index(2)) && !files.contains(&index(1)));
}

#[test]
fn the_command_finds_the_recorder_in_a_bare_shell() {
    let run = |home: &std::path::Path| {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &command()])
            .env_clear()
            .env("HOME", home)
            .output();
        ok(output)
    };
    let folder = crate::recordings::test_support::Folder::new();
    assert_eq!(run(folder.path()).status.code(), Some(127));
    let bin = folder.path().join(".local/bin");
    ok(std::fs::create_dir_all(&bin));
    let program = bin.join("yebisu-recorder");
    ok(std::fs::write(&program, "#!/bin/sh\necho \"$@\""));
    ok(std::fs::set_permissions(
        &program,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    ));
    assert_eq!(run(folder.path()).stdout, b"serve\n");
}

#[test]
fn a_report_is_asked_for_by_period_and_kept() {
    let host = host();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    assert!(recordings.report().is_none());
    host.set_report(serde_json::json!({"version": 1, "from": 1, "to": 2, "dropped": 4}));
    recordings.request_report(Moment(1), Moment(2));
    until("the host has answered", || {
        recordings
            .report()
            .is_some_and(|night| !night.hosts[0].asking)
    });
    let night = some(recordings.report());
    assert_eq!(night.joined.dropped, 4);
    assert!(some(night.hosts[0].received_at) <= shared::now());
    // A host that cannot say leaves the older one.
    *lock(&host.twist) = Some(Box::new(|ask, answer| match ask {
        Ask::Report { .. } => Some(ok(sync::tell(&Tell::Refused {
            why: Refusal::Unavailable,
        }))),
        _ => Some(answer),
    }));
    recordings.request_report(Moment(3), Moment(4));
    until("it has refused", || {
        recordings
            .report()
            .is_some_and(|night| night.from == Moment(3) && !night.hosts[0].asking)
    });
    assert_eq!(some(recordings.report()).joined.dropped, 4);
}

#[test]
fn the_host_says_which_terminals_are_paused() {
    let host = host();
    // At the host, where no recording told it.
    lock(&host.paused).insert(uid(1));
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    synced(&recordings);
    let paused = |recordings: &Recordings| -> Vec<_> {
        let state = state(recordings, TARGET);
        let shown = state.into_iter().flat_map(|one| one.terminals.to_vec());
        shown.filter(|one| one.paused).map(|one| one.uid).collect()
    };
    until("it is shown", || paused(&recordings) == [uid(1)]);
    recordings.control(TARGET, uid(1), Action::Resume);
    until("it goes on", || paused(&recordings).is_empty());
    recordings.control(TARGET, uid(2), Action::Pause);
    until("the other one is paused", || {
        paused(&recordings) == [uid(2)]
    });
}
