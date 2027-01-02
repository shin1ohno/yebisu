#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{
    super::question::{Question, Seen},
    Look, Timing, Waits,
};
use crate::{
    herdr::directory,
    source::{AgentKey, Episode, SourceEvent},
    terminals::Blocked,
};
use yebisu_bell_core::fleet::{AgentState, MAX_AGENTS};

fn key(name: &str) -> AgentKey {
    AgentKey::Session(name.to_owned())
}

fn agent(name: &str, state: AgentState, turn: u64) -> directory::Seen {
    directory::Seen {
        key: key(name),
        name: name.to_owned(),
        place: "p".to_owned(),
        state,
        turn,
        reports: 0,
        told: None,
        folder: None,
        session: None,
    }
}

fn waits() -> Waits {
    Waits::new(Timing {
        grace_ms: 1_500,
        look_ms: 700,
        lifetime_ms: 10,
    })
}

const NOBODY: fn(&AgentKey) -> bool = |_| false;

/// Short words for events, without the lists of agents.
fn words(events: Vec<SourceEvent>) -> Vec<String> {
    events
        .into_iter()
        .filter_map(|event| match event {
            SourceEvent::Asked {
                episode: Episode(number),
                seen_mono_ms,
                ..
            } => Some(format!("asked {number} at {seen_mono_ms}")),
            SourceEvent::Ended {
                episode: Episode(number),
                how,
                ..
            } => Some(format!("ended {number} {how:?}")),
            SourceEvent::Resumed {
                episode: Episode(number),
                ..
            } => Some(format!("resumed {number}")),
            SourceEvent::Folder {
                episode: Episode(number),
                ..
            } => Some(format!("folder {number}")),
            SourceEvent::Agents { .. } => None,
            SourceEvent::Moved { .. } => Some("moved".to_owned()),
            SourceEvent::Proved { .. } => Some("proved".to_owned()),
            SourceEvent::Gap { .. } | SourceEvent::Unreadable { .. } => Some("gap".to_owned()),
        })
        .collect()
}

fn question(text: &str) -> Seen {
    let mut question = Question::unread();
    question.mark = Some(super::super::question::Mark::of(text));
    Seen::Question(question)
}

/// A look that found `text` although the agent seems not to wait.
fn doubtful() -> Seen {
    let mark = super::super::question::Mark::of("text");
    Seen::Doubtful(Question::new("text", &Blocked::Covered, mark))
}

/// One look now, which finds `seen`, or that it is what was asked.
fn look(waits: &mut Waits, now: u64, seen: Seen) -> Vec<String> {
    let looks = waits.start_looks(now, false);
    let [look] = &*looks else {
        panic!("{} looks at {now}", looks.len())
    };
    let seen = match (&look.known, seen) {
        (Some(known), Seen::Question(new)) if known.same(new.mark.as_ref().unwrap()) => Seen::Same,
        (_, seen) => seen,
    };
    words(waits.looked(look, seen, now))
}

/// Waits whose agent `a` was asked about as episode 2 at 1,500.
fn asked() -> Waits {
    let mut waits = waits();
    let blocked = [agent("a", AgentState::Waiting, 1)];
    assert!(words(waits.update(&blocked, NOBODY, 0)).is_empty());
    assert_eq!(waits.due(), Some(1_500));
    assert!(waits.start_looks(1_499, false).is_empty());
    assert_eq!(look(&mut waits, 1_500, question("one")), ["asked 2 at 0"]);
    waits
}

#[test]
fn a_wait_is_asked_once_and_ends_once() {
    let mut waits = asked();
    let blocked = [agent("a", AgentState::Waiting, 1)];
    assert!(waits.update(&blocked, NOBODY, 1_600).is_empty());
    assert_eq!(waits.due(), Some(2_200));
    assert!(look(&mut waits, 2_200, Seen::Same).is_empty());
    let working = [agent("a", AgentState::Working, 2)];
    let ends = words(waits.update(&working, NOBODY, 2_300));
    assert_eq!(ends, ["ended 2 AnsweredAtTerminal", "resumed 2"]);
    assert!(words(waits.update(&working, NOBODY, 2_400)).is_empty());
    assert_eq!(waits.due(), None);
}

#[test]
fn a_state_that_came_back_between_two_looks_is_a_new_wait() {
    let mut waits = asked();
    let again = [agent("a", AgentState::Waiting, 3)];
    let ends = words(waits.update(&again, NOBODY, 5_000));
    assert_eq!(ends, ["ended 2 AnsweredAtTerminal"]);
    assert_eq!(waits.due(), Some(6_500));
    assert_eq!(
        look(&mut waits, 6_500, question("one")),
        ["asked 4 at 5000"]
    );
    assert_eq!(
        words(waits.update(&[], NOBODY, 7_000)),
        ["ended 4 Withdrawn"]
    );
}

#[test]
fn a_look_that_comes_back_too_late_changes_nothing() {
    let mut waits = waits();
    let blocked = |turn| [agent("a", AgentState::Waiting, turn)];
    waits.update(&blocked(1), NOBODY, 0);
    let [first] = &*waits.start_looks(1_500, false) else {
        panic!()
    };
    waits.update(&blocked(2), NOBODY, 1_600);
    assert!(waits.looked(first, question("old"), 1_700).is_empty());
    let [second] = &*waits.start_looks(3_100, false) else {
        panic!()
    };
    let twice = Look::clone(second);
    assert_eq!(waits.looked(second, question("new"), 3_200).len(), 1);
    assert!(waits.looked(&twice, question("new"), 3_300).is_empty());
}

#[test]
fn a_claim_holds_the_question_back_and_takes_it_back() {
    let mut waits = waits();
    let blocked = [agent("a", AgentState::Waiting, 1)];
    let claimed = |found: &AgentKey| *found == key("a");
    waits.update(&blocked, claimed, 0);
    assert_eq!(waits.due(), None);
    // Released while the server still says blocked: the grace starts again.
    waits.update(&blocked, NOBODY, 10_000);
    assert_eq!(waits.due(), Some(11_500));
    let [look] = &*waits.start_looks(11_500, false) else {
        panic!()
    };
    // Claimed while the screen was being read.
    waits.update(&blocked, claimed, 11_510);
    assert!(waits.looked(look, question("one"), 11_520).is_empty());
    waits.update(&blocked, NOBODY, 12_000);
    let [look] = &*waits.start_looks(13_500, false) else {
        panic!()
    };
    assert_eq!(words(waits.looked(look, question("one"), 13_500)).len(), 1);
    let ends = words(waits.update(&blocked, claimed, 14_000));
    assert_eq!(ends, ["ended 3 Withdrawn"]);
}

/// Looks that find `text` until something is reported, and what that is.
fn until_told(waits: &mut Waits, now: &mut u64, text: &str) -> (usize, Vec<String>) {
    for looks in 1..100 {
        *now += 700;
        let events = look(waits, *now, question(text));
        if !events.is_empty() {
            return (looks, events);
        }
    }
    (100, Vec::new())
}

#[test]
fn another_question_on_the_screen_must_stand_still_first() {
    let mut waits = asked();
    // Something that changes by itself: every look finds another line.
    for (step, now) in (1..=20_u64).map(|step| (step, 1_500 + step * 700)) {
        let seen = question(&format!("step-{step}"));
        assert!(look(&mut waits, now, seen).is_empty(), "{now}");
    }
    let mut now = 15_500;
    let (looks, events) = until_told(&mut waits, &mut now, "two");
    assert_eq!(looks, 3);
    // Nobody saw an answer.
    assert_eq!(events, ["ended 2 Withdrawn", "asked 26 at 16200"]);
    // Each one that follows needs twice the time, and there are few of them.
    assert_eq!(until_told(&mut waits, &mut now, "three").0, 5);
    assert_eq!(until_told(&mut waits, &mut now, "four").0, 8);
    assert_eq!(until_told(&mut waits, &mut now, "five"), (100, Vec::new()));
}

#[test]
fn a_screen_that_cannot_be_read_is_tried_again_and_asked_about_once() {
    let mut waits = waits();
    waits.update(&[agent("a", AgentState::Waiting, 1)], NOBODY, 0);
    assert!(look(&mut waits, 1_500, Seen::Nothing).is_empty());
    // The second try worked: the question has its text.
    let events = look(&mut waits, 1_800, question("one"));
    assert_eq!(events, ["asked 3 at 0"]);

    let mut waits = self::waits();
    waits.update(&[agent("a", AgentState::Waiting, 1)], NOBODY, 0);
    for now in [1_500, 1_800, 2_100] {
        assert!(look(&mut waits, now, Seen::Nothing).is_empty());
    }
    assert_eq!(look(&mut waits, 2_400, Seen::Nothing), ["asked 5 at 0"]);
    // Read at last: the same question, not a second notice ...
    let mut now = 2_400;
    assert_eq!(until_told(&mut waits, &mut now, "one"), (100, Vec::new()));
    // ... and a later one is told from it.
    let (_, events) = until_told(&mut waits, &mut now, "two");
    assert_eq!(events[0], "ended 5 Withdrawn");
}

#[test]
fn a_new_report_is_looked_at_without_delay() {
    let mut waits = asked();
    let mut again = agent("a", AgentState::Waiting, 1);
    again.reports = 1;
    assert!(waits.update(&[again], NOBODY, 1_550).is_empty());
    assert_eq!(waits.due(), Some(1_550));
}

#[test]
fn a_doubtful_state_is_asked_about_in_the_end() {
    let mut waits = waits();
    waits.update(&[agent("a", AgentState::Waiting, 1)], NOBODY, 0);
    for now in [1_500, 1_800, 2_100] {
        assert!(look(&mut waits, now, doubtful()).is_empty());
    }
    let [last] = &*waits.start_looks(2_400, false) else {
        panic!()
    };
    let events = waits.looked(last, doubtful(), 2_400);
    // With what was on the screen, not empty.
    assert!(matches!(&*events, [SourceEvent::Asked { ask, .. }] if ask.body == "text"));
}

#[test]
fn the_list_is_sent_when_it_changes_and_keeps_those_who_wait() {
    let mut waits = waits();
    let list = |events: Vec<SourceEvent>| match events.into_iter().next_back() {
        Some(SourceEvent::Agents { agents, .. }) => Some(agents),
        _ => None,
    };
    assert_eq!(list(waits.update(&[], NOBODY, 0)), Some(Vec::new()));
    assert_eq!(list(waits.update(&[], NOBODY, 1)), None);
    let mut many: Vec<_> = (0..MAX_AGENTS + 20)
        .map(|number| agent(&number.to_string(), AgentState::Idle, 0))
        .collect();
    many.push(agent("last", AgentState::Waiting, 0));
    let shown = list(waits.update(&many, NOBODY, 2)).unwrap();
    assert_eq!(shown.len(), MAX_AGENTS);
    assert_eq!(shown[0].name, "last");
}

/// Another source lost its terminal when a pane was moved. What turns up then is
/// not told as a new question until that source has found it.
#[test]
fn an_agent_that_somebody_looks_for_is_not_asked_about() {
    let mut waits = waits();
    let moved = [agent("b", AgentState::Waiting, 1)];
    assert!(words(waits.update(&moved, NOBODY, 0)).is_empty());
    for now in [1_500, 1_800, 5_900] {
        assert!(waits.start_looks(now, true).is_empty(), "{now}");
    }
    let claimed = |asked: &AgentKey| *asked == key("b");
    assert!(words(waits.update(&moved, claimed, 5_950)).is_empty());
    assert_eq!(waits.due(), None);
    // One that nobody finds is somebody else's after all.
    let mut waits = self::waits();
    waits.update(&moved, NOBODY, 0);
    assert!(waits.start_looks(5_900, true).is_empty());
    assert_eq!(waits.start_looks(6_300, true).len(), 1);
}
