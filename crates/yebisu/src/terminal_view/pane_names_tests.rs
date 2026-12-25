use super::*;
use sheprd_client::protocol::ClientShellAgent;

/// A snapshot whose panes `p1`, `p2`, ... run `agents`: name, terminal title
/// and program.
fn snapshot(agents: &[(Option<&str>, Option<&str>, Option<&str>)]) -> ClientShellSnapshot {
    let mut snapshot: ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("{e}"));
    let pane = snapshot.panes[0].clone();
    let agent = ClientShellAgent {
        name: None,
        display_agent: None,
        terminal_title_stripped: None,
        ..snapshot.agents[0].clone()
    };
    let id = |index: usize| format!("p{}", index + 1);
    snapshot.panes = (0..agents.len())
        .map(|index| {
            let mut pane = pane.clone();
            pane.pane_id = id(index);
            pane.label = None;
            pane
        })
        .collect();
    snapshot.agents = agents
        .iter()
        .enumerate()
        .map(|(index, (name, title, program))| {
            let mut agent = agent.clone();
            agent.pane_id = id(index);
            agent.name = name.map(str::to_owned);
            agent.terminal_title_stripped = title.map(str::to_owned);
            agent.display_agent = program.map(str::to_owned);
            agent
        })
        .collect();
    snapshot
}

const CLAUDE: Option<&str> = Some("Claude Code");

#[test]
fn issue_747_two_panes_of_one_program_have_their_own_names() {
    let mut snapshot = snapshot(&[
        (Some("fix-login"), Some("Write tests"), CLAUDE),
        (None, Some("Write docs"), CLAUDE),
        (Some(" "), None, CLAUDE),
        (None, None, None),
        (Some("review"), Some("Review"), CLAUDE),
    ]);
    snapshot.panes[4].label = Some("My pane".into());
    let names = (0..5)
        .map(|index| name(&snapshot, &format!("p{}", index + 1), index))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "fix-login",
            "Write docs",
            "Claude Code",
            "Pane 4",
            "My pane"
        ]
    );
}

#[test]
fn issue_747_a_herdr2_terminal_shows_the_name_it_was_given() {
    let mut snapshot = snapshot(&[(None, None, None), (None, None, None)]);
    // Herdr 2's snapshot has a terminal's title as its label.
    for pane in &mut snapshot.panes {
        pane.label = Some("Claude Code".into());
    }
    let given = Given::from([("p1".to_owned(), "fix-login".to_owned())]);
    let shown = |id, index| given_name(&given, &snapshot, id, index).into_owned();
    assert_eq!(
        [shown("p1", 0), shown("p2", 1)],
        ["fix-login", "Claude Code"]
    );
}
