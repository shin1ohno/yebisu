//! What a row swipe does, and how often Esc may leave.
use yebisu_parity::Error;
use yebisu_parity::inbox::{
    Action, AgentKey, ESC_PENDING, EscGuard, EscRequest, Group, Herdr, Row, Side, action,
};

fn key(pane: &str) -> AgentKey {
    AgentKey {
        host: "mac".into(),
        herdr: Herdr::Two,
        pane: pane.into(),
    }
}

fn row(unread: bool, pinned: bool) -> Row {
    Row {
        key: key("t1"),
        epoch: "a".into(),
        group: if unread { Group::Done } else { Group::Idle },
        unread,
        pinned,
        title: String::new(),
        place: String::new(),
        detail: None,
        progress: None,
        since_ms: 0,
    }
}

fn due(guard: &mut EscGuard, now_ms: u64) -> Vec<String> {
    let turn = guard.take(now_ms);
    assert_eq!(turn.expired, []);
    turn.due.into_iter().map(|esc| esc.key.pane).collect()
}

#[test]
fn a_right_swipe_reads_an_unread_row_and_otherwise_pins() {
    assert_eq!(action(Side::Leading, &row(true, false)), Action::MarkRead);
    assert_eq!(action(Side::Leading, &row(true, true)), Action::MarkRead);
    assert_eq!(action(Side::Leading, &row(false, false)), Action::Pin);
    assert_eq!(action(Side::Leading, &row(false, true)), Action::Unpin);
}

#[test]
fn a_left_swipe_sends_esc() {
    for (unread, pinned) in [(false, false), (false, true), (true, false), (true, true)] {
        assert_eq!(
            action(Side::Trailing, &row(unread, pinned)),
            Action::SendEsc
        );
    }
}

#[test]
fn one_esc_per_agent_in_500_ms() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 1_000), Ok(()));
    // Still waiting: a second swipe adds nothing.
    assert_eq!(guard.ask(&key("t1"), "a", 1_000), Err(Error::AlreadySent));
    assert_eq!(guard.ask(&key("t2"), "a", 1_000), Ok(()));
    assert_eq!(due(&mut guard, 1_010), ["t1", "t2"]);
    assert_eq!(due(&mut guard, 1_010), [""; 0]);
    assert_eq!(guard.ask(&key("t1"), "a", 1_509), Err(Error::AlreadySent));
    assert_eq!(guard.ask(&key("t1"), "a", 1_510), Ok(()));
    assert_eq!(due(&mut guard, 1_510), ["t1"]);
}

#[test]
fn the_500_ms_count_from_the_send_and_not_from_the_swipe() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    assert_eq!(due(&mut guard, 400), ["t1"]);
    assert_eq!(guard.ask(&key("t1"), "a", 600), Err(Error::AlreadySent));
    assert_eq!(guard.ask(&key("t1"), "a", 900), Ok(()));
}

#[test]
fn an_esc_that_could_not_leave_waits_in_its_place_for_5_seconds() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    assert_eq!(guard.ask(&key("t2"), "a", 10), Ok(()));
    let turn = guard.take(20);
    assert_eq!(turn.due.len(), 2);
    assert_eq!(
        turn.due[0],
        EscRequest {
            key: key("t1"),
            epoch: "a".into(),
            asked_ms: 0
        }
    );
    assert_eq!(guard.ask(&key("t3"), "a", 30), Ok(()));
    // Handed back in any order, they leave in the order of the swipes.
    for esc in turn.due.into_iter().rev() {
        assert_eq!(guard.keep(esc), Ok(()));
    }
    assert_eq!(guard.ask(&key("t1"), "a", 4_000), Err(Error::AlreadySent));
    let turn = guard.take(5_000);
    let panes: Vec<_> = turn.due.iter().map(|esc| esc.key.pane.as_str()).collect();
    assert_eq!(panes, ["t1", "t2", "t3"]);
    assert_eq!(turn.expired, []);
    for esc in turn.due {
        assert_eq!(guard.keep(esc), Ok(()));
    }
    let turn = guard.take(5_001);
    let expired: Vec<_> = turn
        .expired
        .iter()
        .map(|esc| esc.key.pane.as_str())
        .collect();
    assert_eq!(expired, ["t1"]);
    assert_eq!(turn.due.len(), 2);
    // Nothing was sent to t1, so the person can swipe again at once.
    assert_eq!(guard.ask(&key("t1"), "a", 5_002), Ok(()));
}

#[test]
fn swipes_of_one_moment_keep_their_order() {
    let mut guard = EscGuard::default();
    for pane in ["t1", "t2", "t3"] {
        assert_eq!(guard.ask(&key(pane), "a", 7), Ok(()));
    }
    for esc in guard.take(7).due {
        assert_eq!(guard.keep(esc), Ok(()));
    }
    assert_eq!(due(&mut guard, 8), ["t1", "t2", "t3"]);
}

#[test]
fn at_most_16_wait() {
    assert_eq!(ESC_PENDING, 16);
    let mut guard = EscGuard::default();
    for at in 0..16 {
        assert_eq!(guard.ask(&key(&format!("t{at}")), "a", 0), Ok(()));
    }
    assert_eq!(
        guard.ask(&key("more"), "a", 0),
        Err(Error::Full("the Esc queue"))
    );
    // The ones that are too old make room.
    assert_eq!(guard.ask(&key("more"), "a", 5_001), Ok(()));
    let turn = guard.take(5_001);
    assert_eq!((turn.due.len(), turn.expired.len()), (1, 16));
}

#[test]
fn a_full_queue_takes_nothing_back() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("first"), "a", 0), Ok(()));
    let first = guard.take(0).due.remove(0);
    for at in 0..16 {
        assert_eq!(guard.ask(&key(&format!("t{at}")), "a", 0), Ok(()));
    }
    assert_eq!(guard.keep(first), Err(Error::Full("the Esc queue")));
}

#[test]
fn a_request_given_back_late_does_not_double_a_newer_one() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    let old = guard.take(0).due.remove(0);
    assert_eq!(guard.ask(&key("t1"), "a", 500), Ok(()));
    assert_eq!(guard.keep(old), Err(Error::AlreadySent));
    assert_eq!(due(&mut guard, 510), ["t1"]);
}

#[test]
fn a_deleted_host_gets_no_late_esc() {
    let mut guard = EscGuard::default();
    let mut other = key("t1");
    other.herdr = Herdr::One;
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    assert_eq!(guard.ask(&other, "a", 0), Ok(()));
    guard.forget("mac", Herdr::Two);
    let left = guard.take(0).due;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].key, other);
    // And no late report of one that is too old.
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    assert_eq!(guard.ask(&other, "a", 9_000), Ok(()));
    guard.forget("mac", Herdr::Two);
    assert_eq!(guard.take(9_000).expired, []);
}

#[test]
fn a_clock_that_jumps_back_sends_no_old_esc_and_blocks_no_new_one() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 10_000), Ok(()));
    assert_eq!(guard.ask(&key("t2"), "a", 10_000), Ok(()));
    let turn = guard.take(10);
    assert_eq!((turn.due.len(), turn.expired.len()), (0, 2));
    assert_eq!(guard.ask(&key("t1"), "a", 10_000), Ok(()));
    let old = guard.take(10_000).due.remove(0);
    assert_eq!(guard.ask(&key("t1"), "a", 20), Ok(()));
    assert_eq!(due(&mut guard, 20), ["t1"]);
    assert_eq!(guard.keep(old), Err(Error::AlreadySent));
}

#[test]
fn an_older_esc_given_back_does_not_follow_a_newer_one_that_left() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    // A short attach that fails after a second.
    let slow = guard.take(0).due.remove(0);
    assert_eq!(guard.ask(&key("t1"), "a", 1_000), Ok(()));
    assert_eq!(due(&mut guard, 1_010), ["t1"]);
    assert_eq!(guard.keep(slow), Err(Error::AlreadySent));
    assert_eq!(due(&mut guard, 1_020), [""; 0]);
    // The one that left still counts.
    assert_eq!(guard.ask(&key("t1"), "a", 1_200), Err(Error::AlreadySent));
}

#[test]
fn every_accepted_esc_is_sent_or_reported() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    assert_eq!(guard.ask(&key("t2"), "a", 0), Ok(()));
    // The first thing after a long pause is another swipe.
    assert_eq!(guard.ask(&key("t1"), "a", 60_000), Ok(()));
    let turn = guard.take(60_000);
    let panes = |list: &[EscRequest]| -> Vec<_> {
        list.iter()
            .map(|esc| (esc.key.pane.clone(), esc.asked_ms))
            .collect()
    };
    assert_eq!(panes(&turn.due), [("t1".into(), 60_000)]);
    assert_eq!(panes(&turn.expired), [("t1".into(), 0), ("t2".into(), 0)]);
    assert_eq!(guard.take(60_000), Default::default());

    // What nobody collects is bounded; the newest stay.
    for at in 0..100 {
        assert_eq!(guard.ask(&key("t3"), "a", 100_000 + at * 6_000), Ok(()));
    }
    let turn = guard.take(100_000 + 99 * 6_000);
    assert_eq!((turn.due.len(), turn.expired.len()), (1, ESC_PENDING));
    assert_eq!(turn.expired[15].asked_ms, 100_000 + 98 * 6_000);
}

#[test]
fn an_esc_for_a_restarted_daemon_does_not_block_the_next_one() {
    let mut guard = EscGuard::default();
    assert_eq!(guard.ask(&key("t1"), "a", 0), Ok(()));
    assert_eq!(guard.ask(&key("t2"), "a", 0), Ok(()));
    assert_eq!(guard.ask(&key("t1"), "b", 100), Ok(()));
    let turn = guard.take(100);
    let epochs = |list: &[EscRequest]| -> Vec<_> {
        list.iter()
            .map(|esc| (esc.key.pane.clone(), esc.epoch.clone()))
            .collect()
    };
    assert_eq!(
        epochs(&turn.due),
        [("t2".into(), "a".into()), ("t1".into(), "b".into())]
    );
    assert_eq!(epochs(&turn.expired), [("t1".into(), "a".into())]);
}
