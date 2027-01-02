use super::*;
use crate::device_check::bench_tests::{catalog, json, read, scratch};
use std::time::Instant;
use yebisu_check::{event::parse_record, session::Session};

fn wait(store: &mut Store) -> Vec<Reply> {
    let end = Instant::now() + Duration::from_secs(10);
    let mut replies = Vec::new();
    loop {
        store.flush();
        let idle = store.idle();
        replies.extend(store.replies());
        if idle {
            return replies;
        }
        assert!(Instant::now() < end, "the worker stands still");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn start(root: &Path) -> (Store, Vec<Reply>) {
    let mut store = Store::start(root.to_owned()).unwrap_or_else(|error| panic!("{error}"));
    let replies = wait(&mut store);
    (store, replies)
}

fn unfinished_of(replies: Vec<Reply>) -> Option<Box<Unfinished>> {
    replies.into_iter().find_map(|reply| match reply {
        Reply::Found(unfinished, _) => unfinished,
        _ => None,
    })
}

fn launch(seq: u64) -> Stamped {
    Stamped {
        ms: seq,
        seq,
        event: Event::Launch { pid: 1 },
    }
}

fn saved() -> Saved {
    Session::new(catalog(), 0)
        .saved()
        .unwrap_or_else(|| panic!("no state"))
}

fn build() -> Build {
    crate::device_check::auto::build()
}

/// A session whose state knows `known` events while the log holds `logged`.
fn session(root: &Path, name: &str, known: u64, logged: u64) -> PathBuf {
    let (mut store, _) = start(root);
    store.begin(name.into());
    for seq in 1..=known {
        store.event(launch(seq));
    }
    let at = At {
        hands: true,
        left: true,
        failed: false,
    };
    let saved = Saved {
        next_seq: known + 1,
        ms: known,
        ..saved()
    };
    store.state(saved, at);
    store.results(results(&build(), Path::new(name), &catalog(), false, &[]));
    for seq in known + 1..=logged {
        store.event(launch(seq));
    }
    let replies = wait(&mut store);
    assert!(
        !replies
            .iter()
            .any(|reply| matches!(reply, Reply::Failed(_)))
    );
    root.join(name)
}

#[test]
fn an_unfinished_session_comes_back_with_the_events_its_state_missed() {
    let root = scratch("store-tail");
    assert!(unfinished_of(start(&root).1).is_none(), "nothing yet");
    // Long enough that the end of the log is read in more than one part.
    let dir = session(&root, "1", 4000, 4003);
    let found = unfinished_of(start(&root).1).unwrap_or_else(|| panic!("nothing found"));
    assert_eq!(found.dir, dir);
    assert_eq!(found.build, Some(build()));
    assert!(found.at.hands && found.at.left);
    let seqs: Vec<u64> = found.tail.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, [4001, 4002, 4003]);
    assert_eq!(found.length, read(&dir.join(EVENTS)).len() as u64);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_tail_longer_than_one_part_is_read_whole() {
    let root = scratch("store-long-tail");
    session(&root, "1", 2, 6000);
    let found = unfinished_of(start(&root).1).unwrap_or_else(|| panic!("nothing found"));
    assert_eq!(found.tail.len(), 5998);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_torn_line_and_the_next_gesture_are_cut_from_the_log() {
    let root = scratch("store-torn");
    let dir = session(&root, "1", 2, 3);
    let whole = read(&dir.join(EVENTS));
    let torn = |rest: &str| {
        fs::write(dir.join(EVENTS), format!("{whole}{rest}"))
            .unwrap_or_else(|error| panic!("{error}"));
        unfinished_of(start(&root).1).unwrap_or_else(|| panic!("nothing found"))
    };
    let gesture = "{\"ms\":9,\"seq\":4,\"k\":\"gesture\",\"id\":\"x\",\"attempt\":1}\n";
    for rest in [
        "{\"ms\":4,\"se",
        "{\"ms\":4,\"seq\":4,\"k\":\"launch\",\"pid\":1}",
        gesture,
    ] {
        let found = torn(rest);
        assert_eq!(found.tail.len(), 1, "{rest}");
        assert_eq!(found.length, whole.len() as u64, "{rest}");
    }
    // Going on writes over what was cut, and the record stays readable.
    let found = torn(gesture);
    let (mut store, _) = start(&root);
    store.go_on(found.dir.clone(), found.length);
    store.event(launch(4));
    wait(&mut store);
    let record = parse_record(&read(&dir.join(EVENTS))).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(record.len(), 4);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn only_the_newest_session_goes_on_and_a_finished_one_does_not() {
    let root = scratch("store-newest");
    session(&root, "1", 1, 1);
    let second = session(&root, "2", 1, 1);
    let (mut store, replies) = start(&root);
    let found = unfinished_of(replies).unwrap_or_else(|| panic!("nothing found"));
    assert_eq!(found.dir, second);
    store.go_on(found.dir, found.length);
    store.finish(results(&build(), Path::new("2"), &catalog(), true, &[]));
    wait(&mut store);
    assert_eq!(json(&second.join(RESULTS))["finished"], true);
    assert!(
        unfinished_of(start(&root).1).is_none(),
        "the older one was given up when the newer one began"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_state_that_cannot_be_read_ends_the_session_and_keeps_its_results() {
    let root = scratch("store-unreadable");
    let dir = session(&root, "1", 1, 1);
    fs::write(dir.join(STATE), "{\"catalog\":").unwrap_or_else(|error| panic!("{error}"));
    let (_, replies) = start(&root);
    assert!(matches!(replies.as_slice(), [Reply::Found(None, None)]));
    assert!(dir.join(RESULTS).is_file());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_owners_settings_survive_the_process_until_they_are_given_back() {
    let root = scratch("store-owner");
    let (mut store, _) = start(&root);
    store.begin("1".into());
    let values = Values {
        option_alt: true,
        theme: crate::theme_picker::Palette::HighContrast,
        ..Values::default()
    };
    store.keep_owner(values.clone());
    assert!(
        wait(&mut store)
            .iter()
            .any(|reply| matches!(reply, Reply::OwnerKept))
    );
    let (mut store, replies) = start(&root);
    let kept = replies.into_iter().find_map(|reply| match reply {
        Reply::Found(_, owner) => owner,
        _ => None,
    });
    let (dir, found) = *kept.unwrap_or_else(|| panic!("no settings"));
    assert_eq!(found, values);
    store.owner_restored(dir.clone());
    // Twice is once: a pause and a relaunch may both ask.
    store.owner_restored(dir);
    assert!(wait(&mut store).is_empty());
    assert!(matches!(start(&root).1.as_slice(), [Reply::Found(_, None)]));
    let _ = fs::remove_dir_all(root);
}

/// The app ended while the copy was being written, so the session had changed
/// nothing yet. What is there must not be given back: the defaults are not the
/// owner's settings.
#[test]
fn half_a_copy_of_the_owners_settings_is_none() {
    let root = scratch("store-half-owner");
    let dir = session(&root, "1", 1, 1);
    fs::create_dir(dir.join(OWNER)).unwrap_or_else(|error| panic!("{error}"));
    for rest in [None, Some("{\"version\":1,")] {
        if let Some(rest) = rest {
            fs::write(dir.join(OWNER).join("yebisu-settings.pending"), rest)
                .unwrap_or_else(|error| panic!("{error}"));
        }
        let (_, replies) = start(&root);
        assert!(
            matches!(replies.as_slice(), [Reply::Found(Some(_), None)]),
            "{replies:?}"
        );
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_disk_that_refuses_is_reported_and_lines_wait_for_it() {
    let root = scratch("store-refused");
    fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    let mut disk = Disk::new(root.clone());
    assert!(disk.append(&launch(1)).is_err(), "no session yet");
    // A log opened for reading only refuses every write.
    let log = root.join("log");
    fs::write(&log, "").unwrap_or_else(|error| panic!("{error}"));
    let readable = File::open(&log).unwrap_or_else(|error| panic!("{error}"));
    disk.open(root.clone(), readable, 0);
    assert!(disk.append(&launch(1)).is_err());
    let writable = OpenOptions::new()
        .write(true)
        .open(&log)
        .unwrap_or_else(|error| panic!("{error}"));
    disk.log = Some(writable);
    disk.append(&launch(2))
        .unwrap_or_else(|error| panic!("{error}"));
    let found = parse_record(&read(&log)).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(found, [launch(1), launch(2)]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_session_that_cannot_begin_leaves_the_one_before_alone() {
    let root = scratch("store-overwrite");
    let dir = session(&root, "1", 2, 2);
    let all = || [EVENTS, STATE, RESULTS].map(|name| read(&dir.join(name)));
    let before = all();
    for next in ["begin", "go on"] {
        let (mut store, _) = start(&root);
        store.go_on(dir.clone(), before[0].len() as u64);
        if next == "begin" {
            // The name is taken, as when the disk refuses the directory.
            store.begin("1".into());
        } else {
            store.go_on(root.join("gone"), 0);
        }
        store.event(launch(3));
        store.state(saved(), At::default());
        store.keep_owner(Values::default());
        store.finish(results(&build(), Path::new("x"), &catalog(), true, &[]));
        let refused = wait(&mut store)
            .iter()
            .filter(|reply| matches!(reply, Reply::Failed(_)))
            .count();
        assert_eq!(refused, 5, "{next}: each is said");
        assert_eq!(all(), before, "{next}");
        assert!(!dir.join(OWNER).exists());
    }
    let _ = fs::remove_dir_all(root);
}

/// A store whose worker never takes a job.
fn stalled() -> (Store, Receiver<Job>) {
    let (sender, jobs) = sync_channel(QUEUE);
    let (_, replies) = sync_channel(1);
    let store = Store {
        sender,
        replies,
        backlog: VecDeque::new(),
        sent: 0,
        done: Arc::new(AtomicU64::new(0)),
        lost: 0,
    };
    (store, jobs)
}

/// A store whose worker says `reply` and nothing more.
pub(in super::super) fn saying(reply: Reply) -> Store {
    let (sender, replies) = sync_channel(1);
    assert!(sender.try_send(reply).is_ok());
    Store {
        replies,
        ..stalled().0
    }
}

#[test]
fn a_worker_that_stands_still_costs_a_count_and_no_wait() {
    let (mut store, _jobs) = stalled();
    for seq in 0..(QUEUE + BACKLOG + 5) as u64 {
        store.event(launch(seq));
    }
    assert_eq!(store.take_lost(), 5);
    assert_eq!(store.take_lost(), 0);
    assert!(!store.idle());
}

/// The disk stood still for more than a minute. What was lost has its place in
/// the log, so a relaunch goes on behind it.
#[test]
fn a_stall_leaves_no_hole_in_the_numbers() {
    let root = scratch("store-stall");
    let dir = session(&root, "1", 2, 2);
    let (mut store, jobs) = stalled();
    store.go_on(dir.clone(), read(&dir.join(EVENTS)).len() as u64);
    let held = (QUEUE + BACKLOG - 1) as u64;
    let after = 3 + held + 5;
    for seq in 3..after {
        store.event(launch(seq));
    }
    // The results at the end of a gesture are no part of what may be lost.
    let behind = Saved {
        next_seq: after,
        ms: after - 1,
        ..saved()
    };
    store.state(behind, At::default());
    assert_eq!(store.take_lost(), 5);
    // The disk is back, and the session goes on meanwhile.
    let mut disk = Disk::new(root.clone());
    let mut later = after;
    let mut work = |store: &mut Store| {
        store.flush();
        for job in jobs.try_iter() {
            disk.run(job).unwrap_or_else(|error| panic!("{error}"));
        }
        store.flush();
        store.backlog.is_empty()
    };
    while !work(&mut store) {
        store.event(launch(later));
        later += 1;
    }
    work(&mut store);
    let text = read(&dir.join(EVENTS));
    let log = parse_record(&text).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(log.last().map(|event| event.seq), Some(later - 1));
    let lost = log
        .iter()
        .filter(|event| matches!(event.event, Event::Lost { .. }))
        .map(|event| event.seq);
    assert_eq!(
        lost.collect::<Vec<_>>(),
        (after - 5..after).collect::<Vec<_>>()
    );
    let (_, replies) = start(&root);
    let Some(found) = unfinished_of(replies) else {
        panic!("the session is gone")
    };
    assert_eq!(found.length, text.len() as u64, "nothing is cut");
    assert_eq!(found.saved.next_seq, after);
    assert_eq!(found.tail.len() as u64, later - after);
    let _ = fs::remove_dir_all(root);
}

/// A disk that refuses for long is asked again, and then the log goes on.
#[test]
fn a_full_disk_that_is_free_again_gets_an_unbroken_log() {
    let root = scratch("store-full");
    fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    let log = root.join("log");
    fs::write(&log, "").unwrap_or_else(|error| panic!("{error}"));
    let mut disk = Disk::new(root.clone());
    let readable = File::open(&log).unwrap_or_else(|error| panic!("{error}"));
    disk.open(root.clone(), readable, 0);
    let mut seq = 0;
    let mut event = |disk: &mut Disk| {
        seq += 1;
        disk.run(Job::Event(Box::new(launch(seq))))
    };
    let line = serde_json::to_vec(&launch(1)).map_or(0, |line| line.len());
    let refused: Vec<_> = (0..UNWRITTEN / line + 10)
        .map(|_| event(&mut disk))
        .collect();
    let told = |result: &&Result<Option<Reply>>| matches!(result, Ok(Some(Reply::Lost)));
    assert_eq!(refused.iter().filter(told).count(), 1, "said once");
    assert!(refused.iter().all(|result| !matches!(result, Ok(None))));
    let writable = OpenOptions::new()
        .write(true)
        .open(&log)
        .unwrap_or_else(|error| panic!("{error}"));
    disk.log = Some(writable);
    for _ in 0..2 {
        assert!(matches!(event(&mut disk), Ok(None)), "it is tried again");
    }
    let found = parse_record(&read(&log)).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(found.last().map(|event| event.seq), Some(seq));
    let lost = |event: &&Stamped| matches!(event.event, Event::Lost { .. });
    assert!(found.iter().filter(lost).count() > 0);
    let _ = fs::remove_dir_all(root);
}
