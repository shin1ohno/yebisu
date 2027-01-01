//! Who began a turn of Codex. `codex queue --resume` does it without any
//! terminal, and the server then runs an allowed command unseen. The notices
//! are as recorded from 0.180.0.
#![allow(clippy::unwrap_used, clippy::panic)]

mod codex_support;

use codex_support::{Host, Server, THREAD, meet, seat};
use serde_json::json;
use std::{path::Path, time::Duration};
use tokio::time::sleep;
use yebisu_bell::source::codex::Seat;

/// Longer than one look at the programs takes here.
const LOOKED: Duration = Duration::from_millis(200);
/// Longer than a program needs from opening a thread to its turn.
const WRITTEN: Duration = Duration::from_millis(2_200);

fn elsewhere(pid: u32) -> Seat {
    seat(pid, Path::new("/elsewhere"))
}

/// A turn in which something is asked; `id` names the request. Returns whether a
/// device could answer. It ends as if a key had answered.
async fn turn(host: &mut Host, server: &mut Server, id: u32) -> bool {
    server.works().await;
    sleep(LOOKED).await;
    host.joined(server).await;
    // For this program itself, which is no sign of anybody else.
    server.goal().await;
    server.command(json!(id), "a").await;
    let asked = host.asked().await;
    server.resolved(json!(id)).await;
    host.ended().await;
    server.idle().await;
    server.call("thread/unsubscribe").await;
    asked.answer.is_some()
}

/// The server has put the thread away and somebody makes it load it again.
async fn loaded_again(server: &mut Server) {
    for status in ["notLoaded", "idle"] {
        let params = json!({ "threadId": THREAD, "status": { "type": status } });
        server.notice("thread/status/changed", params).await;
    }
    server.goal().await;
}

#[tokio::test]
async fn a_queued_turn_has_no_terminal_although_another_codex_is_there() {
    for left in [elsewhere(2), seat(2, &std::env::temp_dir())] {
        let mut host = Host::new();
        let own = seat(1, &host.work());
        host.sit(&[own, left.clone()]);
        let mut server = host.server().await;
        assert!(turn(&mut host, &mut server, 1).await);
        // Its terminal is closed while nothing runs, which the server tells
        // nobody, and `codex queue --resume` begins the next turn.
        host.sit(&[left]);
        assert!(!turn(&mut host, &mut server, 2).await);
        assert!(!turn(&mut host, &mut server, 3).await);
    }
}

/// Otherwise closing one Codex would silence all others.
#[tokio::test]
async fn closing_another_codex_between_turns_changes_nothing() {
    let mut host = Host::new();
    let (own, other) = (seat(1, &host.work()), seat(2, &host.work()));
    host.sit(std::slice::from_ref(&other));
    let mut server = meet(&host.listen()).await;
    let list = server.call("thread/loaded/list").await;
    server.reply(&list, json!({ "data": [] })).await;
    sleep(LOOKED).await;
    // Only the one that came can have begun the new thread.
    host.sit(&[own.clone(), other]);
    server.started(None).await;
    sleep(LOOKED).await;
    host.sit(&[own]);
    assert!(turn(&mut host, &mut server, 1).await);
}

#[tokio::test]
async fn a_thread_that_was_opened_again_has_a_terminal() {
    let mut host = Host::new();
    let (own, other) = (seat(1, &host.work()), elsewhere(2));
    host.sit(&[own, other.clone()]);
    let mut server = host.server().await;
    assert!(turn(&mut host, &mut server, 1).await);
    // `codex resume --last`, with the first message on its command line.
    host.sit(&[other.clone(), elsewhere(3)]);
    loaded_again(&mut server).await;
    assert!(turn(&mut host, &mut server, 2).await);
    // Closed again, and then opened from within the other one, where a person
    // writes the next message.
    host.sit(std::slice::from_ref(&other));
    loaded_again(&mut server).await;
    sleep(WRITTEN).await;
    assert!(turn(&mut host, &mut server, 3).await);
}

/// `codex queue --resume` opens it as well when the server has put it away.
#[tokio::test]
async fn a_queue_that_opens_the_thread_is_no_terminal() {
    let mut host = Host::new();
    let (own, other) = (seat(1, &host.work()), elsewhere(2));
    host.sit(&[own, other.clone()]);
    let mut server = host.server().await;
    assert!(turn(&mut host, &mut server, 1).await);
    host.sit(&[other]);
    loaded_again(&mut server).await;
    assert!(!turn(&mut host, &mut server, 2).await);
    sleep(WRITTEN).await;
    assert!(!turn(&mut host, &mut server, 3).await);
}

/// What was seen counts over a restart of this program, in both directions.
#[tokio::test]
async fn a_restart_knows_who_showed_an_idle_thread() {
    for stays in [true, false] {
        let mut host = Host::new();
        host.restart();
        let (own, other) = (seat(1, &host.work()), elsewhere(2));
        host.sit(&[own, other.clone()]);
        let mut server = host.server().await;
        assert!(turn(&mut host, &mut server, 1).await);
        if !stays {
            host.sit(&[other]);
        }
        host.restart();
        let mut server = meet(&host.listen()).await;
        let list = server.call("thread/loaded/list").await;
        server.reply(&list, json!({ "data": [THREAD] })).await;
        let read = server.call("thread/read").await;
        let idle = json!({ "thread": { "status": { "type": "idle" } } });
        server.reply(&read, idle).await;
        assert_eq!(turn(&mut host, &mut server, 2).await, stays);
    }
}

#[tokio::test]
async fn a_subagent_is_shown_where_its_parent_is() {
    for stays in [true, false] {
        let mut host = Host::new();
        let (own, other) = (seat(1, &host.work()), elsewhere(2));
        host.sit(&[own, other.clone()]);
        let mut server = meet(&host.listen()).await;
        let list = server.call("thread/loaded/list").await;
        server.reply(&list, json!({ "data": [] })).await;
        let parent = json!({ "id": "parent", "parentThreadId": null });
        server
            .notice("thread/started", json!({ "thread": parent }))
            .await;
        sleep(LOOKED).await;
        if !stays {
            host.sit(&[other]);
        }
        server.started(Some("parent")).await;
        assert_eq!(turn(&mut host, &mut server, 1).await, stays);
    }
}
