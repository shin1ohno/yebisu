//! herdr-core against a server that answers with recorded traffic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::json;
use std::time::{Duration, Instant};
use support::{
    Events, Folder,
    core::{Core, TERMINAL},
    recorded, settings, start,
};
use yebisu_bell::{
    Error,
    herdr::locate::Whereabouts,
    origin::Input,
    source::{AgentKey, Episode, Observed, SourceEvent, herdr::HerdrSource},
};
use yebisu_bell_core::{ask::Ask, desk::Closed, fleet::AgentState};

fn asked(event: &SourceEvent) -> Option<(Episode, Ask)> {
    match event {
        SourceEvent::Asked { episode, ask, .. } => Some((*episode, (**ask).clone())),
        _ => None,
    }
}

async fn until(events: &mut Events, state: AgentState) -> Vec<Observed> {
    let pick = |event: &SourceEvent| match event {
        SourceEvent::Agents { agents, .. } => {
            let found = agents.first().is_some_and(|agent| agent.state == state);
            found.then(|| agents.clone())
        }
        _ => None,
    };
    events.find(pick).await.0
}

async fn setup() -> (Folder, Core, HerdrSource, Events, AgentKey) {
    let folder = Folder::new();
    let server = Core::start(&folder.join("herdr-core"));
    let (source, mut events) = start(settings(&folder.0));
    let key = until(&mut events, AgentState::Idle).await[0].key.clone();
    (folder, server, source, events, key)
}

#[tokio::test]
async fn the_agents_own_report_becomes_a_question() {
    let (_folder, server, _source, mut events, key) = setup().await;
    let AgentKey::Core {
        session, address, ..
    } = &key
    else {
        panic!("{key:?}")
    };
    assert_eq!((session.as_str(), address.as_str()), ("default", TERMINAL));

    server.go("working");
    let list = until(&mut events, AgentState::Working).await;
    // The shell script beside it is not an agent.
    assert_eq!(list.len(), 1);
    assert_eq!((&*list[0].name, &*list[0].place), ("claude", "demo"));

    let blocked = Instant::now();
    server.go("blocked");
    until(&mut events, AgentState::Waiting).await;
    assert!(blocked.elapsed() < Duration::from_millis(500));
    let ((episode, ask), _) = events.find(asked).await;
    assert_eq!(ask.title, "claude が許可を待っています");
    assert_eq!(
        ask.body,
        "コマンド cmd-7 の許可\nBash cmd-7\nDo you want to proceed? cmd-7\n1. Yes\n2. No"
    );

    // The same report again is the same question; another one is not.
    let events_of = recorded("core", "events");
    let again = events_of
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["params"]["data"]["status"]["state"] == "blocked");
    server.send(again.unwrap());
    let quiet = events.during(Duration::from_millis(500)).await;
    assert!(quiet.is_empty(), "{quiet:?}");
    server.state().read["result"]["text"] = json!("Bash cmd-8\nDo you want to proceed?\n 1. Yes");
    server.send(again.unwrap());
    assert!(matches!(
        events.next().await,
        SourceEvent::Ended { episode: first, how: Closed::AnsweredAtTerminal, .. } if first == episode
    ));
    let (_, ask) = asked(&events.next().await).unwrap();
    assert!(ask.body.contains("cmd-8"));

    server.go("exited");
    let list = events
        .find(|event| match event {
            SourceEvent::Agents { agents, .. } => Some(agents.len()),
            _ => None,
        })
        .await;
    assert_eq!(list.0, 0);
}

#[tokio::test]
async fn the_painted_screen_has_colors_and_nothing_of_the_setup() {
    let (_folder, server, source, _events, key) = setup().await;
    let terminals = source.terminals();
    let screen = terminals.screen(&key, None, Duration::ZERO).await.unwrap();
    let rows: Vec<String> = screen
        .rows
        .iter()
        .map(|row| row.iter().map(|run| &*run.text).collect())
        .collect();
    assert_eq!(
        rows,
        [
            "Bash cmd-7",
            "Do you want to proceed? cmd-7",
            " 1. Yes",
            " 2. No"
        ]
    );
    let first = &screen.rows[0][0];
    assert_eq!(first.text, "Bash");
    assert_eq!(first.fg.as_deref(), Some("yellow"));
    assert!(first.bold);
    assert!(!screen.rows[0][1].bold);

    // Watched as an observer, at the size the terminal has.
    let state = server.state();
    let (_, attach) = state
        .asked
        .iter()
        .find(|(method, _)| method == "terminal.attach")
        .unwrap();
    assert_eq!(attach["observe"], true);
    assert_eq!(
        (&attach["cols"], &attach["rows"]),
        (&json!(200), &json!(120))
    );
}

#[tokio::test]
async fn keys_are_pressed_and_text_is_pasted_as_the_program_wants_it() {
    let (_folder, server, source, _events, key) = setup().await;
    let terminals = source.terminals();
    let names = ["up", "slash", "日", "本", "enter"].map(str::to_owned);
    terminals
        .input(&key, &Input::Keys(names.to_vec()))
        .await
        .unwrap();
    {
        let state = server.state();
        let pressed: Vec<_> = state
            .asked
            .iter()
            .filter(|(method, _)| method == "terminal.keys")
            .map(|(_, params)| params["keys"].clone())
            .collect();
        assert_eq!(pressed, [json!(["up", "/"]), json!(["enter"])]);
        assert_eq!(state.typed, "日本".as_bytes());
    }

    // The program asked for marked pastes.
    {
        let mut state = server.state();
        state.typed.clear();
        state.paint = state.paint.replace("\x1b[?9001l", "\x1b[?2004h\x1b[?9001l");
    }
    let text = Input::Text("a\nb".to_owned());
    terminals.input(&key, &text).await.unwrap();
    assert_eq!(server.state().typed, b"\x1b[200~a\nb\x1b[201~");
    // A single key is a key, not a paste.
    server.state().typed.clear();
    let single = Input::Keys(vec!["?".to_owned()]);
    terminals.input(&key, &single).await.unwrap();
    assert_eq!(server.state().typed, b"?");

    let unknown = Input::Keys(vec!["enter".to_owned(), "ctrl+é".to_owned()]);
    let before = server.state().asked.len();
    assert!(matches!(
        terminals.input(&key, &unknown).await,
        Err(Error::Unsupported(_))
    ));
    let state = server.state();
    assert!(
        state.asked[before..]
            .iter()
            .all(|(method, _)| method != "terminal.keys")
    );
}

#[tokio::test]
async fn a_finished_terminal_takes_nothing() {
    let (_folder, server, source, _events, key) = setup().await;
    server.state().get = recorded("core", "get_finished");
    let terminals = source.terminals();
    let input = Input::Keys(vec!["1".to_owned()]);
    for _ in 0..2 {
        assert!(matches!(
            terminals.input(&key, &input).await,
            Err(Error::NotFound("terminal"))
        ));
        server.state().get = recorded("core", "not_found");
    }
    let screen = terminals.screen(&key, None, Duration::ZERO).await;
    assert!(matches!(screen, Err(Error::NotFound("terminal"))));

    // The agent has ended, and the shell that started it goes on.
    let mut shell = recorded("core", "get_blocked");
    shell["result"]["status"] = json!(null);
    shell["result"]["argv"] = json!(["bash"]);
    shell["result"]["foreground"] = json!({"argv": ["bash"], "name": "bash", "pid": 1});
    server.state().get = shell;
    assert!(matches!(
        terminals.input(&key, &input).await,
        Err(Error::NotFound("terminal"))
    ));
    let state = server.state();
    let pressed = |(method, _): &(String, _)| method == "terminal.keys";
    assert!(!state.asked.iter().any(pressed));
}

#[tokio::test]
async fn a_program_is_located_and_a_lost_core_withdraws_its_questions() {
    let (_folder, server, source, mut events, key) = setup().await;
    let whereabouts = Whereabouts {
        core_socket: Some(server.socket.clone()),
        core_terminal: Some(TERMINAL.to_owned()),
        ..Whereabouts::default()
    };
    let located = source.locator().locate(&whereabouts).await;
    assert_eq!(located, Some(key));

    server.go("blocked");
    let ((episode, _), _) = events.find(asked).await;
    server.stop();
    let pick = |event: &SourceEvent| match event {
        SourceEvent::Ended { episode, how, .. } => Some((*episode, *how)),
        _ => None,
    };
    let (ended, _) = events.find(pick).await;
    assert_eq!(ended, (episode, Closed::Withdrawn));
}
