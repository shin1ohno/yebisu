//! The Codex source beside a stand-in for its app server. What the real server
//! does was measured with 0.180.0; docs/bell-codex.md says how.
#![allow(clippy::unwrap_used, clippy::panic)]

mod codex_support;

use codex_support::{Host, THREAD, meet, picks, question, result, rights, seat};
use serde_json::json;
use std::{io::Write as _, path::PathBuf, time::Duration};
use yebisu_bell::{
    herdr::{
        boot::Boot,
        directory::{Kind, Seen, Server},
    },
    source::{AgentKey, SourceEvent},
};
use yebisu_bell_core::{
    answer::PartAnswer,
    desk::{Closed, HandOver},
    fleet::AgentState,
};

#[tokio::test]
async fn an_answer_goes_to_its_own_request_and_counts_once_the_agent_shows_it() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    // Two equal requests; only their numbers differ.
    server.command(json!(7), "a").await;
    server.command(json!(8), "b").await;
    let (mut one, mut two) = (host.asked().await, host.asked().await);
    assert_eq!(one.ask.body, two.ask.body);

    let mut handed = two.answer(picks("c1")).unwrap();
    let answer = json!({ "id": 8, "result": { "decision": "accept" } });
    assert_eq!(server.next().await, answer);
    // That it was sent proves nothing.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(handed.try_recv().is_err());
    server.resolved(json!(8)).await;
    server.item("a", "completed").await;
    server.item("b", "completed").await;
    assert_eq!(result(handed).await, HandOver::Applied);

    let handed = one.answer(picks("c2")).unwrap();
    let answer = json!({ "id": 7, "result": { "decision": "decline" } });
    assert_eq!(server.next().await, answer);
    server.resolved(json!(7)).await;
    server.item("a", "declined").await;
    assert_eq!(result(handed).await, HandOver::Applied);
    server.waits(false).await;
    server.call("thread/unsubscribe").await;
}

#[tokio::test]
async fn a_long_command_counts_when_no_refusal_follows() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(1), "a").await;
    let handed = host.asked().await.answer(picks("c1")).unwrap();
    server.next().await;
    server.resolved(json!(1)).await;
    assert_eq!(result(handed).await, HandOver::Applied);
}

/// The server drops the second answer without a word to anybody.
#[tokio::test]
async fn an_answer_that_came_second_is_lost() {
    for (choice, end) in [("c1", "declined"), ("c2", "completed")] {
        let mut host = Host::new();
        let mut server = host.server().await;
        host.joined(&mut server).await;
        server.command(json!("name"), "a").await;
        let handed = host.asked().await.answer(picks(choice)).unwrap();
        assert_eq!(server.next().await["id"], "name");
        server.resolved(json!("name")).await;
        server.item("a", end).await;
        assert_eq!(result(handed).await, HandOver::Lost);
        host.quiet().await;
    }
}

#[tokio::test]
async fn a_question_answered_at_the_terminal_takes_no_answer() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    server.command(json!(1), "b").await;
    let (mut first, second) = (host.asked().await, host.asked().await);
    server.resolved(json!(0)).await;
    let ended = (first.episode, Closed::AnsweredAtTerminal);
    assert_eq!(host.ended().await, ended);
    assert!(first.answer(picks("c1")).is_none());
    server.silent().await;
    // The other one is as open as before.
    assert!(!second.answer.unwrap().is_closed());
}

/// Any reply, an error too, would close the prompt at the terminal.
#[tokio::test]
async fn what_is_not_understood_is_left_without_a_word() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    let base = json!({ "threadId": THREAD, "turnId": "turn", "itemId": "a" });
    for (number, method) in [
        "mcpServer/elicitation/request",
        "item/permissions/requestApproval",
        "item/tool/call",
        "item/commandExecution/requestApproval2",
        "account/chatgptAuthTokens/refresh",
        "",
    ]
    .iter()
    .enumerate()
    {
        let request = json!({ "method": method, "id": number, "params": base });
        server.send(request).await;
    }
    // Known by name, but not in this form.
    let method = "item/tool/requestUserInput";
    for params in [json!(null), base.clone(), json!({ "questions": "none" })] {
        let request = json!({ "method": method, "id": 90, "params": params });
        server.send(request).await;
    }
    host.quiet().await;
    server.silent().await;
}

#[tokio::test]
async fn a_secret_is_asked_for_at_the_terminal_only() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.send(question(json!(3), "a", true)).await;
    let asked = host.asked().await;
    assert!(asked.answer.is_none());
    assert!(asked.ask.parts.iter().all(|part| part.choices.is_empty()));
    server.silent().await;
}

#[tokio::test]
async fn the_thread_s_file_tells_what_a_question_was_answered_with() {
    let ours = r#"{"answers":{"db":{"answers":["user_note: 自分の言葉"]}}}"#;
    let theirs = r#"{"answers":{"db":{"answers":["A"]}}}"#;
    for (said, expected) in [(ours, HandOver::Applied), (theirs, HandOver::Lost)] {
        let mut host = Host::new();
        std::fs::write(host.file(), "{}\n").unwrap();
        let mut server = host.server().await;
        host.joined(&mut server).await;
        server.send(question(json!(3), "a", false)).await;
        let words = vec![PartAnswer {
            choices: Vec::new(),
            text: Some("自分の言葉".to_owned()),
        }];
        let handed = host.asked().await.answer(words).unwrap();
        let answer = server.next().await;
        let sent = &answer["result"]["answers"]["db"]["answers"];
        assert_eq!(sent, &json!(["user_note: 自分の言葉"]));
        server.resolved(json!(3)).await;
        let payload = json!({ "type": "function_call_output", "call_id": "a", "output": said });
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(host.file())
            .unwrap();
        writeln!(file, "{}", json!({ "payload": payload })).unwrap();
        assert_eq!(result(handed).await, expected);
    }
}

/// It is removed while this program looks whether the prompt is still there.
#[tokio::test]
async fn a_device_removed_during_the_last_look_is_not_heard() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let mut asked = host.asked().await;
    let handed = asked.answer_with(picks("c1"), rights::removed()).unwrap();
    assert_eq!(result(handed).await, HandOver::Unknown);
    server.silent().await;
}

/// The server would run the command although nobody sees it.
#[tokio::test]
async fn without_the_terminal_that_shows_it_nothing_is_answered() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let mut asked = host.asked().await;
    // It closes, and the answer comes before anybody has noticed.
    host.seats.lock().unwrap().replace(Vec::new());
    let handed = asked.answer(picks("c1")).unwrap();
    assert_eq!(result(handed).await, HandOver::Unknown);
    server.silent().await;

    // Nobody shows this one from the start. It can still be looked at.
    server.command(json!(1), "b").await;
    assert!(host.asked().await.answer.is_none());

    // Somebody opens Codex again and lets it go on.
    server.resolved(json!(0)).await;
    server.resolved(json!(1)).await;
    host.ended().await;
    server.idle().await;
    server.call("thread/unsubscribe").await;
    host.sit(&[seat(5, &host.work())]);
    server.goal().await;
    host.joined(&mut server).await;
    server.command(json!(2), "c").await;
    let mut asked = host.asked().await;
    host.sit(&[]);
    assert_eq!(
        host.ended().await,
        (asked.episode, Closed::Withdrawn),
        "noticed without an answer"
    );
    assert!(asked.answer(picks("c1")).is_none());
    // A system that does not tell is no permission.
    server.resolved(json!(2)).await;
    server.idle().await;
    server.call("thread/unsubscribe").await;
    host.sit(&[seat(6, &host.work())]);
    server.goal().await;
    host.joined(&mut server).await;
    server.command(json!(3), "d").await;
    let mut asked = host.asked().await;
    *host.seats.lock().unwrap() = None;
    let handed = asked.answer(picks("c1")).unwrap();
    assert_eq!(result(handed).await, HandOver::Unknown);
    server.silent().await;
}

#[tokio::test]
async fn a_lost_connection_ends_its_questions_and_the_next_brings_them_again() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    server.command(json!(1), "b").await;
    let (mut open, mut sent) = (host.asked().await, host.asked().await);
    let handed = sent.answer(picks("c1")).unwrap();
    server.next().await;
    drop(server);
    assert_eq!(result(handed).await, HandOver::Unknown);
    let ended = host.ended().await;
    assert_eq!(ended, (open.episode, Closed::Withdrawn));
    assert!(open.answer(picks("c1")).is_none());

    // The new run counts from zero again, and its request is another one.
    let mut server = meet(&host.listen()).await;
    let list = server.call("thread/loaded/list").await;
    let first = json!({ "data": ["other"], "nextCursor": "more" });
    server.reply(&list, first).await;
    let read = server.call("thread/read").await;
    assert_eq!(read["params"]["includeTurns"], false);
    let idle = json!({ "thread": { "status": { "type": "idle" } } });
    server.reply(&read, idle).await;
    let list = server.call("thread/loaded/list").await;
    assert_eq!(list["params"], json!({ "cursor": "more" }));
    let rest = json!({ "data": [THREAD], "nextCursor": null });
    server.reply(&list, rest).await;
    let read = server.call("thread/read").await;
    let status = json!({ "type": "active", "activeFlags": ["waitingOnUserInput"] });
    server
        .reply(&read, json!({ "thread": { "status": status } }))
        .await;
    let resume = server.call("thread/resume").await;
    // Its request can be faster than the reply.
    server.command(json!(0), "z").await;
    host.quiet().await;
    server.reply(&resume, host.thread()).await;
    let again = host.asked().await;
    assert!(again.episode != open.episode && again.episode != sent.episode);
    assert_eq!(again.repeats, None);
    assert_eq!(host.events.try_recv().ok().map(|_| ()), None);
}

#[tokio::test]
async fn a_request_that_is_sent_again_is_not_asked_again() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let mut asked = host.asked().await;
    server.command(json!(0), "a").await;
    host.quiet().await;
    let handed = asked.answer(picks("c1")).unwrap();
    server.next().await;
    server.command(json!(0), "a").await;
    server.resolved(json!(0)).await;
    assert_eq!(result(handed).await, HandOver::Applied);
    assert!(matches!(host.event().await, SourceEvent::Resumed { .. }));

    // One name for two requests: an answer could mean either.
    server.command(json!(1), "b").await;
    let asked = host.asked().await;
    server.command(json!(1), "c").await;
    let ended = (asked.episode, Closed::Withdrawn);
    assert_eq!(host.ended().await, ended);
}

/// They are understood side by side, and one can take much longer.
#[tokio::test]
async fn questions_are_told_in_the_order_they_were_asked() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    let lines = "x\n".repeat(400_000);
    let kind = json!({ "type": "add" });
    let changes = json!([{ "path": "/home/user/project/x", "kind": kind, "diff": lines }]);
    let item = json!({ "type": "fileChange", "id": "p", "changes": changes });
    let begun = json!({ "item": item, "threadId": THREAD });
    server.notice("item/started", begun).await;
    let params = json!({ "threadId": THREAD, "turnId": "turn", "itemId": "p" });
    let method = "item/fileChange/requestApproval";
    let request = json!({ "method": method, "id": 0, "params": params });
    server.send(request).await;
    for id in 1..20 {
        server.command(json!(id), "a").await;
    }
    let mut last = host.asked().await;
    assert_eq!(last.ask.title, "ファイルの変更");
    for _ in 1..20 {
        let next = host.asked().await;
        assert!(last.episode < next.episode);
        last = next;
    }
}

#[tokio::test]
async fn a_file_change_is_shown_as_it_was_last_told() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    let change = |text: &str| {
        let kind = json!({ "type": "add" });
        json!([{ "path": "/home/user/project/new.txt", "kind": kind, "diff": text }])
    };
    let begun = |text: &str| {
        let item = json!({ "type": "fileChange", "id": "p", "changes": change(text) });
        json!({ "item": item, "threadId": THREAD })
    };
    let request = |id: u64, item: &str| {
        let params = json!({ "threadId": THREAD, "turnId": "turn", "itemId": item });
        json!({ "method": "item/fileChange/requestApproval", "id": id, "params": params })
    };
    server.notice("item/started", begun("one\n")).await;
    let updated = json!({ "threadId": THREAD, "itemId": "p", "changes": change("two\n") });
    server.notice("item/fileChange/patchUpdated", updated).await;
    server.send(request(0, "p")).await;
    let asked = host.asked().await;
    assert!(asked.ask.body.contains("+two") && !asked.ask.body.contains("+one"));
    // Nobody may allow what cannot be shown.
    server.send(request(1, "unknown")).await;
    let asked = host.asked().await;
    let choices = &asked.ask.parts[0].choices;
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].id, "c2");
}

#[tokio::test]
async fn questions_end_with_their_thread_or_when_it_waits_no_more() {
    let mut host = Host::new();
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let asked = host.asked().await;
    // These two messages can cross.
    server.waits(false).await;
    server.waits(true).await;
    host.quiet().await;
    server.waits(false).await;
    let ended = (asked.episode, Closed::AnsweredAtTerminal);
    assert_eq!(host.ended().await, ended);

    server.call("thread/unsubscribe").await;
    host.joined(&mut server).await;
    server.command(json!(1), "b").await;
    let asked = host.asked().await;
    let closed = json!({ "threadId": THREAD });
    server.notice("thread/closed", closed).await;
    let ended = (asked.episode, Closed::Withdrawn);
    assert_eq!(host.ended().await, ended);
}

/// The app opens the terminal of a question, so a wrong one is worse than none.
#[tokio::test]
async fn a_terminal_of_herdr_is_named_only_when_there_is_one_that_fits() {
    let key = |pane: &str| AgentKey::Herdr {
        session: "default".to_owned(),
        boot: "1-2".to_owned(),
        pane: pane.to_owned(),
    };
    let folder = Host::new().work();
    // Panes with an agent, its folder and thread; programs; the pane named.
    let codex = |pane, thread| ("codex", pane, folder.clone(), thread);
    let elsewhere = ("codex", "p9", PathBuf::from("/elsewhere"), None);
    let claude = ("claude", "p8", folder.clone(), None);
    let cases = [
        (vec![], 1, None),
        (vec![codex("p1", None), elsewhere, claude], 1, Some("p1")),
        // One of the programs is outside Herdr.
        (vec![codex("p1", None)], 2, None),
        (vec![codex("p1", None), codex("p2", None)], 2, None),
        (
            vec![codex("p1", None), codex("p2", Some(THREAD))],
            2,
            Some("p2"),
        ),
    ];
    for (panes, programs, expected) in cases {
        let mut host = Host::new();
        let seats = (0..programs).map(|pid| seat(pid, &folder)).collect();
        host.seats.lock().unwrap().replace(seats);
        let agents = panes.into_iter().map(|(name, pane, folder, thread)| Seen {
            key: key(pane),
            name: name.to_owned(),
            place: "work".to_owned(),
            state: AgentState::Working,
            turn: 1,
            reports: 1,
            told: None,
            folder: Some(folder),
            session: thread.map(str::to_owned),
        });
        host.directory.publish(Server {
            kind: Kind::Herdr,
            session: "default".to_owned(),
            boot: Boot {
                name: "1-2".to_owned(),
                pid: 1,
            },
            socket: "/tmp/herdr.sock".into(),
            agents: agents.collect(),
        });
        let mut server = host.server().await;
        server.waits(true).await;
        let resume = server.call("thread/resume").await;
        server.reply(&resume, json!({ "cwd": folder })).await;
        server.command(json!(0), "a").await;
        let SourceEvent::Asked { agent, .. } = host.event().await else {
            panic!("no question");
        };
        assert_eq!(agent, expected.map(key));
    }
}

/// The pane of a question is moved, or its Herdr is replaced: the terminal has
/// another name, which the app needs to open it.
#[tokio::test]
async fn a_terminal_of_herdr_keeps_its_question_under_another_name() {
    let mut host = Host::new();
    let key = |boot: &str, pane: &str| AgentKey::Herdr {
        session: "default".to_owned(),
        boot: boot.to_owned(),
        pane: pane.to_owned(),
    };
    let publish = |host: &Host, boot: &str, panes: &[&str]| {
        let seen = |pane: &&str| Seen {
            key: key(boot, pane),
            name: "codex".to_owned(),
            place: "work".to_owned(),
            state: AgentState::Waiting,
            turn: 1,
            reports: 1,
            told: None,
            folder: Some(host.work()),
            session: None,
        };
        host.directory.publish(Server {
            kind: Kind::Herdr,
            session: "default".to_owned(),
            boot: Boot {
                name: boot.to_owned(),
                pid: 1,
            },
            socket: "/tmp/herdr.sock".into(),
            agents: panes.iter().map(seen).collect(),
        });
    };
    publish(&host, "1", &["p1"]);
    let mut server = host.server().await;
    host.joined(&mut server).await;
    server.command(json!(0), "a").await;
    let asked = host.asked().await;
    // For a moment the server lists nothing.
    publish(&host, "2", &[]);
    host.quiet().await;
    publish(&host, "2", &["p2"]);
    let SourceEvent::Moved { episode, agent, .. } = host.event().await else {
        panic!("not moved");
    };
    assert_eq!((episode, agent), (asked.episode, key("2", "p2")));
    // Which of two it is, nobody can say.
    publish(&host, "3", &["p3", "p4"]);
    host.quiet().await;
    assert!(!asked.answer.unwrap().is_closed());
}
