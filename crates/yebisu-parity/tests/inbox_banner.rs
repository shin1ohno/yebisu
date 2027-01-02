//! Which changes deserve a banner inside the app.
use std::collections::BTreeSet;
use yebisu_parity::inbox::{
    AgentKey, Banner, Batch, Blocker, Effect, Herdr, Inbox, News, Report, Word,
};

fn key(herdr: Herdr) -> AgentKey {
    AgentKey {
        host: "mac".into(),
        herdr,
        pane: "t7".into(),
    }
}

fn list(epoch: &str, reports: Vec<Report>) -> Batch {
    Batch {
        host: "mac".into(),
        herdr: reports.first().map_or(Herdr::Two, |r| r.key.herdr),
        epoch: epoch.into(),
        now_ms: 1_000,
        complete: true,
        reports,
    }
}

fn two(word: Word, turn: Option<u64>) -> Batch {
    let mut report = Report::new(key(Herdr::Two), word);
    report.turn = turn;
    report.seen_turn = turn.map(|_| 1);
    list("a", vec![report])
}

fn one(word: Word, seq: u64) -> Batch {
    let mut report = Report::new(key(Herdr::One), word);
    report.seq = seq;
    list("a", vec![report])
}

/// Observes `batch` with `on` drawn in front, and gives the banners.
fn news(inbox: &mut Inbox, batch: Batch, on: bool) -> Vec<(News, Option<u64>)> {
    let drawn = if on {
        BTreeSet::from([key(batch.herdr)])
    } else {
        BTreeSet::new()
    };
    inbox
        .observe(batch, &drawn)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Banner(banner) => Some((banner.news, banner.turn)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_first_list_is_never_news() {
    for word in [Word::Blocked, Word::Error, Word::Done, Word::Working] {
        assert_eq!(news(&mut Inbox::default(), two(word, Some(5)), false), []);
        assert_eq!(news(&mut Inbox::default(), one(word, 5), false), []);
    }
}

#[test]
fn needing_you_is_news_once_per_turn() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    // The status comes before the turn it ends: this is turn 6 already.
    let blocked = news(&mut inbox, two(Word::Blocked, Some(5)), false);
    assert_eq!(blocked, [(News::NeedsYou, Some(6))]);
    for (word, turn) in [
        (Word::Blocked, 5),
        (Word::Blocked, 6),
        (Word::Error, 6),
        (Word::Idle, 6),
        (Word::Blocked, 6),
        (Word::Working, 6),
    ] {
        assert_eq!(news(&mut inbox, two(word, Some(turn)), false), []);
    }
    let again = news(&mut inbox, two(Word::Error, Some(7)), false);
    assert_eq!(again, [(News::NeedsYou, Some(7))]);
}

#[test]
fn a_second_question_between_two_lists_is_news() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Blocked, Some(6)), false);
    let next = news(&mut inbox, two(Word::Blocked, Some(7)), false);
    assert_eq!(next, [(News::NeedsYou, Some(7))]);
}

#[test]
fn a_second_question_is_seen_even_when_the_first_turn_came_late() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    news(&mut inbox, two(Word::Blocked, Some(5)), false);
    let next = news(&mut inbox, two(Word::Blocked, Some(7)), false);
    assert_eq!(next, [(News::NeedsYou, Some(7))]);
}

#[test]
fn finishing_is_news_on_the_turn_and_not_on_the_status() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(5)), false), []);
    let done = news(&mut inbox, two(Word::Idle, Some(6)), false);
    assert_eq!(done, [(News::Done, Some(6))]);
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(6)), false), []);
    // A whole turn between two lists.
    let quick = news(&mut inbox, two(Word::Idle, Some(7)), false);
    assert_eq!(quick, [(News::Done, Some(7))]);
}

#[test]
fn a_finish_after_an_answer_is_its_own_turn() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    news(&mut inbox, two(Word::Blocked, Some(6)), false);
    news(&mut inbox, two(Word::Working, Some(6)), false);
    let done = news(&mut inbox, two(Word::Done, Some(7)), false);
    assert_eq!(done, [(News::Done, Some(7))]);
}

#[test]
fn a_question_answered_without_work_gives_no_second_banner() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    assert_eq!(
        news(&mut inbox, two(Word::Blocked, Some(5)), false).len(),
        1
    );
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(6)), false), []);
}

#[test]
fn a_question_right_after_a_finish_is_the_next_turn() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(4)), false);
    let done = news(&mut inbox, two(Word::Idle, Some(5)), false);
    assert_eq!(done, [(News::Done, Some(5))]);
    news(&mut inbox, two(Word::Working, Some(5)), false);
    let blocked = news(&mut inbox, two(Word::Blocked, Some(5)), false);
    assert_eq!(blocked, [(News::NeedsYou, Some(6))]);
}

#[test]
fn an_agent_drawn_in_front_gives_no_banner_then_or_later() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), true);
    assert_eq!(news(&mut inbox, two(Word::Blocked, Some(6)), true), []);
    assert_eq!(news(&mut inbox, two(Word::Blocked, Some(6)), false), []);
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(6)), false), []);
    assert_eq!(news(&mut inbox, two(Word::Blocked, Some(6)), false), []);
    news(&mut inbox, two(Word::Working, Some(6)), true);
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(7)), true), []);
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(7)), false), []);
}

#[test]
fn a_finish_read_on_another_client_is_not_news() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    let mut batch = two(Word::Idle, Some(6));
    batch.reports[0].seen_turn = Some(6);
    assert_eq!(news(&mut inbox, batch, false), []);
}

#[test]
fn marking_unread_is_not_news() {
    let mut inbox = Inbox::default();
    let mut read = two(Word::Idle, Some(6));
    read.reports[0].seen_turn = Some(6);
    news(&mut inbox, read, false);
    let mut unread = two(Word::Idle, Some(6));
    unread.reports[0].seen_turn = Some(5);
    assert_eq!(news(&mut inbox, unread, false), []);
}

#[test]
fn a_new_agent_that_already_needs_you_is_news() {
    let other = |word| {
        let mut report = Report::new(key(Herdr::Two), word);
        report.key.pane = "t9".into();
        report
    };
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Idle, None), false);
    let mut both = two(Word::Idle, None);
    both.reports.push(other(Word::Blocked));
    assert_eq!(news(&mut inbox, both, false), [(News::NeedsYou, None)]);

    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Idle, None), false);
    let mut both = two(Word::Idle, None);
    both.reports.push(other(Word::Done));
    assert_eq!(news(&mut inbox, both, false), []);
}

#[test]
fn agents_from_a_late_list_of_the_same_host_are_not_news() {
    let mut inbox = Inbox::default();
    let mut first = two(Word::Working, Some(1));
    first.complete = false;
    news(&mut inbox, first, false);
    let mut late = two(Word::Blocked, Some(1));
    late.reports[0].key.pane = "work\0t1".into();
    late.reports.extend(two(Word::Blocked, Some(2)).reports);
    // The agent known from the first part did change.
    assert_eq!(news(&mut inbox, late, false), [(News::NeedsYou, Some(2))]);
}

#[test]
fn a_host_that_comes_back_is_compared_with_its_last_state() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    inbox.disconnect("mac", Herdr::Two);
    let back = news(&mut inbox, two(Word::Blocked, Some(6)), false);
    assert_eq!(back, [(News::NeedsYou, Some(6))]);
}

#[test]
fn a_host_that_is_away_is_not_forgotten_when_another_gets_an_agent() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    inbox.disconnect("mac", Herdr::Two);
    let mut other = two(Word::Idle, Some(1));
    other.host = "vps".into();
    other.reports[0].key.host = "vps".into();
    news(&mut inbox, other, false);
    let back = news(&mut inbox, two(Word::Blocked, Some(6)), false);
    assert_eq!(back, [(News::NeedsYou, Some(6))]);
}

#[test]
fn a_restarted_daemon_starts_quietly() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    let mut restarted = two(Word::Blocked, Some(6));
    restarted.epoch = "b".into();
    assert_eq!(news(&mut inbox, restarted, false), []);
}

#[test]
fn without_turns_each_stop_is_news() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, None), false);
    let steps = [
        (Word::Blocked, Some(News::NeedsYou)),
        (Word::Blocked, None),
        (Word::Error, None),
        (Word::Working, None),
        (Word::Idle, Some(News::Done)),
        (Word::Done, None),
        (Word::Blocked, Some(News::NeedsYou)),
        (Word::Idle, Some(News::Done)),
        (Word::Error, Some(News::NeedsYou)),
        (Word::Idle, None),
    ];
    for (at, (word, expected)) in steps.into_iter().enumerate() {
        let got = news(&mut inbox, two(word, None), false);
        let expected: Vec<_> = expected.map(|news| (news, None)).into_iter().collect();
        assert_eq!(got, expected, "step {at}");
    }
}

#[test]
fn turns_that_start_to_arrive_are_not_news() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, None), false);
    let done = news(&mut inbox, two(Word::Idle, None), false);
    assert_eq!(done, [(News::Done, None)]);
    assert_eq!(news(&mut inbox, two(Word::Idle, Some(5)), false), []);
}

#[test]
fn herdr_1_follows_the_daemons_done() {
    let mut inbox = Inbox::default();
    news(&mut inbox, one(Word::Working, 3), false);
    let steps = [
        (Word::Done, 4, Some(News::Done)),
        (Word::Done, 4, None),
        // Worked and finished again between two snapshots.
        (Word::Done, 6, Some(News::Done)),
        (Word::Idle, 7, None),
        (Word::Done, 9, Some(News::Done)),
        (Word::Blocked, 10, Some(News::NeedsYou)),
        (Word::Blocked, 10, None),
        (Word::Blocked, 12, Some(News::NeedsYou)),
        (Word::Working, 13, None),
        // Another client had it on screen: the daemon says Idle.
        (Word::Idle, 14, None),
    ];
    for (at, (word, seq, expected)) in steps.into_iter().enumerate() {
        let got = news(&mut inbox, one(word, seq), false);
        let expected: Vec<_> = expected.map(|news| (news, None)).into_iter().collect();
        assert_eq!(got, expected, "step {at}");
    }
}

#[test]
fn herdr_1_news_never_goes_by_a_turn() {
    let at = |word, seq| {
        let mut batch = one(word, seq);
        batch.reports[0].turn = Some(5);
        batch.reports[0].seen_turn = Some(5);
        batch
    };
    let mut inbox = Inbox::default();
    news(&mut inbox, at(Word::Working, 3), false);
    assert_eq!(
        news(&mut inbox, at(Word::Done, 4), false),
        [(News::Done, None)]
    );
}

#[test]
fn a_banner_says_which_agent_and_why() {
    let mut inbox = Inbox::default();
    news(&mut inbox, two(Word::Working, Some(5)), false);
    let mut batch = two(Word::Blocked, Some(6));
    batch.reports[0].title = "請求書の修正\n".into();
    batch.reports[0].place = "api / 2".into();
    batch.reports[0].blocker = Some(Blocker::Permission);
    assert_eq!(
        inbox.observe(batch, &BTreeSet::new()),
        [Effect::Banner(Banner {
            key: key(Herdr::Two),
            news: News::NeedsYou,
            turn: Some(6),
            title: "請求書の修正".into(),
            place: "api / 2".into(),
            detail: Some("Asks for permission".into()),
        })]
    );
}
