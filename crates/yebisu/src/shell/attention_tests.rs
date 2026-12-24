use super::*;

fn agent(pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    }
}

#[test]
fn an_agent_that_starts_to_wait_goes_last() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    state.arrive(&[agent("b")], now);
    state.arrive(&[agent("a"), agent("b")], now);
    assert!(state.first[&agent("b")].0 < state.first[&agent("a")].0);
    // One that stopped waiting starts again at the end.
    state.arrive(&[agent("a")], now);
    state.arrive(&[agent("a"), agent("b")], now);
    assert!(state.first[&agent("a")].0 < state.first[&agent("b")].0);
}

#[test]
fn a_tap_right_after_the_cards_moved_is_guarded() {
    let guard = Duration::from_millis(350);
    let mut state = AttentionState::default();
    let now = Instant::now();
    state.draws(vec![agent("a"), agent("b")], now);
    assert!(!state.guarded(guard, now));
    // A new card below moves nothing.
    state.draws(vec![agent("a"), agent("b"), agent("c")], now);
    assert!(!state.guarded(guard, now));
    state.draws(vec![agent("b"), agent("c")], now);
    assert!(state.guarded(guard, now));
    assert!(!state.guarded(guard, now + guard));
}

#[test]
fn a_dismissed_inbox_returns_with_the_next_question() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    state.arrive(&[agent("a")], now);
    state.dismiss();
    assert!(state.is_dismissed());
    state.arrive(&[agent("a"), agent("b")], now);
    assert!(!state.is_dismissed());
}
