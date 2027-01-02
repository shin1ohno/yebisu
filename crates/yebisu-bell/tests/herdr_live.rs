//! The same against the real programs, in a directory of their own:
//!
//! ```sh
//! YEBISU_BELL_HERDR=/path/to/herdr YEBISU_BELL_HERDR_CORE=/path/to/herdr-core \
//!   cargo test -p yebisu-bell --test herdr_live -- --nocapture
//! ```
//!
//! Without the variables these tests do nothing. The agent is a script that
//! draws what Claude Code draws; no agent and no network is involved.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/rights.rs"]
mod rights;
mod support;

use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::{
    Events,
    live::{Host, answers, core, herdr},
    start,
};
use yebisu_bell::{
    Error,
    origin::Input,
    source::{AgentKey, Episode, Observed, SourceEvent, claude_adapter, herdr::HerdrSource},
};
use yebisu_bell_core::{ask::Ask, desk::Closed, fleet::AgentState};

fn state(event: &SourceEvent, wanted: AgentState) -> Option<Observed> {
    match event {
        SourceEvent::Agents { agents, .. } => {
            agents.iter().find(|agent| agent.state == wanted).cloned()
        }
        _ => None,
    }
}

fn asked(event: &SourceEvent) -> Option<(Episode, Ask)> {
    match event {
        SourceEvent::Asked { episode, ask, .. } => Some((*episode, (**ask).clone())),
        _ => None,
    }
}

fn ended(event: &SourceEvent) -> Option<(Episode, Closed)> {
    match event {
        SourceEvent::Ended { episode, how, .. } => Some((*episode, *how)),
        _ => None,
    }
}

/// From the agent's drawing to the event, `count` times, in milliseconds.
async fn measure(host: &Host, events: &mut Events, count: usize) -> Vec<u128> {
    let mut times = Vec::new();
    for round in 0..count {
        for (command, wanted) in [
            (format!("ask round-{round}"), AgentState::Waiting),
            ("work".to_owned(), AgentState::Working),
        ] {
            let drawn = Instant::now();
            host.agent(&command);
            events.find(|event| state(event, wanted)).await;
            times.push(drawn.elapsed().as_millis());
            // Not in step with anybody's timer.
            let pause = 400 + u64::try_from(round).unwrap() * 37 % 300;
            tokio::time::sleep(Duration::from_millis(pause)).await;
        }
    }
    times.sort_unstable();
    times
}

/// What must hold for a waiting agent, whichever server it runs in.
async fn answer_in_the_app(host: &Host, source: &HerdrSource, events: &mut Events) -> AgentKey {
    let started = Instant::now();
    host.agent("ask git push origin main");
    let (waiting, _) = events.find(|event| state(event, AgentState::Waiting)).await;
    assert_eq!(waiting.name, "claude");
    let ((episode, ask), _) = events.find(asked).await;
    println!(
        "asked {} ms after the agent drew it",
        started.elapsed().as_millis()
    );
    assert_eq!(ask.title, "claude が許可を待っています");
    assert!(ask.body.contains("git push origin main"), "{}", ask.body);
    assert!(ask.body.ends_with("2. No"), "{}", ask.body);

    let terminals = source.terminals();
    let screen = terminals
        .screen(&waiting.key, None, Duration::ZERO)
        .await
        .unwrap();
    let bold = screen.rows.iter().flatten().find(|run| run.bold);
    assert_eq!(bold.unwrap().text, "Bash");

    let typed = Input::Text("日本語 と\nABC".to_owned());
    terminals
        .input(&waiting.key, &typed, &rights::lasting())
        .await
        .unwrap();
    assert!(host.keys("ABC").await.contains("日本語 と\nABC"));
    let keys = ["1", "enter"].map(str::to_owned);
    terminals
        .input(
            &waiting.key,
            &Input::Keys(keys.to_vec()),
            &rights::lasting(),
        )
        .await
        .unwrap();
    assert!(host.keys("ABC1\r").await.ends_with("ABC1\r"));

    host.agent("work");
    let (end, _) = events.find(ended).await;
    assert_eq!(end, (episode, Closed::AnsweredAtTerminal));
    assert!(matches!(events.next().await, SourceEvent::Resumed { .. }));
    waiting.key
}

#[tokio::test]
async fn herdr_1() {
    let Some(mut host) = Host::new("YEBISU_BELL_HERDR") else {
        return;
    };
    let socket = host.folder.join("config/herdr/herdr.sock");
    let (source, mut events) = start(host.settings());
    host.server = Some(host.command().arg("server").spawn().unwrap());
    answers(&socket).await;
    let made = herdr(
        &socket,
        "workspace.create",
        json!({"cwd": host.folder.join("work"), "label": "作業"}),
    );
    let pane = made["root_pane"]["pane_id"].as_str().unwrap().to_owned();
    let line = format!("{}\n", host.folder.join("agent/claude").display());
    herdr(
        &socket,
        "pane.send_text",
        json!({"pane_id": pane, "text": line}),
    );
    let (idle, _) = events.find(|event| state(event, AgentState::Idle)).await;
    assert_eq!(idle.place, "作業");
    let layouts = || herdr(&socket, "session.snapshot", json!({}))["snapshot"]["layouts"].clone();
    let before = layouts();

    let key = answer_in_the_app(&host, &source, &mut events).await;
    assert_eq!(before, layouts(), "a read or a key changed the layout");
    assert_eq!(
        source.terminals().folder(&key).unwrap(),
        host.folder.join("work")
    );
    let times = measure(&host, &mut events, 12).await;
    println!("herdr 1, drawn to event, ms: {times:?}");
    // Two of 24 may be late on a machine that is busy with something else.
    assert!(times[21] < 500, "{times:?}");
    assert!(*times.last().unwrap() < 1_500, "{times:?}");

    // Another run of the server has a pane of the same name.
    host.agent("ask late");
    let ((episode, _), _) = events.find(asked).await;
    let _ = host.command().args(["server", "stop"]).status();
    let _ = host.server.take().unwrap().wait();
    let (end, _) = events.find(ended).await;
    assert_eq!(end, (episode, Closed::Withdrawn));
    host.server = Some(host.command().arg("server").spawn().unwrap());
    answers(&socket).await;
    herdr(
        &socket,
        "pane.send_text",
        json!({"pane_id": pane, "text": line}),
    );
    let (again, _) = events.find(|event| state(event, AgentState::Idle)).await;
    let name = |key: &AgentKey| match key {
        AgentKey::Herdr { pane, .. } => pane.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        name(&again.key),
        name(&key),
        "Herdr gave the pane another name"
    );
    assert_ne!(again.key, key);
    let stale = Input::Keys(vec!["1".to_owned()]);
    let refused = source
        .terminals()
        .input(&key, &stale, &rights::lasting())
        .await;
    assert!(
        matches!(refused, Err(Error::NotFound("terminal"))),
        "{refused:?}"
    );
    assert_eq!(host.keys("1").await, "");

    // The agent ends. For a moment the server still lists it, but nothing that
    // was meant for it may reach the shell.
    host.agent("exit");
    tokio::time::sleep(Duration::from_millis(60)).await;
    let trace = host.folder.join("work/trace");
    let text = Input::Text(format!("touch {}\n", trace.display()));
    let refused = source
        .terminals()
        .input(&again.key, &text, &rights::lasting())
        .await;
    assert!(
        matches!(refused, Err(Error::NotFound("terminal"))),
        "{refused:?}"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!trace.exists());
}

#[tokio::test]
async fn herdr_core() {
    let Some(host) = Host::new("YEBISU_BELL_HERDR_CORE") else {
        return;
    };
    let socket = host.folder.join("run/herdr-core/default.sock");
    let (source, mut events) = start(host.settings());
    assert!(
        host.command()
            .args(["server", "start"])
            .status()
            .unwrap()
            .success()
    );
    answers(&socket).await;
    let agent = host.folder.join("agent/claude");
    let params = json!({"argv": [agent], "cwd": host.folder.join("work")});
    let run = core(&socket, "terminal.run", params);
    let size = |answer: &Value| (answer["cols"].clone(), answer["rows"].clone());
    let address = run["address"].clone();
    events.find(|event| state(event, AgentState::Idle)).await;
    let key = answer_in_the_app(&host, &source, &mut events).await;
    assert!(matches!(&key, AgentKey::Core { address: found, .. } if *found == address));
    let after = core(&socket, "terminal.get", json!({"terminal": address}));
    assert_eq!(size(&run), size(&after), "the terminal was resized");
    let times = measure(&host, &mut events, 12).await;
    println!("herdr-core, drawn to event, ms: {times:?}");
    assert!(times[21] < 200, "{times:?}");
    assert!(*times.last().unwrap() < 1_000, "{times:?}");
}

/// Another source asks for the agent in a pane. The pane is moved, and then the
/// server is replaced while its agents go on: both give it another name, and the
/// same dialog must not be told a second time.
#[tokio::test]
async fn a_claimed_terminal_is_followed_to_its_new_name() {
    let Some(mut host) = Host::new("YEBISU_BELL_HERDR") else {
        return;
    };
    let socket = host.folder.join("config/herdr/herdr.sock");
    let (source, mut events) = start(host.settings());
    host.server = Some(host.command().arg("server").spawn().unwrap());
    answers(&socket).await;
    let place = |label: &str| {
        let params = json!({"cwd": host.folder.join("work"), "label": label});
        herdr(&socket, "workspace.create", params)
    };
    let (made, other) = (place("one"), place("two"));
    let pane = made["root_pane"]["pane_id"].as_str().unwrap().to_owned();
    let line = format!("{}\n", host.folder.join("agent/claude").display());
    let text = json!({"pane_id": pane, "text": line});
    herdr(&socket, "pane.send_text", text);
    events.find(|event| state(event, AgentState::Idle)).await;

    // As the hook of the agent tells it: the names that it was started with.
    let locate = claude_adapter::locate(source.locator(), source.claims());
    let env = [
        ("HERDR_SOCKET_PATH", socket.display().to_string()),
        ("HERDR_PANE_ID", pane.clone()),
    ];
    let env = env.map(|(name, value)| (name.to_owned(), value)).into();
    let mut found = locate(env, None).await.unwrap();
    let moves = found.moves.as_mut().unwrap();
    host.agent("ask git push origin main");
    events.find(|event| state(event, AgentState::Waiting)).await;

    let mut key = found.key.clone();
    let workspace = &other["workspace"]["workspace_id"];
    let to = json!({"type": "new_tab", "workspace_id": workspace});
    let moved = json!({"pane_id": pane, "destination": to});
    let replaced = json!({"import_exe": host.program});
    for (method, params) in [("pane.move", moved), ("server.live_handoff", replaced)] {
        let reply = herdr(&socket, method, params);
        assert!(reply.is_object(), "{method}");
        let change = tokio::time::timeout(Duration::from_secs(15), moves.changed());
        change.await.expect(method).unwrap();
        let now = moves.borrow_and_update().clone();
        assert_ne!(now, key, "{method}");
        let listed = |event: &SourceEvent| {
            state(event, AgentState::Waiting).filter(|agent| agent.key == now)
        };
        events.find(listed).await;
        // Longer than the Herdr source waits for a claim.
        let after = events.during(Duration::from_secs(4)).await;
        assert!(
            after.iter().all(|event| asked(event).is_none()),
            "{method}: {after:?}"
        );
        key = now;
    }
    // The other source is done, and the dialog is still there.
    drop(found);
    events.find(asked).await;
}
