use super::*;
use crate::shell::HerdrKind;

fn agent(pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    }
}

fn shown(panes: &[&str]) -> History {
    let mut history = History::default();
    for pane in panes {
        history.shows(Some(&agent(pane)), true, Instant::now());
    }
    history
}

#[test]
fn back_goes_the_way_the_user_came() {
    let mut history = shown(&["a", "b", "c"]);
    assert_eq!(history.back(|_| true), Some(agent("b")));
    history.shows(Some(&agent("b")), true, Instant::now());
    // Arriving there is no step forward: the next one back is before it.
    assert_eq!(history.last(|_| true), Some(&agent("a")));
    assert_eq!(history.back(|_| true), Some(agent("a")));
    history.shows(Some(&agent("a")), true, Instant::now());
    assert_eq!(history.back(|_| true), None);
}

#[test]
fn a_closed_agent_is_skipped() {
    let mut history = shown(&["a", "b", "c"]);
    let live = |id: &AgentIdentity| *id != agent("b");
    assert_eq!(history.last(live), Some(&agent("a")));
    assert_eq!(history.back(live), Some(agent("a")));
}

#[test]
fn an_agent_in_passing_is_not_kept() {
    let now = Instant::now();
    let mut history = shown(&["a"]);
    // Another host shows its last agent before the one asked for.
    history.shows(Some(&agent("passing")), false, now);
    assert!(history.settles());
    history.shows(Some(&agent("b")), true, now + Duration::from_millis(60));
    assert_eq!(history.last(|_| true), Some(&agent("a")));
    // One that stays counts without being asked for.
    history.shows(Some(&agent("c")), false, now);
    history.shows(Some(&agent("c")), false, now + SETTLES);
    assert_eq!(history.last(|_| true), Some(&agent("b")));
}

#[test]
fn the_history_is_short() {
    let panes: Vec<_> = (0..60).map(|n| n.to_string()).collect();
    let panes: Vec<_> = panes.iter().map(String::as_str).collect();
    assert_eq!(shown(&panes).before.len(), LENGTH);
}
