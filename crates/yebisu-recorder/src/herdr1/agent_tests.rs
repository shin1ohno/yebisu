use super::*;

fn agent(terminal: &str, state: &str, change: u64, completion: Option<u64>) -> AgentInfo {
    AgentInfo {
        terminal_id: terminal.to_owned(),
        agent: Some("claude".to_owned()),
        title: Some("fix it".to_owned()),
        agent_status: state.to_owned(),
        state_change_seq: change,
        completion_seq: completion,
        ..AgentInfo::default()
    }
}

fn said(events: &[(String, Event)]) -> Vec<String> {
    let words = events.iter().map(|(terminal, event)| match event {
        Event::Status(Some(status)) if status.state == UNSEEN => {
            format!("{terminal} {}", status.msg)
        }
        Event::Status(Some(status)) => format!("{terminal} {}", status.state),
        Event::Status(None) => format!("{terminal} none"),
        Event::Turn(turn) => format!("{terminal} turn {turn}"),
        other => format!("{other:?}"),
    });
    words.collect()
}

#[test]
fn states_and_turns_are_said_when_they_change() {
    let mut agents = Agents::default();
    let first = agents.look(&[agent("a", "working", 4, None)]);
    assert_eq!(said(&first), ["a working"]);
    let Event::Status(Some(status)) = &first[0].1 else {
        panic!("a status")
    };
    assert_eq!(
        (status.app.as_str(), status.title.as_str()),
        ("claude", "fix it")
    );
    assert_eq!(
        said(&agents.look(&[agent("a", "working", 4, None)])),
        Vec::<String>::new()
    );
    let done = agents.look(&[agent("a", "done", 5, Some(5))]);
    assert_eq!(said(&done), ["a done", "a turn 5"]);
    // The owner looked at it: another word, no other turn.
    assert_eq!(
        said(&agents.look(&[agent("a", "idle", 5, Some(5))])),
        ["a idle"]
    );
    assert_eq!(said(&agents.look(&[])), ["a none"]);
}

#[test]
fn the_counter_belongs_to_all_agents() {
    let mut agents = Agents::default();
    agents.look(&[
        agent("a", "working", 1, None),
        agent("b", "working", 2, None),
    ]);
    // Two changes, one for each: nothing was missed, though both jump by two.
    let both = [
        agent("a", "idle", 3, Some(3)),
        agent("b", "blocked", 4, None),
    ];
    assert_eq!(
        said(&agents.look(&both)),
        ["a idle", "a turn 3", "b blocked"]
    );
}

#[test]
fn changes_nobody_saw_are_marked() {
    let mut agents = Agents::default();
    agents.look(&[agent("a", "working", 1, None), agent("b", "idle", 2, None)]);
    // Three numbers for one agent: two of its states were not seen.
    let one = [agent("a", "working", 5, None), agent("b", "idle", 2, None)];
    assert_eq!(
        said(&agents.look(&one)),
        ["a 2 changes of state were not seen", "a working"]
    );
    // Four numbers for two agents: nobody knows whose the other two were.
    let two = [
        agent("a", "blocked", 8, None),
        agent("b", "working", 9, None),
    ];
    assert_eq!(
        said(&agents.look(&two)),
        [
            "a 0 to 2 changes of state were not seen",
            "a blocked",
            "b 0 to 2 changes of state were not seen",
            "b working",
        ]
    );
}

#[test]
fn a_new_server_counts_from_the_start() {
    let mut agents = Agents::default();
    agents.look(&[agent("a", "working", 900, None)]);
    agents.restart();
    let next = agents.look(&[agent("a", "idle", 2, None)]);
    assert_eq!(said(&next), ["a idle"]);
    assert_eq!(
        said(&agents.look(&[agent("a", "working", 3, None)])),
        ["a working"]
    );
}
