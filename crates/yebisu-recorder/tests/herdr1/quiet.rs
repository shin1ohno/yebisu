//! The recorder leaves no trace in the programs it records, and says what
//! Herdr says about agents.

use crate::{
    replay::{Memory, gaps},
    server::{Server, sleep},
    stop, watch,
};
use serde_json::json;
use std::fs;
use yebisu_recall::model::Event;
use yebisu_recorder::herdr1::UNSEEN;

fn log(server: &Server, name: &str) -> String {
    fs::read_to_string(server.path(name)).unwrap_or_default()
}

fn report(server: &Server, pane: &str, state: &str) {
    server.call(
        "pane.report_agent",
        json!({"pane_id": pane, "source": "test", "agent": "claude", "state": state}),
    );
}

#[test]
fn an_agent_that_takes_the_mouse_receives_nothing() {
    let Some(server) = Server::start() else {
        return;
    };
    let panes: Vec<String> = (0..4)
        .map(|at| server.pane(&format!("agent{at}")))
        .collect();
    for (at, pane) in panes.iter().enumerate() {
        let (input, winch) = (
            server.path(&format!("{at}.input")),
            server.path(&format!("{at}.winch")),
        );
        server.run(
            pane,
            &format!("agent 40 {} {}", input.display(), winch.display()),
        );
        server.wait_for("the agent", |server| server.screen(pane).contains("ask me"));
        report(&server, pane, "idle");
    }
    // One of them is looked at from the side, as an owner does.
    server.call(
        "pane.scroll",
        json!({"pane_id": panes[1], "offset_from_bottom": 5}),
    );
    // What happened up to here is not the recorder's doing.
    sleep(500);
    let before: Vec<String> = (0..4)
        .map(|at| log(&server, &format!("{at}.input")) + &log(&server, &format!("{at}.winch")))
        .collect();
    let memory = Memory::default();
    let running = watch(&server, &memory);
    sleep(8000);
    stop(running);
    // Attaching again asks for the width and the whole history again.
    let running = watch(&server, &memory);
    sleep(3000);
    let asked = running
        .health()
        .values()
        .map(|health| health.questions)
        .sum::<u64>();
    stop(running);
    assert!(asked > 50, "the recorder did look: {asked}");
    for (at, before) in before.iter().enumerate() {
        let after = log(&server, &format!("{at}.input")) + &log(&server, &format!("{at}.winch"));
        assert_eq!(after, *before, "agent {at} received something");
        assert!(
            memory.of(&format!("agent{at}")).len() > 10,
            "it was recorded"
        );
    }

    // The same programs do notice what the recorder never does.
    server.call(
        "pane.read",
        json!({"pane_id": panes[0], "source": "recent", "format": "text", "lines": 1000}),
    );
    let mut other = server.control(&panes[2], 70, 20);
    sleep(1500);
    drop(other.stdin.take());
    let _ = other.wait();
    let typed = log(&server, "0.input");
    assert!(
        typed.contains("[<6"),
        "a text read types the wheel: {typed:?}"
    );
    assert!(
        log(&server, "2.winch").contains("WINCH"),
        "a control client resizes"
    );
}

#[test]
fn states_turns_and_titles_are_recorded() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let (one, two) = (server.pane("one"), server.pane("two"));
    server.type_line(&one, "printf '\\033]0;⠋ fix the parser\\007'; sleep 30");
    sleep(1500);
    for state in ["working", "blocked", "working", "idle"] {
        report(&server, &one, state);
        sleep(1200);
    }
    // Faster than anybody looks.
    for state in ["working", "idle", "working", "idle", "working"] {
        report(&server, &two, state);
    }
    sleep(1500);
    server.call(
        "pane.release_agent",
        json!({"pane_id": two, "source": "test", "agent": "claude"}),
    );
    sleep(1500);
    let states = |name: &str| -> Vec<String> {
        let entries = memory.of(name);
        let states = entries.iter().filter_map(|(_, event)| match event {
            Event::Status(Some(status)) => Some(status.state.clone()),
            Event::Status(None) => Some("none".to_owned()),
            Event::Turn(_) => Some("turn".to_owned()),
            _ => None,
        });
        states.collect()
    };
    let (first, second) = (states("one"), states("two"));
    eprintln!("{first:?}\n{second:?}");
    let work: Vec<&str> = first
        .iter()
        .map(String::as_str)
        .skip_while(|state| *state != "working")
        .collect();
    assert_eq!(work[..3], ["working", "blocked", "working"]);
    assert!(matches!(work[3], "idle" | "done"), "{work:?}");
    assert_eq!(work.get(4), Some(&"turn"));
    assert!(second.contains(&UNSEEN.to_owned()), "{second:?}");
    let titles: Vec<String> = memory
        .of("one")
        .into_iter()
        .filter_map(|(_, event)| match event {
            Event::Title(title) => Some(title),
            _ => None,
        })
        .collect();
    assert!(titles.contains(&"fix the parser".to_owned()), "{titles:?}");
    assert_eq!(gaps(&memory.of("one")), []);
    stop(watch);
}
