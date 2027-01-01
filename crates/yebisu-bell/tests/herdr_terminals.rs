//! Screens, typing and names of terminals, against recorded traffic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/rights.rs"]
mod rights;
mod support;

use serde_json::json;
use std::time::{Duration, Instant};
use support::{
    Folder,
    herdr1::{Herdr1, PANE},
    settings, start,
};
use yebisu_bell::{
    Error,
    herdr::locate::Whereabouts,
    origin::Input,
    source::{AgentKey, SourceEvent, herdr::HerdrSource},
};

/// A server whose agent waits, and the agent's key.
async fn setup() -> (Folder, Herdr1, HerdrSource, AgentKey) {
    let folder = Folder::new();
    let server = Herdr1::start(&folder.join("herdr"));
    server.go("blocked");
    let (source, mut events) = start(settings(&folder.0));
    let pick = |event: &SourceEvent| match event {
        SourceEvent::Agents { agents, .. } => Some(agents.first()?.key.clone()),
        _ => None,
    };
    let (key, _) = events.find(pick).await;
    // Nobody reads the events from here on; the source must not mind.
    tokio::spawn(async move { events.during(Duration::from_secs(60)).await });
    (folder, server, source, key)
}

fn keys(names: &[&str]) -> Input {
    Input::Keys(names.iter().map(|name| (*name).to_owned()).collect())
}

/// The key of the same pane in another run of the server.
fn another_boot(key: &AgentKey) -> AgentKey {
    let AgentKey::Herdr { session, pane, .. } = key.clone() else {
        panic!("{key:?}")
    };
    AgentKey::Herdr {
        session,
        boot: "1-1".to_owned(),
        pane,
    }
}

fn another_pane(key: &AgentKey) -> AgentKey {
    let AgentKey::Herdr { session, boot, .. } = key.clone() else {
        panic!("{key:?}")
    };
    AgentKey::Herdr {
        session,
        boot,
        pane: "w9:p9".to_owned(),
    }
}

#[tokio::test]
async fn a_screen_comes_with_its_width_and_a_stable_revision() {
    let (_folder, server, source, key) = setup().await;
    let terminals = source.terminals();
    let screen = terminals.screen(&key, None, Duration::ZERO).await.unwrap();
    let line = |row: usize| -> String { screen.rows[row].iter().map(|run| &*run.text).collect() };
    assert_eq!(line(1), "● Bash(git push origin main)");
    assert_eq!(line(10), " ❯ 1. Yes");
    assert_eq!(screen.columns, 78);
    assert!(screen.rev > 0 && screen.rev < 1 << 53);

    // An unchanged screen answers when the time is over, with the same number.
    let asked = Instant::now();
    let same = terminals
        .screen(&key, Some(screen.rev), Duration::from_millis(400))
        .await
        .unwrap();
    assert_eq!(same, screen);
    assert!(asked.elapsed() >= Duration::from_millis(400));

    // A change ends the wait.
    let waiting = tokio::spawn({
        let (terminals, key, rev) = (terminals.clone(), key.clone(), screen.rev);
        async move {
            let screen = terminals
                .screen(&key, Some(rev), Duration::from_secs(20))
                .await;
            (screen.unwrap(), Instant::now())
        }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    server.show("Do you want to proceed?", "Really?");
    let changed = Instant::now();
    let (new, at) = waiting.await.unwrap();
    assert_ne!(new.rev, screen.rev);
    assert!(at - changed < Duration::from_millis(500));

    // Only reading calls were made, and none that scrolls or resizes.
    let reading = [
        "agent.explain",
        "events.subscribe",
        "pane.get",
        "pane.read",
        "session.snapshot",
    ];
    for (method, params) in &server.state().asked {
        assert!(reading.contains(&&**method), "{method}");
        // `recent` as text would make Herdr scroll the program.
        assert!(params["source"] != "recent" || params["format"] == "ansi");
    }
}

#[tokio::test]
async fn a_desktop_that_scrolled_back_does_not_hide_the_question() {
    let (_folder, server, source, key) = setup().await;
    server.state().pane["result"]["pane"]["scroll"] =
        json!({"offset_from_bottom": 12, "max_offset_from_bottom": 90, "viewport_rows": 40});
    source
        .terminals()
        .screen(&key, None, Duration::ZERO)
        .await
        .unwrap();
    let read = server.asked("pane.read");
    let read = read.iter().find(|read| read["format"] == "ansi").unwrap();
    assert_eq!(read["source"], "recent");
    assert_eq!(read["lines"], 40);
}

#[tokio::test]
async fn keys_go_to_the_agent_and_text_as_one_paste() {
    let (_folder, server, source, key) = setup().await;
    let terminals = source.terminals();
    terminals
        .input(&key, &keys(&["down", "ctrl+c", "日"]), &rights::lasting())
        .await
        .unwrap();
    let pressed = json!({"target": PANE, "keys": ["down", "ctrl+c", "日"]});
    assert_eq!(
        server.asked("agent.send_keys"),
        std::slice::from_ref(&pressed)
    );
    let text = Input::Text("一行目\n二行目".to_owned());
    terminals
        .input(&key, &text, &rights::lasting())
        .await
        .unwrap();
    // Before the text, a press of nothing asks whether the agent still runs.
    let nothing = json!({"target": PANE, "keys": []});
    assert_eq!(server.asked("agent.send_keys"), [pressed, nothing]);
    assert_eq!(
        server.asked("pane.send_input"),
        [json!({"pane_id": PANE, "text": "一行目\n二行目", "keys": []})]
    );
}

#[tokio::test]
async fn typing_brings_the_next_screen_at_once() {
    let (_folder, server, source, key) = setup().await;
    let terminals = source.terminals();
    let rev = terminals
        .screen(&key, None, Duration::ZERO)
        .await
        .unwrap()
        .rev;
    let mut slowest = Duration::ZERO;
    let mut rev = rev;
    for number in 0..5 {
        let reader = tokio::spawn({
            let (terminals, key) = (terminals.clone(), key.clone());
            async move {
                terminals
                    .screen(&key, Some(rev), Duration::from_secs(5))
                    .await
            }
        });
        tokio::time::sleep(Duration::from_millis(60)).await;
        let (from, to) = (format!("{number}x"), format!("{}x", number + 1));
        let from = if number == 0 { "Bash command" } else { &from };
        server.show(from, &to);
        terminals
            .input(&key, &keys(&["1"]), &rights::lasting())
            .await
            .unwrap();
        let typed = Instant::now();
        rev = reader.await.unwrap().unwrap().rev;
        slowest = slowest.max(typed.elapsed());
    }
    assert!(slowest < Duration::from_millis(200), "{slowest:?}");
}

#[tokio::test]
async fn a_key_that_is_out_of_date_reaches_nothing() {
    let (_folder, server, source, key) = setup().await;
    let terminals = source.terminals();
    for wrong in [
        another_boot(&key),
        another_pane(&key),
        AgentKey::Session("x".to_owned()),
    ] {
        for input in [keys(&["1"]), Input::Text("ls".to_owned())] {
            let refused = terminals.input(&wrong, &input, &rights::lasting()).await;
            assert!(
                matches!(refused, Err(Error::NotFound("terminal"))),
                "{refused:?}"
            );
        }
        let refused = terminals.screen(&wrong, None, Duration::ZERO).await;
        assert!(
            matches!(refused, Err(Error::NotFound("terminal"))),
            "{refused:?}"
        );
    }
    // The agent has ended and its shell is in the pane.
    server.go("exited");
    for input in [keys(&["1"]), Input::Text("rm x".to_owned())] {
        let refused = terminals.input(&key, &input, &rights::lasting()).await;
        assert!(
            matches!(refused, Err(Error::NotFound("terminal"))),
            "{refused:?}"
        );
    }
    assert_eq!(
        server.asked("agent.send_keys"),
        Vec::<serde_json::Value>::new()
    );
    assert_eq!(
        server.asked("pane.send_input"),
        Vec::<serde_json::Value>::new()
    );

    server.stop();
    assert!(
        terminals
            .input(&key, &keys(&["1"]), &rights::lasting())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn what_is_not_a_key_or_a_text_is_refused_before_anything_is_asked() {
    let (_folder, server, source, key) = setup().await;
    let terminals = source.terminals();
    let before = server.state().asked.len();
    let many = vec!["a"; 65];
    let long = "a".repeat(16 * 1024 + 1);
    let inputs = [
        keys(&[]),
        keys(&["enter", "rm -rf"]),
        keys(&["\u{1b}"]),
        keys(&many),
        Input::Text(String::new()),
        Input::Text("a\u{1b}[201~b".to_owned()),
        Input::Text("a\rb".to_owned()),
        Input::Text(long),
    ];
    for input in inputs {
        let refused = terminals.input(&key, &input, &rights::lasting()).await;
        assert!(matches!(refused, Err(Error::Unsupported(_))), "{input:?}");
    }
    let state = server.state();
    let typed = state.asked[before..]
        .iter()
        .any(|(method, _)| method.contains("send") || method == "pane.get");
    assert!(!typed);
}

#[tokio::test]
async fn a_program_in_a_pane_is_located_by_its_environment() {
    let (folder, server, source, key) = setup().await;
    let locator = source.locator();
    let env = |socket: &std::path::Path, pane: &str| Whereabouts {
        herdr_socket: Some(socket.to_owned()),
        herdr_pane: Some(pane.to_owned()),
        ..Whereabouts::default()
    };
    assert_eq!(locator.locate(&env(&server.socket, PANE)).await, Some(key));
    assert_eq!(locator.locate(&env(&server.socket, "w9:p9")).await, None);
    assert_eq!(locator.locate(&Whereabouts::default()).await, None);
    let nowhere = folder.join("none.sock");
    assert_eq!(locator.locate(&env(&nowhere, PANE)).await, None);

    // A server outside the usual places is followed once a program names it.
    let odd = Herdr1::start(&folder.join("odd"));
    let found = locator.locate(&env(&odd.socket, PANE)).await.unwrap();
    let terminals = source.terminals();
    let known = async {
        while terminals
            .screen(&found, None, Duration::ZERO)
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), known)
        .await
        .expect("the server is not followed");
    let folder = terminals.folder(&found);
    assert_eq!(folder.unwrap(), std::path::Path::new("/work/demo"));
}

#[test]
fn whereabouts_come_from_the_variables_the_servers_set() {
    let all = Whereabouts::from_env(|name| match name {
        "HERDR_SOCKET_PATH" => Some("/a/herdr.sock".into()),
        "HERDR_PANE_ID" => Some("w1:p1".into()),
        "HC_TERMINAL_SOCKET" => Some("/b/default.sock".into()),
        "HC_TERMINAL_ID" => Some("".into()),
        _ => None,
    });
    assert_eq!(
        all.herdr_socket.unwrap(),
        std::path::Path::new("/a/herdr.sock")
    );
    assert_eq!(all.herdr_pane.unwrap(), "w1:p1");
    assert_eq!(
        all.core_socket.unwrap(),
        std::path::Path::new("/b/default.sock")
    );
    assert_eq!(all.core_terminal, None);
}
