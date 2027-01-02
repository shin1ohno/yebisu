//! Who shows a question of Codex. Its server runs an allowed command also when
//! no terminal does, so every schedule here ends with what a device may do.
#![allow(clippy::unwrap_used, clippy::panic)]

mod codex_support;

use codex_support::{Asked, Host, Server, THREAD, listen_now, meet, picks, result, seat, soon};
use serde_json::json;
use std::{path::Path, time::Duration};
use yebisu_bell::{
    herdr::{
        boot::Boot,
        directory::{self, Kind, Seen},
    },
    source::{AgentKey, codex::Seat},
};
use yebisu_bell_core::{
    desk::{Closed, HandOver},
    fleet::AgentState,
};

const ELSEWHERE: &str = "/elsewhere";

/// Meets it at a server that has run for long, whose thread waits already.
async fn waiting(host: &Host) -> Server {
    let mut server = meet(&host.listen()).await;
    let list = server.call("thread/loaded/list").await;
    server.reply(&list, json!({ "data": [THREAD] })).await;
    let read = server.call("thread/read").await;
    let status = json!({ "type": "active", "activeFlags": ["waitingOnApproval"] });
    let thread = json!({ "thread": { "status": status } });
    server.reply(&read, thread).await;
    let resume = server.call("thread/resume").await;
    server.reply(&resume, host.thread()).await;
    // For this program itself.
    server.goal().await;
    server
}

/// A device allows it, and the command runs.
async fn runs(server: &mut Server, mut asked: Asked) {
    let handed = asked.answer(picks("c1")).unwrap();
    assert_eq!(server.next().await["result"]["decision"], "accept");
    server.resolved(json!(0)).await;
    assert_eq!(result(handed).await, HandOver::Applied);
}

fn resumed(pid: u32) -> Seat {
    Seat {
        thread: Some(THREAD.to_owned()),
        ..seat(pid, Path::new(ELSEWHERE))
    }
}

/// `codex -C work`, or a conversation resumed in another folder: the terminal
/// that asks is not the one that sits in the thread's folder.
#[tokio::test]
async fn an_idle_terminal_in_the_folder_does_not_stand_for_the_one_that_asks() {
    for asks_from in [Path::new(ELSEWHERE), &std::env::temp_dir()] {
        let mut host = Host::new();
        let (asks, idle) = (seat(1, asks_from), seat(2, &host.work()));
        host.sit(&[asks, idle.clone()]);
        let mut server = host.server().await;
        host.joined(&mut server).await;
        server.command(json!(0), "a").await;
        let mut asked = host.asked().await;
        host.sit(&[idle]);
        // Whoever is faster, nothing reaches the server.
        if let Some(handed) = asked.answer(picks("c1")) {
            assert_eq!(result(handed).await, HandOver::Unknown);
        }
        // The agent still waits, which only a terminal can change.
        let again = host.asked().await;
        assert!(again.answer.is_none() && again.episode != asked.episode);
        server.silent().await;
    }
}

#[tokio::test]
async fn closing_any_terminal_withdraws_before_the_answer() {
    let mut host = Host::new();
    let (asks, other) = (seat(1, &host.work()), seat(2, Path::new(ELSEWHERE)));
    host.sit(&[asks.clone(), other]);
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let mut asked = host.asked().await;
    host.sit(&[asks]);
    let ended = (asked.episode, Closed::Withdrawn);
    assert_eq!(host.ended().await, ended);
    assert!(asked.answer(picks("c1")).is_none());
    assert!(host.asked().await.answer.is_none());
}

/// Each closed terminal could end and repeat every question. They come back once,
/// each with the word which one it was, so that nobody is alerted again.
#[tokio::test]
async fn questions_come_back_once_when_terminals_close() {
    let mut host = Host::new();
    let mine = seat(1, &host.work());
    let idle = |pid| seat(pid, Path::new(ELSEWHERE));
    host.sit(&[mine.clone(), idle(2), idle(3), idle(4)]);
    let mut server = host.server().await;
    host.joined(&mut server).await;
    let mut open = Vec::new();
    for (number, item) in ["a", "b", "c"].into_iter().enumerate() {
        server.command(json!(number), item).await;
        let asked = host.asked().await;
        assert!(asked.answer.is_some() && asked.repeats.is_none());
        open.push(asked);
    }
    let first: Vec<_> = open.iter().map(|asked| asked.episode).collect();
    host.sit(&[mine.clone(), idle(3), idle(4)]);
    let mut ended = Vec::new();
    for _ in &first {
        ended.push(host.ended().await.0);
    }
    ended.sort_unstable();
    assert_eq!(ended, first);
    let mut repeated = Vec::new();
    for _ in &first {
        let again = host.asked().await;
        assert!(again.answer.is_none() && !first.contains(&again.episode));
        repeated.extend(again.repeats);
    }
    repeated.sort_unstable();
    assert_eq!(repeated, first);
    // The others may close as well. Nothing more is known then than before.
    for left in [vec![mine.clone(), idle(4)], vec![mine]] {
        host.sit(&left);
        tokio::time::sleep(Duration::from_secs(6)).await;
    }
    host.quiet().await;
}

#[tokio::test]
async fn after_a_new_connection_an_unrelated_terminal_proves_nothing() {
    for restart in [false, true] {
        let mut host = Host::new();
        // Only now it has a file to remember things in.
        host.restart();
        let (asks, idle) = (seat(1, &host.work()), seat(2, Path::new(ELSEWHERE)));
        host.sit(&[asks, idle.clone()]);
        let mut server = host.server().await;
        host.joined(&mut server).await;
        server.command(json!(0), "a").await;
        let asked = host.asked().await;
        host.sit(std::slice::from_ref(&idle));
        let ended = (asked.episode, Closed::Withdrawn);
        assert_eq!(host.ended().await, ended);
        if restart {
            host.restart();
        }
        drop(server);
        let mut server = waiting(&host).await;
        server.command(json!(0), "a").await;
        let again = host.asked().await;
        assert!(again.answer.is_none(), "restart: {restart}");
        // The same request, as far as this run remembers.
        assert_eq!(again.repeats, (!restart).then_some(asked.episode));
        // Nor does another one in the thread's own folder.
        host.sit(&[idle, seat(3, &host.work())]);
        tokio::time::sleep(Duration::from_secs(6)).await;
        host.quiet().await;
        server.silent().await;
    }
}

/// This program is replaced by a new version while a question waits.
#[tokio::test]
async fn a_restart_goes_on_when_the_same_terminals_are_there() {
    let mut host = Host::new();
    host.restart();
    let there = [seat(1, &host.work()), seat(2, Path::new(ELSEWHERE))];
    host.sit(&there);
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let _asked = host.asked().await;
    host.restart();
    drop(server);
    let mut server = waiting(&host).await;
    server.command(json!(0), "a").await;
    let asked = host.asked().await;
    runs(&mut server, asked).await;
}

#[tokio::test]
async fn a_conversation_that_is_openedagain_asksagain() {
    // How it is opened, and whether a device can then answer.
    let last = |host: &Host| Seat {
        loose: true,
        ..seat(3, &host.work())
    };
    for (names_it, server_tells) in [(true, false), (false, true), (false, false)] {
        let mut host = Host::new();
        host.sit(&[seat(1, &host.work())]);
        let mut server = host.server().await;
        host.joined(&mut server).await;
        server.goal().await;
        server.command(json!(0), "a").await;
        let asked = host.asked().await;
        host.sit(&[]);
        let ended = (asked.episode, Closed::Withdrawn);
        assert_eq!(host.ended().await, ended);
        // Nobody shows it, so nobody is told.
        tokio::time::sleep(Duration::from_secs(4)).await;
        host.quiet().await;
        let opened = if names_it { resumed(3) } else { last(&host) };
        host.sit(&[opened]);
        if server_tells {
            server.goal().await;
        }
        let again = host.asked().await;
        assert_ne!(again.episode, asked.episode);
        if names_it || server_tells {
            runs(&mut server, again).await;
        } else {
            assert!(again.answer.is_none());
            // The sign can also come late.
            host.sit(&[last(&host), resumed(4)]);
            assert_eq!(host.ended().await.0, again.episode);
            let sure = host.asked().await;
            runs(&mut server, sure).await;
        }
    }
}

/// Another client that has come and gone is no terminal that is there.
#[tokio::test]
async fn an_opened_thread_counts_only_with_a_program_that_came() {
    let mut host = Host::new();
    let idle = seat(2, Path::new(ELSEWHERE));
    host.sit(&[seat(1, &host.work()), idle.clone()]);
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.goal().await;
    server.command(json!(0), "a").await;
    let asked = host.asked().await;
    host.sit(std::slice::from_ref(&idle));
    let ended = (asked.episode, Closed::Withdrawn);
    assert_eq!(host.ended().await, ended);
    server.goal().await;
    let again = host.asked().await;
    assert!(again.answer.is_none());
    // One comes later that has nothing to do with it.
    host.sit(&[idle, seat(3, Path::new(ELSEWHERE))]);
    tokio::time::sleep(Duration::from_secs(6)).await;
    host.quiet().await;
}

#[tokio::test]
async fn a_terminal_that_closed_during_the_turn_answers_nothing() {
    let host_with = |left_is_here: bool| async move {
        let mut host = Host::new();
        let (here, there) = (seat(1, &host.work()), seat(2, Path::new(ELSEWHERE)));
        host.sit(&[here.clone(), there.clone()]);
        let mut server = host.server().await;
        server.works().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        host.sit(&[if left_is_here { there } else { here }]);
        host.joined(&mut server).await;
        server.command(json!(0), "a").await;
        host.asked().await.answer.is_some()
    };
    assert!(!host_with(true).await);
    // A person who tidies up before leaving is still asked.
    assert!(host_with(false).await);
}

/// The first terminal starts the server and can ask before this program is
/// there.
#[tokio::test]
async fn the_first_terminal_of_a_new_server_can_be_answered() {
    let mut host = Host::new();
    let listener = listen_now(host.folder.path());
    let mut server = meet(&listener).await;
    let list = server.call("thread/loaded/list").await;
    server.reply(&list, json!({ "data": [THREAD] })).await;
    let read = server.call("thread/read").await;
    let status = json!({ "type": "active", "activeFlags": ["waitingOnApproval"] });
    let thread = json!({ "thread": { "status": status } });
    server.reply(&read, thread).await;
    let resume = server.call("thread/resume").await;
    server.reply(&resume, host.thread()).await;
    server.command(json!(0), "a").await;
    let asked = host.asked().await;
    runs(&mut server, asked).await;
}

/// Herdr's integration for Codex names the conversation of a terminal.
#[tokio::test]
async fn a_terminal_that_herdr_names_can_be_answered_once_that_is_steady() {
    let mut host = Host::new();
    let there = [seat(1, &host.work()), seat(2, Path::new(ELSEWHERE))];
    host.sit(&there);
    let key = AgentKey::Herdr {
        session: "default".to_owned(),
        boot: "1-2".to_owned(),
        pane: "p1".to_owned(),
    };
    host.directory.publish(directory::Server {
        kind: Kind::Herdr,
        session: "default".to_owned(),
        boot: Boot {
            name: "1-2".to_owned(),
            pid: 1,
        },
        socket: "/tmp/herdr.sock".into(),
        agents: vec![Seen {
            key,
            name: "codex".to_owned(),
            place: "work".to_owned(),
            state: AgentState::Waiting,
            turn: 1,
            reports: 1,
            told: None,
            folder: Some(host.work()),
            session: Some(THREAD.to_owned()),
        }],
    });
    let mut server = waiting(&host).await;
    server.command(json!(0), "a").await;
    // It can be about a terminal that has just closed.
    let first = host.asked().await;
    assert!(first.answer.is_none());
    let (ended, _) = soon("a sign that lasts", async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        host.ended().await
    })
    .await;
    assert_eq!(ended, first.episode);
    let sure = host.asked().await;
    runs(&mut server, sure).await;
}
