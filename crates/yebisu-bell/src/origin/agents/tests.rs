use super::*;

fn key(pane: &str) -> AgentKey {
    AgentKey::Herdr {
        session: "s".to_owned(),
        boot: "b".to_owned(),
        pane: pane.to_owned(),
    }
}

fn seen(pane: &str, name: &str, state: AgentState) -> Observed {
    Observed {
        key: key(pane),
        name: name.to_owned(),
        place: "p".to_owned(),
        state,
        terminal: true,
    }
}

fn asking(seed: u8, agent: Option<AgentKey>) -> Asking {
    Asking {
        question: QuestionId::from_bytes([seed; 16]),
        agent,
        name: "asked".to_owned(),
        place: "here".to_owned(),
        asked_ms: u64::from(seed),
    }
}

fn none() -> std::iter::Empty<Asking> {
    std::iter::empty()
}

#[test]
fn identifiers_are_stable_opaque_and_never_shared() {
    let all = [
        key("1"),
        key("2"),
        AgentKey::Session("s".to_owned()),
        AgentKey::Core {
            session: "s".to_owned(),
            core: "b".to_owned(),
            server: "1".to_owned(),
            address: String::new(),
        },
        // The same letters, split elsewhere.
        AgentKey::Herdr {
            session: "sb".to_owned(),
            boot: String::new(),
            pane: "1".to_owned(),
        },
    ];
    let ids: std::collections::HashSet<String> = all.iter().map(id).collect();
    assert_eq!(ids.len(), all.len());
    assert_eq!(id(&key("1")), id(&key("1")));
    assert!(
        ids.iter()
            .all(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
    );
}

#[test]
fn a_question_wins_over_every_state() {
    let mut agents = Agents::default();
    for state in [
        AgentState::Working,
        AgentState::Idle,
        AgentState::Unknown,
        AgentState::Finished,
    ] {
        agents.observe(SourceName::Herdr, vec![seen("1", "claude", state)]);
        agents.merge(std::iter::once(asking(7, Some(key("1")))), 50);
        let [agent] = agents.list() else {
            panic!("{:?}", agents.list());
        };
        assert_eq!(agent.state, AgentState::Waiting);
        assert_eq!(agent.questions, [QuestionId::from_bytes([7; 16])]);
        assert_eq!((agent.name.as_str(), agent.since_ms), ("claude", 7));
    }
}

#[test]
fn herdr_speaks_first_and_others_fill_the_gaps() {
    let mut agents = Agents::default();
    let mut unnamed = seen("1", "", AgentState::Unknown);
    unnamed.terminal = false;
    agents.observe(
        SourceName::Codex,
        vec![
            seen("1", "codex", AgentState::Working),
            seen("2", "codex", AgentState::Working),
        ],
    );
    agents.observe(
        SourceName::Herdr,
        vec![unnamed, seen("2", "agent", AgentState::Finished)],
    );
    assert!(agents.merge(none(), 1));
    let found = |pane: &str| {
        agents
            .list()
            .iter()
            .find(|agent| agent.id == id(&key(pane)))
            .map(|agent| (agent.name.as_str(), agent.state, agent.terminal))
    };
    assert_eq!(found("1"), Some(("codex", AgentState::Working, true)));
    assert_eq!(found("2"), Some(("agent", AgentState::Finished, true)));
    // An empty list of one source takes away only what it alone knew.
    agents.observe(SourceName::Herdr, Vec::new());
    agents.observe(
        SourceName::Codex,
        vec![seen("1", "codex", AgentState::Working)],
    );
    assert!(agents.merge(none(), 2));
    assert_eq!(agents.list().len(), 1);
    assert_eq!(agents.terminal(&id(&key("1"))), Some(&key("1")));
    assert_eq!(agents.terminal(&id(&key("2"))), None);
}

#[test]
fn a_state_keeps_the_time_it_began() {
    let mut agents = Agents::default();
    let working = vec![seen("1", "claude", AgentState::Working)];
    agents.observe(SourceName::Herdr, working.clone());
    assert!(agents.merge(none(), 100));
    assert!(!agents.merge(none(), 200), "nothing changed");
    assert_eq!(agents.list()[0].since_ms, 100);
    agents.observe(
        SourceName::Herdr,
        vec![seen("1", "claude", AgentState::Finished)],
    );
    assert!(agents.merge(none(), 300));
    assert_eq!(agents.list()[0].since_ms, 300);
    agents.observe(SourceName::Herdr, working);
    assert!(agents.merge(none(), 400));
    assert_eq!(agents.list()[0].since_ms, 400);
}

#[test]
fn questions_without_a_known_terminal_stand_for_themselves() {
    let mut agents = Agents::default();
    let session = AgentKey::Session("s1".to_owned());
    let all = [
        asking(1, None),
        asking(2, None),
        asking(3, Some(session.clone())),
        asking(4, Some(session.clone())),
    ];
    agents.merge(all.into_iter(), 9);
    let list = agents.list();
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|agent| {
        agent.state == AgentState::Waiting && !agent.terminal && agent.name == "asked"
    }));
    // Two questions of one agent, which has waited since the older one.
    let one = list.iter().find(|agent| agent.id == id(&session));
    let asked = one.map(|agent| (agent.since_ms, agent.questions.clone()));
    let both = [3, 4].map(|seed| QuestionId::from_bytes([seed; 16]));
    assert_eq!(asked, Some((3, both.to_vec())));
}

#[test]
fn too_many_agents_never_hide_a_waiting_one() {
    let mut agents = Agents::default();
    let many = (0..5_000)
        .map(|number| {
            let place = "x".repeat(1_000);
            let state = if number == 900 {
                AgentState::Waiting
            } else {
                AgentState::Working
            };
            Observed {
                place,
                ..seen(&number.to_string(), "a\u{202e}\nb", state)
            }
        })
        .collect();
    agents.observe(SourceName::Herdr, many);
    agents.merge(std::iter::once(asking(1, None)), 1);
    let list = agents.list();
    assert_eq!(list.len(), MAX_AGENTS);
    assert_eq!(list[0].questions.len(), 1);
    assert_eq!(list[1].id, id(&key("900")));
    assert!(list[2..].iter().all(|agent| {
        agent.state == AgentState::Working
            && agent.place.len() <= MAX_NAME
            && agent.name == "a\u{fffd} b"
    }));
}
