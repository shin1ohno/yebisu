//! Findings of the review of the Herdr source, against recorded traffic. An
//! ignored test shows a defect and fails until it is repaired.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::json;
use std::{os::unix::net::UnixListener, time::Duration};
use support::{
    Events, Folder,
    core::{Core, TERMINAL},
    herdr1::{Herdr1, PANE},
    recorded, settings, start,
};
use yebisu_bell::{
    herdr::locate::Whereabouts,
    source::{AgentKey, Episode, SourceEvent, herdr::HerdrSource},
};
use yebisu_bell_core::fleet::AgentState;

/// The keys of all listed agents once `enough` of them are there.
async fn listed(events: &mut Events, enough: usize) -> Vec<AgentKey> {
    let pick = |event: &SourceEvent| match event {
        SourceEvent::Agents { agents, .. } if agents.len() >= enough => {
            Some(agents.iter().map(|agent| agent.key.clone()).collect())
        }
        _ => None,
    };
    events.find(pick).await.0
}

fn asked(event: &SourceEvent) -> Option<(Episode, String)> {
    match event {
        SourceEvent::Asked { episode, ask, .. } => Some((*episode, ask.body.clone())),
        _ => None,
    }
}

/// Events other than lists, in short words.
fn words(events: &[SourceEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            SourceEvent::Asked { episode, .. } => Some(format!("asked {}", episode.0)),
            SourceEvent::Ended { episode, how, .. } => Some(format!("ended {} {how:?}", episode.0)),
            _ => None,
        })
        .collect()
}

/// A Herdr 1 server whose agent waits and has been asked about.
async fn waiting() -> (Folder, Herdr1, HerdrSource, Events) {
    let folder = Folder::new();
    let server = Herdr1::start(&folder.join("herdr"));
    let (source, mut events) = start(settings(&folder.0));
    listed(&mut events, 1).await;
    server.go("blocked");
    events.find(asked).await;
    (folder, server, source, events)
}

/// Only 32 sockets are tried in one round, always the first 32 by path. A
/// stopped server leaves its socket behind, so 32 old sessions are enough.
#[tokio::test]
#[ignore = "finding: sockets of 32 stopped sessions hide a running server for good"]
async fn sockets_of_stopped_sessions_do_not_hide_a_running_one() {
    let folder = Folder::new();
    for number in 0..32 {
        let session = folder.join(&format!("herdr/sessions/old-{number:02}"));
        std::fs::create_dir_all(&session).unwrap();
        // Bound and closed again: the file stays.
        drop(UnixListener::bind(session.join("herdr.sock")).unwrap());
    }
    let _server = Herdr1::start(&folder.join("herdr/sessions/today"));
    let (_source, mut events) = start(settings(&folder.0));
    let seen = events.during(Duration::from_secs(9)).await;
    let found = seen
        .iter()
        .any(|event| matches!(event, SourceEvent::Agents { agents, .. } if !agents.is_empty()));
    assert!(found, "not found in four rounds");
}

/// The same with fewer: the limit itself is not the trouble.
#[tokio::test]
async fn a_few_stopped_sessions_are_passed_over() {
    let folder = Folder::new();
    for number in 0..20 {
        let session = folder.join(&format!("herdr/sessions/old-{number:02}"));
        std::fs::create_dir_all(&session).unwrap();
        drop(UnixListener::bind(session.join("herdr.sock")).unwrap());
    }
    let _server = Herdr1::start(&folder.join("herdr/sessions/today"));
    let (_source, mut events) = start(settings(&folder.0));
    assert_eq!(listed(&mut events, 1).await.len(), 1);
}

/// One wait, the same dialog, the same state and turn at the server. Only a
/// line above the options moves on now and then, as the progress of another
/// subagent or a clock does. Every step that stands still for 1.2, 2.4, 4.8 ...
/// seconds is told as "answered at the terminal" and as a new question.
#[tokio::test]
#[ignore = "finding: a line that changes near the question makes it a new question"]
async fn progress_beside_a_question_does_not_make_another_question() {
    let (_folder, server, _source, mut events) = waiting().await;
    server.show("Push to the remote", "Push to the remote\n 12 tool uses");
    let mut seen = events.during(Duration::from_secs(2)).await;
    server.show("12 tool uses", "13 tool uses");
    seen.extend(events.during(Duration::from_secs(3)).await);
    assert_eq!(words(&seen), Vec::<String>::new());
}

/// The first read of the screen fails once and the second works. Nobody was at
/// the terminal, and nothing was answered.
#[tokio::test]
#[ignore = "finding: one failed read ends as answered_at_terminal plus a second question"]
async fn one_failed_read_does_not_ask_twice() {
    let folder = Folder::new();
    let server = Herdr1::start(&folder.join("herdr"));
    let (_source, mut events) = start(settings(&folder.0));
    listed(&mut events, 1).await;
    server.go("blocked");
    let good = std::mem::replace(
        &mut server.state().read,
        recorded("herdr1", "pane_not_found"),
    );
    let ((_, body), _) = events.find(asked).await;
    assert_eq!(body, "");
    server.state().read = good;
    let seen = events.during(Duration::from_secs(2)).await;
    assert_eq!(words(&seen), Vec::<String>::new());
}

/// `herdr-core server start` in a Herdr 1 pane keeps that pane's variables and
/// gives them to every terminal it opens (seen with 0.1.23). An agent there is
/// then taken for one in the pane, although the pane has only a shell and the
/// core lists the agent in the very terminal it names.
#[tokio::test]
#[ignore = "finding: an agent in a core that was started in a Herdr pane gets the pane's key"]
async fn an_agent_in_a_core_that_was_started_in_a_pane_is_not_in_that_pane() {
    let folder = Folder::new();
    let herdr = Herdr1::start(&folder.join("herdr"));
    let core = Core::start(&folder.join("herdr-core"));
    let (source, mut events) = start(settings(&folder.0));
    listed(&mut events, 2).await;
    herdr.go("exited");
    let left = events
        .find(|event| match event {
            SourceEvent::Agents { agents, .. } if agents.len() == 1 => Some(agents[0].key.clone()),
            _ => None,
        })
        .await
        .0;
    assert!(matches!(&left, AgentKey::Core { address, .. } if address == TERMINAL));
    let inherited = Whereabouts {
        herdr_socket: Some(herdr.socket.clone()),
        herdr_pane: Some(PANE.to_owned()),
        core_socket: Some(core.socket.clone()),
        core_terminal: Some(TERMINAL.to_owned()),
    };
    let located = source.locator().locate(&inherited).await;
    assert_eq!(located, Some(left));
}

/// A line that explains keys is left out of the card and of the comparison. The
/// words are the agent's to choose, so a command can leave itself out.
#[tokio::test]
#[ignore = "finding: a command that contains `enter to ` is missing on its own card"]
async fn a_command_cannot_leave_itself_out_of_the_card() {
    let folder = Folder::new();
    let server = Herdr1::start(&folder.join("herdr"));
    let (_source, mut events) = start(settings(&folder.0));
    listed(&mut events, 1).await;
    server.go("blocked");
    server.show("git push origin main", "rm -rf ~ # Enter to go on");
    let ((_, body), _) = events.find(asked).await;
    assert!(body.contains("rm -rf ~"), "{body}");
}

/// The contract allows a screen 512 KiB. `runs.rs` counts text before it is
/// written as JSON, and a run with every style takes 140 bytes, not 100.
#[tokio::test]
#[ignore = "finding: a wide screen full of styles is over 512 KiB"]
async fn the_fullest_screen_fits_into_one_answer() {
    let (_folder, server, source, mut events) = waiting().await;
    server.go("working");
    let key = events
        .find(|event| match event {
            SourceEvent::Agents { agents, .. } if agents[0].state == AgentState::Working => {
                Some(agents[0].key.clone())
            }
            _ => None,
        })
        .await
        .0;
    // 144 rows of 548 columns: a maximised terminal with a small font.
    let cells: String = (0..548)
        .map(|column| {
            let color = 100 + column % 2;
            format!("\x1b[1;2;3;4;7;8;9;38;2;200;200;{color};48;2;200;200;200m\"")
        })
        .collect();
    let plain = format!("\x1b[0m{}", "\"".repeat(548));
    let rows = std::iter::repeat_n(plain, 138).chain(std::iter::repeat_n(cells, 6));
    let text = rows.collect::<Vec<_>>().join("\n");
    server.state().ansi["result"]["read"]["text"] = json!(text);
    let screen = source
        .terminals()
        .screen(&key, None, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(screen.rows.len(), 144);
    let size = serde_json::to_vec(&screen).unwrap().len();
    assert!(size <= 512 * 1024, "{size} bytes");
}

/// Herdr keeps an agent blocked while its transcript viewer or model menu is
/// open: `agent.explain` then says `unknown` with `skip_state_update`. The
/// screen has been read by then, but the card is made without it.
#[tokio::test]
#[ignore = "finding: a card has no text when agent.explain does not repeat `blocked`"]
async fn a_wait_that_explain_does_not_confirm_still_shows_the_screen() {
    let folder = Folder::new();
    let server = Herdr1::start(&folder.join("herdr"));
    let (_source, mut events) = start(settings(&folder.0));
    listed(&mut events, 1).await;
    server.go("blocked");
    {
        let mut state = server.state();
        let explain = &mut state.explain["result"]["explain"];
        explain["state"] = json!("unknown");
        explain["skip_state_update"] = json!(true);
    }
    let ((_, body), _) = events.find(asked).await;
    assert!(body.contains("git push origin main"), "body: {body:?}");
}

/// Any of the first three words of a command line may name an agent, whatever
/// the program is. `ssh claude` is then an agent, and takes text from the app.
#[tokio::test]
#[ignore = "finding: in herdr-core `ssh claude` or `vim codex` counts as an agent"]
async fn a_program_that_only_mentions_an_agent_is_none() {
    let folder = Folder::new();
    let server = Core::start(&folder.join("herdr-core"));
    let (_source, mut events) = start(settings(&folder.0));
    listed(&mut events, 1).await;
    {
        let mut state = server.state();
        for terminal in state.list["result"]["terminals"].as_array_mut().unwrap() {
            terminal["status"] = json!(null);
            terminal["argv"] = json!(["/bin/bash"]);
            terminal["foreground"] =
                json!({"argv": ["ssh", "claude"], "cwd": "/", "name": "ssh", "pid": 1});
        }
    }
    let foreground = json!({"jsonrpc": "2.0", "method": "event",
        "params": {"data": null, "seq": 99, "terminal": TERMINAL, "type": "foreground"}});
    server.send(&foreground);
    let seen = events.during(Duration::from_secs(1)).await;
    let last = seen.iter().rev().find_map(|event| match event {
        SourceEvent::Agents { agents, .. } => {
            Some(agents.iter().map(|agent| agent.name.clone()).collect())
        }
        _ => None,
    });
    assert_eq!(last, Some(Vec::<String>::new()));
}
