//! Seen and unread, as herdr-app's docs/labels.md states them.
use std::collections::BTreeSet;
use yebisu_parity::inbox::{
    AgentKey, Batch, Effect, Group, Herdr, Inbox, Report, Word, is_pinned, seen_turn,
};

fn key(herdr: Herdr) -> AgentKey {
    AgentKey {
        host: "mac".into(),
        herdr,
        pane: "t7".into(),
    }
}

/// One list of `mac` with the one agent `t7`.
fn list(report: Report) -> Batch {
    Batch {
        host: "mac".into(),
        herdr: report.key.herdr,
        epoch: "core-a".into(),
        now_ms: 1_000,
        complete: true,
        reports: vec![report],
    }
}

fn two(word: Word, turn: Option<u64>, seen: Option<u64>) -> Batch {
    let mut report = Report::new(key(Herdr::Two), word);
    report.turn = turn;
    report.seen_turn = seen;
    list(report)
}

fn one(word: Word, seq: u64) -> Batch {
    let mut report = Report::new(key(Herdr::One), word);
    report.seq = seq;
    list(report)
}

fn nobody() -> BTreeSet<AgentKey> {
    BTreeSet::new()
}

fn screen(herdr: Herdr) -> BTreeSet<AgentKey> {
    BTreeSet::from([key(herdr)])
}

fn group(inbox: &Inbox) -> Option<Group> {
    let sections = inbox.sections(&|_| None, &|_| 0);
    let (group, rows) = sections.first()?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].unread, *group == Group::Done);
    assert_eq!(inbox.unread(), usize::from(*group == Group::Done));
    Some(*group)
}

/// Only the `herdr.seen` values an answer asks to write.
fn writes(effects: &[Effect]) -> Vec<u64> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::WriteSeen { key: agent, turn } => {
                assert_eq!(*agent, key(Herdr::Two));
                Some(*turn)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_turn_above_the_seen_label_is_done() {
    for word in [Word::Idle, Word::Done, Word::Unknown] {
        let mut inbox = Inbox::default();
        inbox.observe(two(word, Some(3), Some(2)), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done), "{word:?}");
        inbox.observe(two(word, Some(3), Some(3)), &nobody());
        assert_eq!(group(&inbox), Some(Group::Idle), "{word:?}");
    }
}

#[test]
fn an_agent_started_by_a_client_is_done_after_its_first_turn() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(0), Some(0)), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Idle, Some(1), Some(0)), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
}

#[test]
fn needing_you_and_working_beat_unread() {
    for (word, expected) in [
        (Word::Blocked, Group::NeedsYou),
        (Word::Error, Group::NeedsYou),
        (Word::Working, Group::Working),
    ] {
        let mut inbox = Inbox::default();
        inbox.observe(two(word, Some(9), Some(2)), &nobody());
        assert_eq!(group(&inbox), Some(expected));
    }
}

#[test]
fn a_missing_seen_label_is_not_zero() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(7), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    // What finishes after that is news here, by this iPad's own rule.
    inbox.observe(two(Word::Idle, Some(8), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
}

#[test]
fn the_turn_decides_and_not_the_status_before_it() {
    for seen in [None, Some(4)] {
        let mut inbox = Inbox::default();
        inbox.observe(two(Word::Working, Some(4), seen), &nobody());
        inbox.observe(two(Word::Idle, Some(4), seen), &nobody());
        assert_eq!(group(&inbox), Some(Group::Idle));
        inbox.observe(two(Word::Idle, Some(5), seen), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done));
    }
}

#[test]
fn blocked_to_idle_without_work_keeps_its_turn_and_stays_read() {
    for seen in [None, Some(6)] {
        let mut inbox = Inbox::default();
        inbox.observe(two(Word::Blocked, Some(6), seen), &nobody());
        inbox.observe(two(Word::Idle, Some(6), seen), &nobody());
        assert_eq!(group(&inbox), Some(Group::Idle));
    }
}

#[test]
fn looking_writes_the_turn_once_while_the_agent_stays_on_screen() {
    let mut inbox = Inbox::default();
    let on = screen(Herdr::Two);
    inbox.observe(two(Word::Idle, Some(5), Some(4)), &nobody());
    assert_eq!(
        inbox.viewed(&on),
        [
            Effect::WriteSeen {
                key: key(Herdr::Two),
                turn: 5
            },
            Effect::Save
        ]
    );
    // Shown as read now, and still so while the core has not answered.
    assert_eq!(group(&inbox), Some(Group::Idle));
    assert_eq!(inbox.viewed(&on), []);
    let late = inbox.observe(two(Word::Idle, Some(5), Some(4)), &on);
    assert!(writes(&late).is_empty());
    assert_eq!(group(&inbox), Some(Group::Idle));
    // The core's answer needs no second write.
    let answer = inbox.observe(two(Word::Idle, Some(5), Some(5)), &on);
    assert!(writes(&answer).is_empty());

    // Marked unread on a phone: the screen does not undo it.
    let phone = inbox.observe(two(Word::Idle, Some(5), Some(4)), &on);
    assert!(writes(&phone).is_empty());
    assert_eq!(group(&inbox), Some(Group::Done));
    // Looking again later does.
    assert_eq!(inbox.viewed(&nobody()), []);
    assert_eq!(writes(&inbox.viewed(&on)), [5]);
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn each_new_turn_on_screen_is_written() {
    let mut inbox = Inbox::default();
    let on = screen(Herdr::Two);
    let first = inbox.observe(two(Word::Idle, Some(5), Some(5)), &on);
    assert!(writes(&first).is_empty());
    let working = inbox.observe(two(Word::Working, Some(5), Some(5)), &on);
    assert!(writes(&working).is_empty());
    let status = inbox.observe(two(Word::Idle, Some(5), Some(5)), &on);
    assert!(writes(&status).is_empty());
    let turn = inbox.observe(two(Word::Idle, Some(6), Some(5)), &on);
    assert_eq!(writes(&turn), [6]);
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn looking_joins_an_agent_without_the_label() {
    let on = screen(Herdr::Two);
    for turn in [0, 7] {
        let mut inbox = Inbox::default();
        let effects = inbox.observe(two(Word::Idle, Some(turn), None), &on);
        assert_eq!(writes(&effects), [turn]);
    }
}

#[test]
fn looking_never_lowers_the_label() {
    let mut inbox = Inbox::default();
    let effects = inbox.observe(two(Word::Idle, Some(5), Some(9)), &screen(Herdr::Two));
    assert_eq!(effects, []);
}

#[test]
fn only_known_agents_can_be_looked_at_or_marked() {
    let mut inbox = Inbox::default();
    assert_eq!(inbox.viewed(&screen(Herdr::Two)), []);
    assert_eq!(inbox.mark_read(&key(Herdr::Two)), []);
    assert_eq!(inbox.mark_unread(&key(Herdr::Two)), []);
    // It was not on screen for this turn yet, so its first look counts.
    inbox.observe(two(Word::Idle, Some(5), Some(4)), &nobody());
    assert_eq!(writes(&inbox.viewed(&screen(Herdr::Two))), [5]);
}

#[test]
fn mark_read_writes_the_turn() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Done, Some(5), Some(2)), &nobody());
    let effects = inbox.mark_read(&key(Herdr::Two));
    assert_eq!(writes(&effects), [5]);
    assert_eq!(effects.last(), Some(&Effect::Save));
    assert_eq!(group(&inbox), Some(Group::Idle));
    assert_eq!(inbox.mark_read(&key(Herdr::Two)), []);
}

#[test]
fn mark_unread_writes_the_turn_before() {
    for seen in [None, Some(5), Some(9)] {
        let mut inbox = Inbox::default();
        inbox.observe(two(Word::Idle, Some(5), seen), &nobody());
        assert!(inbox.can_mark_unread(&key(Herdr::Two)));
        assert_eq!(writes(&inbox.mark_unread(&key(Herdr::Two))), [4]);
        assert_eq!(group(&inbox), Some(Group::Done));
        // Already unread: a second write could only raise the label.
        assert!(!inbox.can_mark_unread(&key(Herdr::Two)));
        assert_eq!(inbox.mark_unread(&key(Herdr::Two)), []);
    }
}

#[test]
fn mark_unread_does_nothing_when_the_label_is_already_lower() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(5), Some(2)), &nobody());
    assert_eq!(inbox.mark_unread(&key(Herdr::Two)), []);
}

#[test]
fn a_busy_agent_is_not_marked_unread() {
    for word in [Word::Working, Word::Blocked, Word::Error] {
        let mut inbox = Inbox::default();
        inbox.observe(two(word, Some(5), Some(5)), &nobody());
        assert!(!inbox.can_mark_unread(&key(Herdr::Two)));
        assert_eq!(inbox.mark_unread(&key(Herdr::Two)), []);
    }
}

#[test]
fn nothing_is_marked_unread_at_turn_zero() {
    for seen in [None, Some(0)] {
        let mut inbox = Inbox::default();
        inbox.observe(two(Word::Idle, Some(0), seen), &nobody());
        assert!(!inbox.can_mark_unread(&key(Herdr::Two)));
        assert_eq!(inbox.mark_unread(&key(Herdr::Two)), []);
        assert_eq!(group(&inbox), Some(Group::Idle));
    }
}

#[test]
fn a_mark_unread_here_holds_until_the_person_looks_again() {
    let mut inbox = Inbox::default();
    let on = screen(Herdr::Two);
    inbox.observe(two(Word::Idle, Some(5), Some(5)), &on);
    assert_eq!(writes(&inbox.mark_unread(&key(Herdr::Two))), [4]);
    // Still on screen, with the core's old label and then its new one.
    for label in [5, 4] {
        let effects = inbox.observe(two(Word::Idle, Some(5), Some(label)), &on);
        assert!(writes(&effects).is_empty());
        assert_eq!(group(&inbox), Some(Group::Done));
    }
    inbox.viewed(&nobody());
    assert_eq!(writes(&inbox.viewed(&on)), [5]);
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn looking_again_before_the_core_answered_a_mark_unread_still_writes() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(5), Some(5)), &nobody());
    assert_eq!(writes(&inbox.mark_unread(&key(Herdr::Two))), [4]);
    assert_eq!(writes(&inbox.viewed(&screen(Herdr::Two))), [5]);
}

#[test]
fn the_last_writer_wins() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(5), Some(5)), &nobody());
    inbox.mark_unread(&key(Herdr::Two));
    inbox.observe(two(Word::Idle, Some(5), Some(4)), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.observe(two(Word::Idle, Some(5), Some(5)), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn a_label_that_goes_missing_keeps_what_it_said() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(5), Some(3)), &nobody());
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.mark_read(&key(Herdr::Two));
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Idle, Some(6), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
}

#[test]
fn a_label_above_the_turn_that_goes_missing_hides_no_later_turn() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(5), Some(9)), &nobody());
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Idle, Some(6), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
}

#[test]
fn a_restarted_or_deleted_host_is_looked_at_anew() {
    let on = screen(Herdr::Two);
    let mut inbox = Inbox::default();
    let first = inbox.observe(two(Word::Idle, Some(5), Some(4)), &on);
    assert_eq!(writes(&first), [5]);
    let mut restarted = two(Word::Idle, Some(5), Some(4));
    restarted.epoch = "core-b".into();
    assert_eq!(writes(&inbox.observe(restarted.clone(), &on)), [5]);
    inbox.forget("mac", Herdr::Two);
    assert_eq!(writes(&inbox.observe(restarted, &on)), [5]);
}

#[test]
fn a_turn_that_goes_back_forgets_what_was_read() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(3), None), &nobody());
    inbox.observe(two(Word::Idle, Some(9), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn a_turn_that_goes_back_is_another_terminal() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(9), None), &nobody());
    inbox.observe(two(Word::Idle, Some(2), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Idle, Some(3), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
}

#[test]
fn without_turns_a_finish_nobody_watched_is_done() {
    for (before, after) in [
        (Word::Working, Word::Idle),
        (Word::Working, Word::Done),
        (Word::Blocked, Word::Idle),
    ] {
        let mut inbox = Inbox::default();
        inbox.observe(two(before, None, None), &nobody());
        inbox.observe(two(after, None, None), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done), "{before:?} {after:?}");
        // It holds until someone looks; there is no turn to write.
        inbox.observe(two(after, None, None), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done));
        assert_eq!(inbox.viewed(&screen(Herdr::Two)), [Effect::Save]);
        assert_eq!(group(&inbox), Some(Group::Idle));
    }
}

#[test]
fn without_turns_a_watched_finish_or_a_first_list_is_idle() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Done, None, None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Working, None, None), &nobody());
    inbox.observe(two(Word::Done, None, None), &screen(Herdr::Two));
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Error, None, None), &nobody());
    inbox.observe(two(Word::Idle, None, None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn without_turns_new_work_clears_the_old_finish() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Working, None, None), &nobody());
    inbox.observe(two(Word::Idle, None, None), &nobody());
    inbox.observe(two(Word::Working, None, None), &nobody());
    // This finish was watched; the one before it is no longer news.
    inbox.observe(two(Word::Idle, None, None), &screen(Herdr::Two));
    inbox.observe(two(Word::Idle, None, None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn without_turns_mark_unread_stays_here() {
    let mut inbox = Inbox::default();
    let on = screen(Herdr::Two);
    inbox.observe(two(Word::Idle, None, None), &on);
    assert_eq!(inbox.mark_unread(&key(Herdr::Two)), [Effect::Save]);
    assert_eq!(inbox.viewed(&on), []);
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.viewed(&nobody());
    assert_eq!(inbox.viewed(&on), [Effect::Save]);
    assert_eq!(group(&inbox), Some(Group::Idle));
    // A working agent has nothing to mark.
    inbox.observe(two(Word::Working, None, None), &nobody());
    assert_eq!(inbox.mark_unread(&key(Herdr::Two)), []);
}

#[test]
fn a_turn_that_starts_or_stops_arriving_changes_no_answer() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Idle, Some(5), Some(4)), &nobody());
    inbox.observe(two(Word::Idle, None, None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.mark_read(&key(Herdr::Two));
    inbox.observe(two(Word::Idle, None, None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn a_finish_before_the_first_turn_stays_unread() {
    let mut inbox = Inbox::default();
    inbox.observe(two(Word::Working, None, None), &nobody());
    inbox.observe(two(Word::Idle, None, None), &nobody());
    inbox.observe(two(Word::Idle, Some(5), None), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    assert_eq!(writes(&inbox.mark_read(&key(Herdr::Two))), [5]);
}

#[test]
fn herdr_1_done_is_unread_from_the_first_list() {
    let mut inbox = Inbox::default();
    inbox.observe(one(Word::Done, 9), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    assert_eq!(inbox.mark_read(&key(Herdr::One)), [Effect::Save]);
    assert_eq!(group(&inbox), Some(Group::Idle));
    // The daemon still says Done about the same change.
    inbox.observe(one(Word::Done, 9), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
    inbox.observe(one(Word::Done, 11), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    // Seen on another client.
    inbox.observe(one(Word::Idle, 12), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn herdr_1_looking_marks_read_once_and_writes_no_label() {
    let mut inbox = Inbox::default();
    let on = screen(Herdr::One);
    assert_eq!(inbox.observe(one(Word::Done, 9), &on), [Effect::Save]);
    assert_eq!(group(&inbox), Some(Group::Idle));
    assert_eq!(inbox.mark_unread(&key(Herdr::One)), [Effect::Save]);
    assert_eq!(inbox.observe(one(Word::Done, 9), &on), []);
    assert_eq!(group(&inbox), Some(Group::Done));
    inbox.viewed(&nobody());
    assert_eq!(inbox.viewed(&on), [Effect::Save]);
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn herdr_1_an_idle_agent_can_be_marked_unread() {
    let mut inbox = Inbox::default();
    inbox.observe(one(Word::Idle, 9), &nobody());
    assert!(inbox.can_mark_unread(&key(Herdr::One)));
    assert_eq!(inbox.mark_unread(&key(Herdr::One)), [Effect::Save]);
    assert_eq!(group(&inbox), Some(Group::Done));
    // Work since then makes the mark old.
    inbox.observe(one(Word::Working, 10), &nobody());
    inbox.observe(one(Word::Idle, 11), &nobody());
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn herdr_1_nothing_to_mark_before_the_first_change_or_while_busy() {
    for (word, seq) in [(Word::Idle, 0), (Word::Working, 3), (Word::Blocked, 3)] {
        let mut inbox = Inbox::default();
        inbox.observe(one(word, seq), &nobody());
        assert!(!inbox.can_mark_unread(&key(Herdr::One)));
        assert_eq!(inbox.mark_unread(&key(Herdr::One)), []);
    }
}

#[test]
fn herdr_1_ignores_turns() {
    let mut report = Report::new(key(Herdr::One), Word::Idle);
    report.turn = Some(5);
    report.seen_turn = Some(1);
    let mut inbox = Inbox::default();
    assert_eq!(inbox.observe(list(report), &screen(Herdr::One)), []);
    assert_eq!(group(&inbox), Some(Group::Idle));
}

#[test]
fn labels_are_read_as_the_official_app_reads_them() {
    assert_eq!(seen_turn(Some("12")), Some(12));
    assert_eq!(seen_turn(Some("0")), Some(0));
    for bad in ["", " 12", "-1", "1.0", "99999999999999999999", "十二"] {
        assert_eq!(seen_turn(Some(bad)), None, "{bad:?}");
    }
    assert_eq!(seen_turn(None), None);
    assert!(is_pinned(Some("1")));
    assert!(is_pinned(Some("0")));
    assert!(!is_pinned(Some("")));
    assert!(!is_pinned(None));
}

#[test]
fn without_turns_a_failure_nobody_watched_stays_unread_when_it_goes_idle() {
    for before in [Word::Working, Word::Blocked] {
        let mut inbox = Inbox::default();
        inbox.observe(two(before, None, None), &nobody());
        inbox.observe(two(Word::Error, None, None), &nobody());
        assert_eq!(group(&inbox), Some(Group::NeedsYou));
        inbox.observe(two(Word::Idle, None, None), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done), "{before:?}");

        // Watched as it failed, or looked at after that: read.
        let on = screen(Herdr::Two);
        let mut watched = Inbox::default();
        watched.observe(two(before, None, None), &nobody());
        let mut later = watched.clone();
        watched.observe(two(Word::Error, None, None), &on);
        later.observe(two(Word::Error, None, None), &nobody());
        assert_eq!(later.viewed(&on), [Effect::Save]);
        // On screen all the time.
        let mut always = Inbox::default();
        always.observe(two(before, None, None), &on);
        always.observe(two(Word::Error, None, None), &on);
        for mut inbox in [watched, later, always] {
            inbox.observe(two(Word::Idle, None, None), &nobody());
            assert_eq!(group(&inbox), Some(Group::Idle), "{before:?}");
        }
    }
}

#[test]
fn herdr_1_seen_on_another_client_ends_a_mark_unread() {
    let mut inbox = Inbox::default();
    inbox.observe(one(Word::Done, 9), &nobody());
    inbox.mark_read(&key(Herdr::One));
    inbox.mark_unread(&key(Herdr::One));
    inbox.observe(one(Word::Done, 9), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
    // The daemon turns Done into Idle when a client shows it; that is no
    // state change, so the number stays.
    assert_eq!(inbox.observe(one(Word::Idle, 9), &nobody()), [Effect::Save]);
    assert_eq!(group(&inbox), Some(Group::Idle));
    // A list from before that does not bring it back.
    let mut stale = Inbox::default();
    stale.observe(one(Word::Done, 9), &nobody());
    stale.mark_read(&key(Herdr::One));
    stale.observe(one(Word::Idle, 9), &nobody());
    stale.observe(one(Word::Done, 9), &nobody());
    assert_eq!(group(&stale), Some(Group::Idle));
    // Marked after that, it holds.
    inbox.mark_unread(&key(Herdr::One));
    inbox.observe(one(Word::Idle, 9), &nobody());
    assert_eq!(group(&inbox), Some(Group::Done));
}

/// A Codex that only loads its tools again says "working" for 75 ms; the
/// core counts a turn, but nothing was asked and nothing is new.
#[test]
fn issue_641_an_agent_that_blinked_did_not_finish() {
    let at = |batch: Batch, now_ms: u64| Batch { now_ms, ..batch };
    for turns in [true, false] {
        let two = |word, turn| two(word, turns.then_some(turn), turns.then_some(19));
        let mut inbox = Inbox::default();
        inbox.observe(at(two(Word::Idle, 19), 1_000), &nobody());
        assert!(
            inbox
                .observe(at(two(Word::Working, 19), 5_000), &nobody())
                .is_empty()
        );
        let effects = inbox.observe(at(two(Word::Idle, 20), 5_075), &nobody());
        assert_eq!(group(&inbox), Some(Group::Idle), "turns: {turns}");
        let told = effects
            .iter()
            .any(|effect| matches!(effect, Effect::Banner(_)));
        assert!(!told, "{effects:?}");
        let row = inbox.sections(&|_| None, &|_| 0);
        assert_eq!(row[0].1[0].since_ms, 0, "the row keeps its place");

        // Real work after it is news.
        inbox.observe(at(two(Word::Working, 20), 10_000), &nobody());
        let effects = inbox.observe(at(two(Word::Idle, 21), 15_000), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done), "turns: {turns}");
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::Banner(_)))
        );

        // A blink of an agent nobody has read yet does not read it.
        inbox.observe(at(two(Word::Working, 21), 20_000), &nobody());
        let effects = inbox.observe(at(two(Word::Idle, 22), 20_075), &nobody());
        assert_eq!(group(&inbox), Some(Group::Done), "turns: {turns}");
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::Banner(_)))
        );
    }
}
