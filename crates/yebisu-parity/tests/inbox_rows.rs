//! What the Inbox lists, and in which order.
use std::collections::BTreeSet;
use yebisu_parity::inbox::{
    AgentKey, Batch, Blocker, Effect, Group, Herdr, Inbox, Report, Row, Word,
};

fn key(host: &str, pane: &str) -> AgentKey {
    AgentKey {
        host: host.into(),
        herdr: Herdr::Two,
        pane: pane.into(),
    }
}

/// An agent on turn 5, read up to `seen`.
fn report(host: &str, pane: &str, word: Word, seen: u64) -> Report {
    let mut report = Report::new(key(host, pane), word);
    report.title = format!("{host} {pane}");
    report.turn = Some(5);
    report.seen_turn = Some(seen);
    report
}

fn list(host: &str, now_ms: u64, reports: Vec<Report>) -> Batch {
    Batch {
        host: host.into(),
        herdr: Herdr::Two,
        epoch: "core-a".into(),
        now_ms,
        complete: true,
        reports,
    }
}

fn observe(inbox: &mut Inbox, batch: Batch) -> Vec<Effect> {
    inbox.observe(batch, &BTreeSet::new())
}

fn sections(inbox: &Inbox) -> Vec<(Group, Vec<Row>)> {
    inbox.sections(&|_| None, &|_| 0)
}

/// Host and pane of every row, top to bottom.
fn order(sections: &[(Group, Vec<Row>)]) -> Vec<String> {
    sections
        .iter()
        .flat_map(|(_, rows)| rows)
        .map(|row| format!("{}/{}", row.key.host, row.key.pane))
        .collect()
}

#[test]
fn groups_come_in_the_official_order_and_empty_ones_are_left_out() {
    let mut inbox = Inbox::default();
    assert_eq!(sections(&inbox), []);
    let all = vec![
        report("mac", "idle", Word::Idle, 5),
        report("mac", "working", Word::Working, 5),
        report("mac", "done", Word::Idle, 4),
        report("mac", "error", Word::Error, 5),
        report("mac", "blocked", Word::Blocked, 5),
        report("mac", "unknown", Word::Unknown, 5),
    ];
    observe(&mut inbox, list("mac", 1, all));
    let got = sections(&inbox);
    let groups: Vec<_> = got
        .iter()
        .map(|(group, rows)| (group.label(), rows.len()))
        .collect();
    assert_eq!(
        groups,
        [("Needs you", 2), ("Done", 1), ("Working", 1), ("Idle", 2)]
    );
    assert_eq!(inbox.unread(), 1);
    observe(
        &mut inbox,
        list("mac", 2, vec![report("mac", "idle", Word::Idle, 5)]),
    );
    let got = sections(&inbox);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, Group::Idle);
}

#[test]
fn a_first_list_is_in_host_then_title_order_without_a_time() {
    let mut inbox = Inbox::default();
    let mut b = report("b", "t1", Word::Working, 5);
    b.title = "zeta".into();
    let mut b2 = report("b", "t2", Word::Working, 5);
    b2.title = "alpha".into();
    observe(&mut inbox, list("b", 10, vec![b, b2]));
    observe(
        &mut inbox,
        list("a", 20, vec![report("a", "t1", Word::Working, 5)]),
    );
    assert_eq!(order(&sections(&inbox)), ["a/t1", "b/t2", "b/t1"]);
    let ranked = inbox.sections(&|_| None, &|key| usize::from(key.host == "a"));
    assert_eq!(order(&ranked), ["b/t2", "b/t1", "a/t1"]);
    assert_eq!(ranked[0].1[0].since_ms, 0);
}

#[test]
fn the_newest_change_is_first() {
    let mut inbox = Inbox::default();
    let both = |t1, t2| {
        vec![
            report("mac", "t1", t1, 5),
            report("mac", "t2", t2, 5),
            report("mac", "t3", Word::Working, 5),
        ]
    };
    observe(&mut inbox, list("mac", 10, both(Word::Idle, Word::Idle)));
    observe(&mut inbox, list("mac", 20, both(Word::Idle, Word::Working)));
    observe(
        &mut inbox,
        list("mac", 30, both(Word::Working, Word::Working)),
    );
    observe(
        &mut inbox,
        list("mac", 40, both(Word::Working, Word::Working)),
    );
    let got = sections(&inbox);
    assert_eq!(order(&got), ["mac/t1", "mac/t2", "mac/t3"]);
    let since: Vec<_> = got[0].1.iter().map(|row| row.since_ms).collect();
    assert_eq!(since, [30, 20, 0]);
}

#[test]
fn reading_moves_nothing_in_time() {
    let mut inbox = Inbox::default();
    let at = |word, turn, seen| {
        let mut report = report("mac", "t1", word, seen);
        report.turn = Some(turn);
        vec![report]
    };
    observe(&mut inbox, list("mac", 10, at(Word::Working, 5, 5)));
    observe(&mut inbox, list("mac", 20, at(Word::Idle, 5, 5)));
    // The turn that ends the same work comes a moment later.
    observe(&mut inbox, list("mac", 21, at(Word::Idle, 6, 5)));
    let since = |inbox: &Inbox| sections(inbox)[0].1[0].since_ms;
    assert_eq!((sections(&inbox)[0].0, since(&inbox)), (Group::Done, 20));
    inbox.mark_read(&key("mac", "t1"));
    assert_eq!((sections(&inbox)[0].0, since(&inbox)), (Group::Idle, 20));
    observe(&mut inbox, list("mac", 30, at(Word::Done, 6, 6)));
    assert_eq!(since(&inbox), 20);
    // A whole turn nobody listed is a new change.
    observe(&mut inbox, list("mac", 40, at(Word::Idle, 7, 6)));
    assert_eq!((sections(&inbox)[0].0, since(&inbox)), (Group::Done, 40));
}

#[test]
fn work_that_stopped_and_started_between_two_lists_is_a_new_change() {
    let since = |inbox: &Inbox| sections(inbox)[0].1[0].since_ms;
    let at = |turn, now| {
        let mut report = report("mac", "t1", Word::Working, 5);
        report.turn = turn;
        list("mac", now, vec![report])
    };
    let mut inbox = Inbox::default();
    // Turns that start to arrive change nothing.
    for (turn, now, expected) in [(None, 10, 0), (Some(5), 20, 0), (Some(6), 30, 30)] {
        observe(&mut inbox, at(turn, now));
        assert_eq!(since(&inbox), expected);
    }
    let mut inbox = Inbox::default();
    for (seq, now, expected) in [(3, 10, 0), (3, 20, 0), (5, 30, 30)] {
        let mut batch = at(None, now);
        batch.herdr = Herdr::One;
        batch.reports[0].key.herdr = Herdr::One;
        batch.reports[0].seq = seq;
        observe(&mut inbox, batch);
        assert_eq!(since(&inbox), expected);
    }
}

#[test]
fn pinned_rows_are_first_in_their_group_only() {
    let mut inbox = Inbox::default();
    let all = |word| {
        vec![
            report("mac", "t1", word, 5),
            report("mac", "t2", Word::Working, 5),
            report("mac", "t3", Word::Working, 5),
            report("mac", "t4", Word::Blocked, 5),
        ]
    };
    observe(&mut inbox, list("mac", 10, all(Word::Idle)));
    observe(&mut inbox, list("mac", 20, all(Word::Working)));
    let pins = ["t3", "t2"];
    let got = inbox.sections(&|key| pins.iter().position(|pin| *pin == key.pane), &|_| 0);
    assert_eq!(order(&got), ["mac/t4", "mac/t3", "mac/t2", "mac/t1"]);
    let pinned: Vec<_> = got[1].1.iter().map(|row| row.pinned).collect();
    assert_eq!(pinned, [true, true, false]);
}

#[test]
fn a_row_carries_what_its_actions_and_its_text_need() {
    let mut inbox = Inbox::default();
    let mut working = report("mac", "t1", Word::Working, 5);
    working.place = "api / 2".into();
    working.message = Some(" Running  tests\r\n".into());
    working.progress = Some(40);
    observe(&mut inbox, list("mac", 1, vec![working]));
    assert_eq!(
        sections(&inbox)[0].1[0],
        Row {
            key: key("mac", "t1"),
            epoch: "core-a".into(),
            group: Group::Working,
            unread: false,
            pinned: false,
            title: "mac t1".into(),
            place: "api / 2".into(),
            detail: Some("Running tests".into()),
            progress: Some(40),
            since_ms: 0,
        }
    );
}

#[test]
fn the_blocker_and_the_progress_show_only_while_they_are_true() {
    let row = |word, message: Option<&str>| {
        let mut report = report("mac", "t1", word, 5);
        report.blocker = Some(Blocker::Question);
        report.message = message.map(str::to_owned);
        report.progress = Some(250);
        let mut inbox = Inbox::default();
        observe(&mut inbox, list("mac", 1, vec![report]));
        let row = sections(&inbox)[0].1[0].clone();
        (row.detail, row.progress)
    };
    let text = |text: &str| Some(text.to_owned());
    assert_eq!(row(Word::Blocked, None), (text("Asks a question"), None));
    assert_eq!(
        row(Word::Blocked, Some("\n")),
        (text("Asks a question"), None)
    );
    assert_eq!(
        row(Word::Blocked, Some("Which port?")),
        (text("Which port?"), None)
    );
    assert_eq!(row(Word::Working, None), (None, Some(100)));
    assert_eq!(row(Word::Idle, None), (None, None));
    assert_eq!(Blocker::Permission.label(), Some("Asks for permission"));
    assert_eq!(Blocker::Auth.label(), Some("Asks you to sign in"));
    assert_eq!(Blocker::Other.label(), None);
}

#[test]
fn a_disconnected_host_shows_nothing_until_it_is_listed_again() {
    let mut inbox = Inbox::default();
    let done = || {
        vec![
            report("mac", "t1", Word::Idle, 4),
            report("mac", "t2", Word::Working, 5),
        ]
    };
    observe(&mut inbox, list("mac", 10, done()));
    observe(
        &mut inbox,
        list("vps", 10, vec![report("vps", "t1", Word::Idle, 4)]),
    );
    inbox.disconnect("mac", Herdr::Two);
    assert_eq!(order(&sections(&inbox)), ["vps/t1"]);
    assert_eq!(inbox.unread(), 1);
    // A row that is not shown takes no action.
    assert_eq!(inbox.mark_read(&key("mac", "t1")), []);
    assert_eq!(inbox.mark_unread(&key("mac", "t2")), []);
    assert_eq!(inbox.viewed(&BTreeSet::from([key("mac", "t1")])), []);
    observe(&mut inbox, list("mac", 20, done()));
    assert_eq!(inbox.unread(), 2);
    // Nothing changed while it was away.
    assert_eq!(sections(&inbox)[1].1[0].since_ms, 0);
}

#[test]
fn the_other_herdr_of_a_host_is_its_own_list() {
    let mut inbox = Inbox::default();
    observe(
        &mut inbox,
        list("mac", 1, vec![report("mac", "t1", Word::Idle, 4)]),
    );
    let mut old = Report::new(key("mac", "t1"), Word::Working);
    old.key.herdr = Herdr::One;
    let mut batch = list("mac", 1, vec![old]);
    batch.herdr = Herdr::One;
    observe(&mut inbox, batch);
    assert_eq!(order(&sections(&inbox)), ["mac/t1", "mac/t1"]);
    inbox.disconnect("mac", Herdr::One);
    assert_eq!(order(&sections(&inbox)), ["mac/t1"]);
    inbox.disconnect("mac", Herdr::Two);
    assert_eq!(sections(&inbox), []);
}

#[test]
fn only_a_complete_list_drops_agents() {
    let mut inbox = Inbox::default();
    let t1 = || report("mac", "t1", Word::Working, 5);
    let t2 = || report("mac", "t2", Word::Working, 5);
    observe(&mut inbox, list("mac", 1, vec![t1(), t2()]));
    let mut part = list("mac", 2, vec![t2()]);
    part.complete = false;
    observe(&mut inbox, part);
    assert_eq!(order(&sections(&inbox)), ["mac/t1", "mac/t2"]);
    observe(&mut inbox, list("mac", 3, vec![t2()]));
    assert_eq!(order(&sections(&inbox)), ["mac/t2"]);
    observe(&mut inbox, list("mac", 4, vec![]));
    assert_eq!(sections(&inbox), []);
}

#[test]
fn a_restarted_daemon_brings_new_agents() {
    let mut inbox = Inbox::default();
    observe(
        &mut inbox,
        list("mac", 1, vec![report("mac", "t1", Word::Working, 5)]),
    );
    let mut next = list("mac", 2, vec![report("mac", "t2", Word::Working, 5)]);
    next.epoch = "core-b".into();
    next.complete = false;
    observe(&mut inbox, next);
    let got = sections(&inbox);
    assert_eq!(order(&got), ["mac/t2"]);
    assert_eq!(got[0].1[0].epoch, "core-b");
}

#[test]
fn a_deleted_host_is_gone() {
    let mut inbox = Inbox::default();
    observe(
        &mut inbox,
        list("mac", 1, vec![report("mac", "t1", Word::Idle, 4)]),
    );
    inbox.forget("mac", Herdr::Two);
    assert_eq!(sections(&inbox), []);
    assert_eq!(inbox.unread(), 0);
}

#[test]
fn one_row_can_be_asked_for_by_its_agent() {
    let mut inbox = Inbox::default();
    let all = vec![
        report("mac", "t1", Word::Idle, 4),
        report("mac", "t2", Word::Working, 5),
    ];
    observe(&mut inbox, list("mac", 1, all));
    let listed = inbox.sections(&|key| (key.pane == "t1").then_some(0), &|_| 0);
    let t1 = inbox.row(&key("mac", "t1"), true);
    assert_eq!(t1.as_ref(), listed[0].1.first());
    assert_eq!(t1.map(|row| (row.unread, row.pinned)), Some((true, true)));
    let t2 = inbox.row(&key("mac", "t2"), false);
    assert_eq!(t2.map(|row| (row.unread, row.pinned)), Some((false, false)));
    assert_eq!(inbox.row(&key("mac", "t3"), false), None);
    inbox.disconnect("mac", Herdr::Two);
    assert_eq!(inbox.row(&key("mac", "t1"), true), None);
}

#[test]
fn a_failed_agent_asks_for_nothing() {
    let mut inbox = Inbox::default();
    let mut failed = report("mac", "t1", Word::Error, 5);
    failed.blocker = Some(Blocker::Permission);
    observe(&mut inbox, list("mac", 1, vec![failed]));
    assert_eq!(sections(&inbox)[0].1[0].detail, None);
}

#[test]
fn the_late_turn_of_a_question_is_not_new_work() {
    let at = |word, turn| {
        let mut report = report("mac", "t1", word, 5);
        report.turn = Some(turn);
        vec![report]
    };
    let mut inbox = Inbox::default();
    observe(&mut inbox, list("mac", 10, at(Word::Working, 5)));
    observe(&mut inbox, list("mac", 20, at(Word::Blocked, 5)));
    observe(&mut inbox, list("mac", 30, at(Word::Working, 5)));
    observe(&mut inbox, list("mac", 40, at(Word::Working, 6)));
    assert_eq!(sections(&inbox)[0].1[0].since_ms, 30);
    // One more turn is.
    observe(&mut inbox, list("mac", 50, at(Word::Working, 7)));
    assert_eq!(sections(&inbox)[0].1[0].since_ms, 50);
}
