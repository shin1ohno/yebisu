//! The Herdr source against a server that answers with recorded traffic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::{Duration, Instant};
use support::{
    Events, Folder,
    herdr1::{Herdr1, PANE},
    settings, start,
};
use yebisu_bell::source::{
    AgentKey, Channel, Episode, Observed, SourceEvent, SourceName, claude_adapter,
    herdr::{HerdrSource, Settings},
};
use yebisu_bell_core::{
    ask::Ask,
    card::{Kind, Reply},
    desk::Closed,
    fleet::AgentState,
};

fn agents(event: &SourceEvent) -> Option<Vec<Observed>> {
    match event {
        SourceEvent::Agents { source, agents } => {
            assert_eq!(*source, SourceName::Herdr);
            Some(agents.clone())
        }
        _ => None,
    }
}

fn asked(event: &SourceEvent) -> Option<(Episode, AgentKey, Ask)> {
    match event {
        SourceEvent::Asked {
            episode,
            agent,
            ask,
            channel,
            ..
        } => {
            assert!(matches!(channel, Channel::TerminalOnly));
            Some((*episode, agent.clone().unwrap(), (**ask).clone()))
        }
        _ => None,
    }
}

fn ended(event: &SourceEvent) -> Option<(Episode, Closed)> {
    match event {
        SourceEvent::Ended { episode, how, .. } => Some((*episode, *how)),
        _ => None,
    }
}

/// Waits until the first agent is in `state`, and returns the list.
async fn until(events: &mut Events, state: AgentState) -> Vec<Observed> {
    let pick = |event: &SourceEvent| {
        agents(event).filter(|list| list.first().is_some_and(|agent| agent.state == state))
    };
    events.find(pick).await.0
}

/// A server with one idle agent, followed by a source.
async fn setup() -> (Folder, Herdr1, HerdrSource, Events) {
    let folder = Folder::new();
    let server = Herdr1::start(&folder.join("herdr"));
    let (source, mut events) = start(settings(&folder.0));
    until(&mut events, AgentState::Idle).await;
    (folder, server, source, events)
}

#[tokio::test]
async fn a_blocked_agent_is_listed_at_once_and_asked_about_after_the_grace_time() {
    let (_folder, server, _source, mut events) = setup().await;
    server.go("working");
    let list = until(&mut events, AgentState::Working).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "claude");
    assert_eq!(list[0].place, "デモ demo");
    assert!(list[0].terminal);

    let blocked = Instant::now();
    server.go("blocked");
    let list = until(&mut events, AgentState::Waiting).await;
    assert!(blocked.elapsed() < Duration::from_millis(500));

    let ((episode, key, ask), others) = events.find(asked).await;
    assert!(blocked.elapsed() >= Duration::from_millis(250));
    assert!(others.is_empty(), "{others:?}");
    assert_eq!(key, list[0].key);
    assert_eq!(ask.agent, "claude");
    assert_eq!(ask.place, "デモ demo");
    assert_eq!(ask.kind, Kind::Text);
    assert_eq!(ask.title, "claude が許可を待っています");
    assert_eq!(ask.reply, Reply::None);
    assert!(
        ask.parts
            .iter()
            .all(|part| part.choices.is_empty() && !part.custom)
    );
    assert_eq!(
        ask.body,
        "● Bash(git push origin main)\nBash command\ngit push origin main\nPush to the remote\n\
         Do you want to proceed?\n❯ 1. Yes\n2. Yes, and don't ask again for: git *\n3. No"
    );
    assert!(ask.evidence.contains("Esc to cancel"));

    // The question stays one question while nothing changes.
    let quiet = events.during(Duration::from_millis(600)).await;
    assert!(quiet.is_empty(), "{quiet:?}");

    server.go("working");
    assert_eq!(
        ended(&events.next().await),
        Some((episode, Closed::AnsweredAtTerminal))
    );
    assert!(
        matches!(events.next().await, SourceEvent::Resumed { episode: resumed, .. } if resumed == episode)
    );
    assert_eq!(
        agents(&events.next().await).unwrap()[0].state,
        AgentState::Working
    );
}

#[tokio::test]
async fn a_short_block_is_never_asked_about() {
    let (_folder, server, _source, mut events) = setup().await;
    server.go("blocked");
    until(&mut events, AgentState::Waiting).await;
    server.go("working");
    until(&mut events, AgentState::Working).await;
    let quiet = events.during(Duration::from_millis(600)).await;
    assert!(quiet.is_empty(), "{quiet:?}");
}

#[tokio::test]
async fn another_source_that_asks_silences_this_one() {
    let (_folder, server, source, mut events) = setup().await;
    server.go("blocked");
    let key = until(&mut events, AgentState::Waiting).await[0].key.clone();
    let claim = source.claims().claim(key.clone());
    let second = source.claims().claim(key.clone());
    drop(second);
    let quiet = events.during(Duration::from_millis(700)).await;
    assert!(quiet.is_empty(), "{quiet:?}");

    // It gave up, but the terminal still asks.
    drop(claim);
    let ((episode, ..), _) = events.find(asked).await;

    // Another question of it takes this one's place.
    let _claim = source.claims().claim(key);
    assert_eq!(
        ended(&events.next().await),
        Some((episode, Closed::Withdrawn))
    );
    let quiet = events.during(Duration::from_millis(700)).await;
    assert!(quiet.is_empty(), "{quiet:?}");
}

#[tokio::test]
async fn a_question_that_follows_unnoticed_is_a_new_question() {
    let (_folder, server, _source, mut events) = setup().await;
    server.go("blocked");
    let ((first, ..), _) = events.find(asked).await;

    // The person moves the selection at the terminal.
    server.show(" ❯ 1. Yes", "   1. Yes");
    server.show("   3. No", " ❯ 3. No");
    let quiet = events.during(Duration::from_millis(1_800)).await;
    assert!(quiet.is_empty(), "{quiet:?}");

    // Answered, and asked again, faster than Herdr looks.
    server.show("git push origin main", "rm -rf build");
    // Nobody saw the answer, so none is claimed.
    assert_eq!(
        ended(&events.next().await),
        Some((first, Closed::Withdrawn))
    );
    let (second, _, ask) = asked(&events.next().await).unwrap();
    assert_ne!(first, second);
    assert!(ask.body.contains("rm -rf build"));
    assert!(!ask.body.contains("git push"));
}

#[tokio::test]
async fn questions_of_a_server_that_ends_are_withdrawn_and_it_is_found_again() {
    let (folder, server, _source, mut events) = setup().await;
    server.go("blocked");
    let ((episode, ..), _) = events.find(asked).await;
    let stopped = Instant::now();
    server.stop();
    let ((ended, how), _) = events.find(ended).await;
    assert_eq!((ended, how), (episode, Closed::Withdrawn));
    assert!(stopped.elapsed() < Duration::from_secs(6));
    assert_eq!(agents(&events.next().await), Some(Vec::new()));

    let _again = Herdr1::start(&folder.join("herdr"));
    until(&mut events, AgentState::Idle).await;
}

#[tokio::test]
async fn a_dropped_connection_ends_no_question() {
    let (folder, server, _source, mut events) = setup().await;
    server.go("blocked");
    events.find(asked).await;
    // The subscription breaks; the same server answers again at once.
    server.stop();
    let again = Herdr1::start(&folder.join("herdr"));
    {
        let mut state = again.state();
        state.snapshot = support::recorded("herdr1", "snapshot_blocked");
        // As the first server counted after `go`.
        let agents = &mut state.snapshot["result"]["snapshot"]["agents"];
        let first = support::recorded("herdr1", "snapshot_idle");
        let first = &first["result"]["snapshot"]["agents"][0]["state_change_seq"];
        agents[0]["state_change_seq"] = serde_json::json!(first.as_u64().unwrap() + 1);
    }
    let quiet = events.during(Duration::from_secs(4)).await;
    assert!(quiet.is_empty(), "{quiet:?}");
}

#[tokio::test]
async fn a_session_started_later_is_followed_too() {
    let (folder, _server, _source, mut events) = setup().await;
    let _named = Herdr1::start(&folder.join("herdr/sessions/side-1"));
    let (list, _) = events
        .find(|event| agents(event).filter(|list| list.len() == 2))
        .await;
    let sessions: Vec<_> = list
        .iter()
        .map(|agent| match &agent.key {
            AgentKey::Herdr { session, pane, .. } => (session.as_str(), pane.as_str()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(sessions, [("default", "w2:p1"), ("side-1", "w2:p1")]);
    assert_eq!(list[1].place, "side-1: デモ demo");
}

#[tokio::test]
async fn agents_come_and_go_with_their_panes() {
    let (_folder, server, _source, mut events) = setup().await;
    server.go("exited");
    let (list, _) = events.find(agents).await;
    assert_eq!(list, []);
    server.go("working");
    until(&mut events, AgentState::Working).await;
    // The new agent's status is followed as the first one's was.
    let blocked = Instant::now();
    server.go("blocked");
    until(&mut events, AgentState::Waiting).await;
    assert!(blocked.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn many_agents_are_read_together_instead_of_followed_one_by_one() {
    let (_folder, server, _source, mut events) = setup().await;
    {
        let mut state = server.state();
        let agents = &mut state.snapshot["result"]["snapshot"]["agents"];
        let first = agents[0].clone();
        *agents = (1..=12)
            .map(|number| {
                let mut agent = first.clone();
                agent["pane_id"] = serde_json::json!(format!("w2:p{number}"));
                agent
            })
            .collect();
    }
    server.send("{\"event\":\"pane_agent_detected\",\"data\":{}}");
    events
        .find(|event| agents(event).filter(|list| list.len() == 12))
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let follows = server.asked("events.subscribe").pop().unwrap();
    assert!(!follows.to_string().contains("pane_id"), "{follows}");

    // While nobody works, Herdr is left to sleep.
    let before = server.asked("session.snapshot").len();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let reads = server.asked("session.snapshot").len() - before;
    assert!((2..=4).contains(&reads), "{reads}");
    let show = |status: &str| {
        let agents = &mut server.state().snapshot["result"]["snapshot"]["agents"];
        agents[7]["agent_status"] = serde_json::json!(status);
        Instant::now()
    };
    let changed = show("working");
    let (list, _) = events.find(agents).await;
    assert_eq!(list[7].state, AgentState::Working);
    assert!(changed.elapsed() < Duration::from_millis(1_500));
    // From then on a question is seen within a moment.
    let changed = show("blocked");
    let (list, _) = events.find(agents).await;
    assert_eq!(list[7].state, AgentState::Waiting);
    assert!(changed.elapsed() < Duration::from_millis(500));
}

/// Herdr updates itself, and one day its interface may be another one. Agents
/// that are not seen any more must not look like agents that are quiet.
#[tokio::test]
async fn a_server_that_cannot_be_understood_is_no_quiet_one() {
    let (folder, server, source, mut events) = setup().await;
    let unreadable = source.directory().unreadable();
    assert!(unreadable.borrow().is_empty());
    let refusal = br#"{"id":"1","error":{"code":"invalid_request","message":"SECRET"}}"#;
    server.state().garbage = Some([&refusal[..], b"\n"].concat());
    // It is asked again for whatever it says next.
    server.send("{\"event\":\"pane_agent_detected\",\"data\":{}}");
    let gone = |event: &SourceEvent| agents(event).filter(Vec::is_empty);
    events.find(gone).await;
    let missed = |event: &SourceEvent| {
        matches!(
            event,
            SourceEvent::Unreadable {
                source: SourceName::Herdr
            }
        )
        .then_some(())
    };
    events.find(missed).await;
    {
        let all = unreadable.borrow();
        let known = all.values().next().unwrap();
        assert!(known.was_followed && known.since.elapsed() >= Duration::from_secs(5));
        assert_eq!(known.session, "default");
        assert!(known.why.contains("invalid_request") && !known.why.contains("SECRET"));
    }
    // Once is enough, however often it is asked in vain.
    let more = events.during(Duration::from_secs(4)).await;
    assert!(more.iter().all(|event| missed(event).is_none()), "{more:?}");
    server.state().garbage = None;
    until(&mut events, AgentState::Idle).await;
    assert!(unreadable.borrow().is_empty());

    // One that was never understood is told by `status` alone, and one that has
    // ended is nothing at all.
    let other = Herdr1::start(&folder.join("herdr/sessions/new"));
    other.state().garbage = Some([&refusal[..], b"\n"].concat());
    let mut unreadable = unreadable;
    let seen = unreadable.wait_for(|all| !all.is_empty());
    let seen = tokio::time::timeout(Duration::from_secs(5), seen).await;
    assert!(!seen.unwrap().unwrap().values().next().unwrap().was_followed);
    other.stop();
    let ended = unreadable.wait_for(|all| all.is_empty());
    tokio::time::timeout(Duration::from_secs(5), ended)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn a_server_that_sends_nonsense_harms_nobody() {
    let folder = Folder::new();
    let good = Herdr1::start(&folder.join("herdr"));
    let bad = Herdr1::start(&folder.join("herdr/sessions/bad"));
    let nonsense: [&[u8]; 6] = [
        b"\n",
        b"{\"id\":1}\n",
        b"\xff\xfe\x00\n",
        b"{\"result\":{\"snapshot\":[]}}\n",
        b"[[[[[[[[[[",
        &[b'a'; 5 * 1024 * 1024],
    ];
    bad.state().garbage = Some(nonsense[0].to_vec());
    let (_source, mut events) = start(settings(&folder.0));
    until(&mut events, AgentState::Idle).await;
    for bytes in nonsense {
        bad.state().garbage = Some(bytes.to_vec());
        let before = bad.state().asked.len();
        let tried = async {
            while bad.state().asked.len() == before {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), tried)
            .await
            .expect("the bad server is not tried again");
    }
    good.go("blocked");
    let list = until(&mut events, AgentState::Waiting).await;
    assert_eq!(list.len(), 1);
}

#[tokio::test]
async fn an_unreadable_screen_still_becomes_a_question() {
    let (_folder, server, _source, mut events) = setup().await;
    server.go("blocked");
    server.state().read = support::recorded("herdr1", "pane_not_found");
    let ((_, _, ask), _) = events.find(asked).await;
    assert_eq!(ask.title, "claude が入力を待っています");
    assert_eq!(ask.body, "");
}

#[tokio::test]
async fn hostile_names_become_plain_text() {
    let (_folder, server, _source, mut events) = setup().await;
    server.go("working");
    {
        let mut state = server.state();
        let snapshot = &mut state.snapshot["result"]["snapshot"];
        snapshot["workspaces"][0]["label"] = serde_json::json!("a\n\u{200b}b".repeat(50));
        snapshot["agents"][0]["agent"] = serde_json::json!("c\u{7}\u{2066}");
    }
    server.send("{\"event\":\"pane_agent_detected\",\"data\":{}}");
    let (list, _) = events
        .find(|event| agents(event).filter(|list| list[0].name != "claude"))
        .await;
    for text in [&list[0].name, &list[0].place] {
        assert!(text.len() <= 64, "{text}");
        assert!(
            text.chars().all(yebisu_bell_core::text::is_plain),
            "{text:?}"
        );
    }
}

#[test]
fn the_default_settings_are_those_of_the_decision_record() {
    let settings = Settings::default();
    assert_eq!(settings.grace, Duration::from_millis(1_500));
    assert_eq!(settings.lifetime, Duration::from_secs(1_440 * 60));
}

/// The hook of an agent has asked for it, and then its pane is moved: the same
/// dialog under another name is no new question. With the real Herdr, and its
/// replacement, this is in `herdr_live`.
#[tokio::test]
async fn a_moved_pane_stays_with_the_source_that_asked_for_it() {
    let (_folder, server, source, mut events) = setup().await;
    let locate = claude_adapter::locate(source.locator(), source.claims());
    let env = [
        ("HERDR_SOCKET_PATH", server.socket.display().to_string()),
        ("HERDR_PANE_ID", PANE.to_owned()),
    ];
    let env = env.map(|(name, value)| (name.to_owned(), value)).into();
    let mut found = locate(env, None).await.unwrap();
    server.go("blocked");
    until(&mut events, AgentState::Waiting).await;

    {
        let mut state = server.state();
        let name = serde_json::json!("w9:p4");
        state.snapshot["result"]["snapshot"]["agents"][0]["pane_id"] = name.clone();
        // The name that the agent was started with leads there.
        state.pane["result"]["pane"]["pane_id"] = name;
    }
    server.send("{\"event\":\"pane_moved\",\"data\":{}}");
    let moves = found.moves.as_mut().unwrap();
    let moved = tokio::time::timeout(Duration::from_secs(5), moves.changed()).await;
    moved.unwrap().unwrap();
    let now = moves.borrow_and_update().clone();
    assert!(matches!(&now, AgentKey::Herdr { pane, .. } if pane == "w9:p4"));
    // Far longer than the time that a source has for its claim.
    let more = events.during(Duration::from_secs(3)).await;
    assert!(more.iter().all(|event| asked(event).is_none()), "{more:?}");
    // Without the hook, the agent is asked about as any other.
    drop(found);
    assert_eq!(events.find(asked).await.0.1, now);
}
