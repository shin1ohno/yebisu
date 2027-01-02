use super::*;
use crate::shell::{
    sidebar::{AgentRow, agent_icon::AgentIcon},
    sidebar_status::SidebarStatus,
};

const PAUSE: Duration = Duration::from_millis(700);
const HOLD: Duration = Duration::from_millis(500);

fn agent(pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    }
}

fn waiting(pane: &str) -> Waiting {
    Waiting {
        line: AgentLine {
            row: AgentRow {
                identity: agent(pane),
                name: pane.into(),
                tab: 1,
                status: SidebarStatus::NeedsYou,
                received: 0,
                icon: AgentIcon::from_app(None),
            },
            shown: pane.into(),
            space: None,
            space_id: None,
        },
        boot: "boot".into(),
        generation: 1,
        since: Duration::ZERO,
        ask: None,
        report: String::new(),
        sent: None,
    }
}

fn seen(shown: &str, waits: bool, others: &[&str]) -> Now {
    Now {
        agent: Some(agent(shown)),
        waits,
        choices_gone: waits.then_some(false),
        others: others.iter().map(|pane| waiting(pane)).collect(),
    }
}

/// `a` waits on the terminal and was answered with `typed` at `now`.
fn answered(typed: &[Typed], now: Instant) -> AdvanceState {
    let mut state = AdvanceState {
        waits: true,
        ..AdvanceState::default()
    };
    for typed in typed {
        state.typed(&agent("a"), true, *typed, now);
    }
    state
}

fn opened(open: Option<Waiting>) -> Option<AgentIdentity> {
    open.map(|to| to.line.row.identity)
}

#[test]
fn the_longest_waiting_agent_opens_after_the_pause() {
    let start = Instant::now();
    let mut state = answered(&[Typed::Choice], start);
    // Nothing while the host still says that it waits.
    assert!(
        state
            .tick(&seen("a", true, &["b", "c"]), start + TAIL)
            .is_none()
    );
    let working = seen("a", false, &["b", "c"]);
    let heard = start + Duration::from_secs(1);
    assert!(state.tick(&working, heard).is_none());
    assert!(matches!(state.step, Step::Leaving { .. }));
    let early = heard + PAUSE - Duration::from_millis(1);
    assert!(state.tick(&working, early).is_none());
    let open = state.tick(&working, heard + PAUSE);
    assert_eq!(opened(open), Some(agent("b")));
}

#[test]
fn nobody_else_waits_then_nothing_opens() {
    let start = Instant::now();
    let mut state = answered(&[Typed::Choice], start);
    let alone = seen("a", false, &[]);
    assert!(state.tick(&alone, start + TAIL).is_none());
    // One that starts to wait later is no reason to change the screen.
    let later = seen("a", false, &["b"]);
    assert!(state.tick(&later, start + Duration::from_secs(5)).is_none());
    assert_eq!(state.step, Step::Rest);
}

#[test]
fn an_agent_that_was_not_answered_here_keeps_the_screen() {
    let mut state = AdvanceState::default();
    let start = Instant::now();
    assert!(state.tick(&seen("a", true, &["b"]), start).is_none());
    assert!(
        state
            .tick(&seen("a", false, &["b"]), start + PAUSE * 3)
            .is_none()
    );
    assert_eq!(state.step, Step::Rest);
    // An answer long ago that changed nothing is not one.
    let mut state = answered(&[Typed::Choice], start);
    assert!(
        state
            .tick(&seen("a", false, &["b"]), start + FORGET)
            .is_none()
    );
    assert_eq!(state.step, Step::Rest);
}

#[test]
fn text_that_was_not_sent_keeps_the_screen() {
    let start = Instant::now();
    let after = start + Duration::from_secs(1);
    let working = seen("a", false, &["b"]);
    let mut state = answered(&[Typed::Choice, Typed::Text], start);
    assert!(state.tick(&working, after).is_none());
    assert_eq!(state.step, Step::Rest);
    // Sent with Return, it is an answer like any other.
    let mut state = answered(&[Typed::Text, Typed::Submit], start);
    assert!(state.tick(&working, after).is_none());
    assert!(matches!(state.step, Step::Leaving { .. }));
}

#[test]
fn writing_on_during_the_pause_stays() {
    let start = Instant::now();
    let after = start + Duration::from_secs(1);
    let working = seen("a", false, &["b"]);
    let mut state = answered(&[Typed::Letter], start);
    state.tick(&working, after);
    // Return after `y` belongs to the answer.
    state.typed(&agent("a"), false, Typed::Submit, after);
    assert!(matches!(state.step, Step::Leaving { .. }));
    state.typed(&agent("a"), false, Typed::Text, after);
    assert_eq!(state.step, Step::Rest);
}

#[test]
fn a_second_question_of_the_same_agent_stays() {
    let start = Instant::now();
    let after = start + Duration::from_secs(1);
    let mut state = answered(&[Typed::Choice], start);
    state.tick(&seen("a", false, &["b"]), after);
    assert!(
        state
            .tick(&seen("a", true, &["b"]), after + PAUSE)
            .is_none()
    );
    assert_eq!(state.step, Step::Rest);
}

#[test]
fn another_name_is_there_to_read_for_the_whole_pause() {
    let start = Instant::now();
    let after = start + Duration::from_secs(1);
    let mut state = answered(&[Typed::Choice], start);
    state.tick(&seen("a", false, &["b", "c"]), after);
    // `b` was answered elsewhere just before its turn.
    let left = seen("a", false, &["c"]);
    assert!(state.tick(&left, after + PAUSE).is_none());
    let open = state.tick(&left, after + PAUSE * 2);
    assert_eq!(opened(open), Some(agent("c")));
}

#[test]
fn a_moment_without_a_screen_changes_nothing() {
    let start = Instant::now();
    let mut state = answered(&[Typed::Choice], start);
    let step = state.step.clone();
    assert!(state.tick(&Now::default(), start + TAIL).is_none());
    assert_eq!(state.step, step);
}

#[test]
fn keys_are_held_until_the_next_agent_has_been_in_view() {
    let start = Instant::now();
    let mut state = AdvanceState::default();
    state.arriving(agent("b"), start);
    // The old screen, then none, then another agent of the new host.
    for on_the_way in [seen("a", false, &[]), Now::default(), seen("x", true, &[])] {
        state.tick(&on_the_way, start + HOLD * 2);
        assert!(state.holds());
    }
    let here = seen("b", true, &[]);
    let shown = start + HOLD * 3;
    state.tick(&here, shown);
    state.tick(&here, shown + HOLD - Duration::from_millis(1));
    assert!(state.holds());
    state.tick(&here, shown + HOLD);
    assert!(!state.holds());
    // One that never comes does not take the keyboard for good.
    state.arriving(agent("b"), start);
    state.tick(&seen("a", false, &[]), start + LOST);
    assert!(!state.holds());
}

#[test]
fn a_users_own_choice_ends_the_change() {
    let start = Instant::now();
    let mut state = AdvanceState::default();
    state.arriving(agent("b"), start);
    state.asks_for(Some(agent("c")));
    assert!(!state.holds());
    assert_eq!(state.asked.map(|(id, _)| id), Some(agent("c")));
}

#[test]
fn typed_input_is_told_from_the_pointer_and_releases() {
    let key = |code, kind| ClientPaneInputEvent::Key {
        code,
        modifiers: 0,
        kind,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    };
    let text = |text: &str| ClientPaneInputEvent::TextCommit(text.into());
    let press = ClientKeyKind::Press;
    assert_eq!(typed(&text("y"), None), Some(Typed::Letter));
    assert_eq!(typed(&text("3"), None), Some(Typed::Letter));
    assert_eq!(typed(&text("はい"), None), Some(Typed::Text));
    assert_eq!(
        typed(&key(ClientKeyCode::Enter, press), None),
        Some(Typed::Submit)
    );
    assert_eq!(
        typed(&key(ClientKeyCode::Up, press), None),
        Some(Typed::Text)
    );
    assert_eq!(
        typed(&key(ClientKeyCode::Enter, ClientKeyKind::Release), None),
        None
    );
}
