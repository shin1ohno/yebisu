use super::*;
use crate::shell::night::fake::{self, NOW, ZONE};

const MINUTE: u64 = 60_000;

#[test]
fn a_host_without_a_report_is_said_before_the_numbers() {
    let (state, night) = (fake::state(), fake::night());
    assert_eq!(
        warnings(&state, Some(&night), (night_from(), NOW), NOW, ZONE),
        ["dev-box: no report yet, cannot be reached, next try in 4 min"]
    );
    // Before the first answer every host lacks one.
    assert_eq!(
        warnings(&state, None, (night_from(), NOW), NOW, ZONE).len(),
        2
    );
}

#[test]
fn an_old_report_says_where_it_ends() {
    let (state, mut night) = (fake::state(), fake::night());
    let mut old = fake::report();
    old.to = fake::at(100);
    night.hosts[0].report = Some(old.into());
    let said = warnings(&state, Some(&night), (night_from(), NOW), NOW, ZONE);
    assert!(
        said[0].starts_with("mac-mini: nothing after 01:10 is in this report"),
        "{said:?}"
    );
}

#[test]
fn a_recorder_that_does_not_run_is_said() {
    let mut state = fake::state();
    let night = fake::night();
    state.hosts.truncate(1);
    let health = |recording, silent: u64| {
        Some(Health {
            recording,
            alive_at: Some(Moment(NOW.0 - silent * MINUTE)),
            paused: 2,
            ..Health::default()
        })
    };
    state.hosts[0].health = health(false, 60);
    let said = warnings(&state, Some(&night), (night_from(), NOW), NOW, ZONE);
    assert_eq!(
        said,
        ["mac-mini: the recorder is not running since 06:02, nothing new is recorded"]
    );
    state.hosts[0].health = health(true, 60);
    let said = warnings(&state, Some(&night), (night_from(), NOW), NOW, ZONE);
    assert_eq!(
        said,
        ["mac-mini: no sign of life from the recorder since 06:02"]
    );
    state.hosts[0].health = health(true, 1);
    assert!(warnings(&state, Some(&night), (night_from(), NOW), NOW, ZONE).is_empty());
    let fresh = freshness(&state.hosts[0], Some(&night), NOW, ZONE);
    assert!(
        fresh.lacks.contains(&"2 terminals paused by you".into()),
        "{fresh:?}"
    );
}

#[test]
fn a_copy_says_its_age_and_what_is_only_on_the_host() {
    let (mut state, night) = (fake::state(), fake::night());
    let fresh = freshness(&state.hosts[0], Some(&night), NOW, ZONE);
    assert_eq!(
        fresh.line,
        "Report from 07:02 (just now); fetching, 4.1 MB of 16 MB"
    );
    assert_eq!(fresh.lacks, ["12 MB of replay is only on the host"]);
    assert_eq!((fresh.tone, fresh.retry), (Tone::Busy, false));

    let away = freshness(&state.hosts[1], Some(&night), NOW, ZONE);
    assert_eq!(
        away.line,
        "No report yet; cannot be reached, next try in 4 min"
    );
    assert_eq!((away.tone, away.retry), (Tone::Bad, true));

    state.hosts[0].sync = Sync::UpToDate;
    let fresh = freshness(&state.hosts[0], Some(&night), NOW, ZONE);
    assert_eq!(fresh.tone, Tone::Good);
}

/// Every state has words, and none of them shows a machine's name for it.
#[test]
fn every_state_of_a_host_has_words() {
    let mut state = fake::state();
    let mut said = Vec::new();
    for sync in [
        Sync::Off,
        Sync::NotInstalled,
        Sync::Connecting,
        Sync::Syncing { done: 5, total: 0 },
        Sync::UpToDate,
        Sync::Locked,
    ]
    .into_iter()
    .chain(
        [
            Why::Unreachable,
            Why::Auth,
            Why::Untrusted,
            Why::Version,
            Why::Damaged,
            Why::Full,
            Why::Disk,
            Why::SameAs("me@other".into()),
        ]
        .map(|why| Sync::Waiting { why, until: None }),
    ) {
        state.hosts[0].sync = sync;
        said.push(freshness(&state.hosts[0], None, NOW, ZONE).line);
    }
    let count = said.len();
    said.sort();
    said.dedup();
    assert_eq!(said.len(), count, "{said:?}");
}

#[test]
fn a_locked_shelf_is_said_first() {
    let mut state = fake::state();
    for lost in [Shelf::Locked, Shelf::KeyLost, Shelf::Failed] {
        state.shelf = lost;
        let said = warnings(&state, Some(&fake::night()), (night_from(), NOW), NOW, ZONE);
        assert_eq!(said.first().map(String::as_str), shelf(lost));
    }
    assert_eq!(shelf(Shelf::Open), None);
}

#[test]
fn a_wish_tells_how_it_went() {
    let ask = |action, step| control(&Control { action, step });
    assert_eq!(
        ask(Action::Pause, Step::Asking),
        "Pausing the recording: waits for the host"
    );
    assert_eq!(
        ask(Action::Forget, Step::Done),
        "Forgotten on the host and here"
    );
    assert_eq!(
        ask(Action::Forget, Step::Refused(Refusal::NotFound)),
        "Forgetting the recording was refused: the host does not have this terminal any more"
    );
}

/// Where the made-up night begins.
fn night_from() -> Moment {
    fake::night().from
}

#[test]
fn a_host_whose_report_begins_later_is_named() {
    let (state, night) = (fake::state(), fake::night());
    let day = Moment(night.from.0 - 12 * 3_600_000);
    let said = warnings(&state, Some(&night), (day, NOW), NOW, ZONE);
    let before = said.iter().filter(|line| line.contains("nothing before"));
    let reports = night.hosts.iter().filter(|host| host.report.is_some());
    assert_eq!(before.count(), reports.count(), "{said:?}");
}

#[test]
fn text_that_is_not_here_is_said() {
    let mut host = fake::state().hosts.remove(0);
    host.sync = Sync::UpToDate;
    host.last_synced = Some(NOW);
    let mut said = |change: &mut dyn FnMut(&mut HostState)| {
        change(&mut host);
        text_lack(&host, NOW, ZONE).unwrap_or_default()
    };
    assert_eq!(said(&mut |_| ()), "");
    assert!(said(&mut |host| host.absent.bytes = 12_000_000).contains("12 MB"));
    assert!(said(&mut |host| host.last_synced = None).contains("no text of it"));
    let away = said(&mut |host| {
        host.absent.bytes = 0;
        host.last_synced = Some(Moment(NOW.0 - 3_600_000));
        host.sync = Sync::Waiting {
            why: Why::Unreachable,
            until: None,
        };
    });
    assert!(away.contains("text up to"), "{away}");
}
