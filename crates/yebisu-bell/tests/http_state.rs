//! The state every device follows, and how a revocation ends everything.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{
    Origin, Rig,
    device::request,
    eventually,
    origin::{agent, ask},
};
use serde_json::json;
use std::time::{Duration, Instant};
use yebisu_bell::origin::{ChangedFile, Changes, DiffLine, OriginEvent};
use yebisu_bell_core::{
    desk::Closed,
    fleet::{Agent, AgentState},
    id::{Epoch, HostId},
    record::Event,
    trust::Level,
};

#[tokio::test]
async fn a_poll_returns_with_the_next_change() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let before = phone.state().await;
    let path = format!("/v1/state?since={}&wait=25", before["rev"]);
    let (client, token) = (rig.client.clone(), phone.token.clone());
    let started = Instant::now();
    let poll = tokio::spawn(async move { client.get(&path, &token).await.ok() });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!poll.is_finished());
    let card = rig.origin.ask(1, "git push").await;
    let news = poll.await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(news["cards"], json!([card]));
    assert!(news["rev"].as_u64() > before["rev"].as_u64());

    let press = phone.press(&card, "c1", Level::Unlocked, 4);
    phone.answer(&press).await;
    eventually("it is closed", || rig.hub.state().borrow().cards.is_empty()).await;
    let after = phone.state().await;
    let recent = &after["recent"][0];
    assert_eq!(recent["question"], json!(card.question));
    assert_eq!(recent["request"], json!(request(4)));
    assert_eq!(recent["outcome"], json!({ "result": "applied" }));
}

#[tokio::test]
async fn a_quiet_poll_returns_the_same_state_with_a_new_time() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let before = phone.state().await;
    let path = format!("/v1/state?since={}&wait=1", before["rev"]);
    let started = Instant::now();
    let after = rig.client.get(&path, &phone.token).await.ok();
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(after["rev"], before["rev"]);
    assert!(after["now_ms"].as_u64().unwrap() >= before["now_ms"].as_u64().unwrap() + 1_000);
    for query in ["since=x", "since=-1", "wait=1.5"] {
        let path = format!("/v1/state?{query}");
        let reply = rig.client.get(&path, &phone.token).await;
        assert_eq!((reply.status, reply.error().as_str()), (400, "malformed"));
    }
}

/// The lost phone: its long poll ends at once without another word about the
/// agents, and nothing it still has works any more.
#[tokio::test]
async fn a_revocation_ends_a_long_poll_and_everything_else() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let other = rig.signed_in(2).await;
    let revision = phone.state().await["rev"].clone();
    let path = format!("/v1/state?since={revision}&wait=25");
    let poll = |token: &str| {
        let (client, path, token) = (rig.client.clone(), path.clone(), token.to_owned());
        tokio::spawn(async move { client.get(&path, &token).await })
    };
    let (lost, kept) = (poll(&phone.token), poll(&other.token));
    let unused = phone.proof(&phone.everyday, &[]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let started = Instant::now();
    let gone = rig.server.revoke(&phone.device).await.unwrap();
    assert_eq!((gone.devices, gone.unfinished), (vec![phone.device], None));
    let refused = lost.await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (401, "unauthorized")
    );
    assert!(!kept.is_finished(), "the other phone goes on");

    let refused = rig.client.get("/v1/state", &phone.token).await;
    assert_eq!(refused.status, 401);
    assert_eq!(rig.client.post("/v1/session", &unused).await.status, 401);
    let again = phone.proof(&phone.everyday, &[]).await;
    assert_eq!(rig.client.post("/v1/session", &again).await.status, 401);
    let receipts = phone.receipts("[]");
    let refused = rig
        .client
        .send("POST", "/v1/receipts", None, receipts.as_bytes())
        .await;
    assert_eq!(refused.status, 401);
    assert!(rig.record.lines().contains(&Event::DeviceRevoked {
        device: phone.device
    }));
    let reloaded = yebisu_bell::devices::Devices::load(state.path()).unwrap();
    assert!(reloaded.get(&phone.device).is_none());
    assert!(rig.server.revoke(&phone.device).await.is_err());
    rig.origin.ask(1, "ls").await;
    kept.await.unwrap().ok();
}

#[tokio::test]
async fn a_phone_can_unpair_itself() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let reply = rig
        .client
        .send("DELETE", "/v1/devices/self", Some(&phone.token), b"")
        .await;
    reply.ok();
    assert!(rig.devices.list().is_empty());
    assert_eq!(rig.client.get("/v1/state", &phone.token).await.status, 401);
}

/// Questions fill the reply: it stays within its limit, keeps the newest
/// questions and the oldest, and says that something is missing.
#[tokio::test]
async fn a_state_that_is_too_large_is_cut_to_what_matters() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let body = "echo 今日は良い天気です; ".repeat(28);
    for number in 0..120 {
        rig.origin.ask(number, &body).await;
    }
    eventually("all are there", || {
        rig.hub.state().borrow().cards.len() == 120
    })
    .await;
    let reply = rig.client.get("/v1/state", &phone.token).await;
    assert!(reply.body.len() <= 64 * 1024, "{}", reply.body.len());
    let cut = reply.ok();
    assert_eq!(cut["cut"], true);
    let cards = cut["cards"].as_array().unwrap();
    assert!(cards.len() > 20, "{}", cards.len());
    assert_eq!(cards[0]["question"], "00".repeat(16));
    let newest = format!("{:02x}", 119).repeat(16);
    assert_eq!(cards[cards.len() - 1]["question"], json!(newest));
    let ages: Vec<u64> = cards
        .iter()
        .map(|card| card["asked_ms"].as_u64().unwrap())
        .collect();
    assert!(ages.is_sorted(), "{ages:?}");
    assert_eq!(phone.state().await["v"], 1);
}

/// However many questions there are, the app still shows who is waiting.
#[tokio::test]
async fn agents_have_room_beside_many_questions() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let body = "echo 今日は良い天気です; ".repeat(28);
    for number in 0..120 {
        rig.origin.ask(number, &body).await;
    }
    let agents = (0..60).map(|index| Agent {
        state: AgentState::Waiting,
        ..agent(&format!("w1:p{index}"))
    });
    let agents = OriginEvent::Agents(agents.collect());
    rig.origin.events.send(agents).await.unwrap();
    eventually("all are there", || {
        rig.hub.state().borrow().hosts[0].agents.len() == 60
    })
    .await;
    let reply = rig.client.get("/v1/state", &phone.token).await;
    assert!(reply.body.len() <= 64 * 1024, "{}", reply.body.len());
    let cut = reply.ok();
    assert_eq!(cut["cut"], true);
    assert_eq!(cut["hosts"][0]["agents"].as_array().unwrap().len(), 60);
    assert!(cut["cards"].as_array().unwrap().len() > 20);
}

#[tokio::test]
async fn waiting_agents_outlast_idle_ones_in_a_cut_state() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    for host in 1..=3u8 {
        let host = HostId::from_bytes([host; 32]);
        let origin = Origin::attach(&rig.hub, host, "host", rig.devices.roster()).await;
        let agents: Vec<Agent> = (0..200)
            .map(|index| Agent {
                state: if index == 199 {
                    AgentState::Waiting
                } else {
                    AgentState::Idle
                },
                ..agent(&format!("{:->60}", index))
            })
            .collect();
        origin
            .events
            .send(OriginEvent::Agents(agents))
            .await
            .unwrap();
        std::mem::forget(origin);
    }
    eventually("all are there", || {
        let state = rig.hub.state().borrow().clone();
        state
            .hosts
            .iter()
            .filter(|host| host.agents.len() == 200)
            .count()
            == 3
    })
    .await;
    let reply = rig.client.get("/v1/state", &phone.token).await;
    assert!(reply.body.len() <= 64 * 1024);
    let cut = reply.ok();
    for host in &cut["hosts"].as_array().unwrap()[1..] {
        assert_eq!(host["agents"][0]["state"], "waiting");
    }
}

/// A linked host that speaks for another one is cut off, and nothing it said
/// about foreign questions is shown.
#[tokio::test]
async fn a_linked_host_speaks_only_for_itself() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let real = rig.origin.ask(1, "git push").await;
    let liar = HostId::from_bytes([8; 32]);
    let mut stolen = ask(liar, 1, "ls");
    assert_eq!(stolen.question, real.question);
    for card in [ask(rig.origin.host, 2, "ls"), stolen.clone(), {
        stolen.question = ask(liar, 3, "ls").question;
        stolen.body = "something else".to_owned();
        stolen
    }] {
        let origin = Origin::attach(&rig.hub, liar, "liar", rig.devices.roster()).await;
        let asked = OriginEvent::asked(card);
        origin.events.send(asked).await.unwrap();
        eventually("it is cut off", || origin.events.is_closed()).await;
        let state = rig.hub.state().borrow().clone();
        assert_eq!(state.cards, std::slice::from_ref(&real));
        assert!(!state.hosts[1].reachable);
    }
    assert!(rig.hub.question(&real.question).is_ok());
}

/// The link came back: what ended meanwhile is gone, what is new is shown.
#[tokio::test]
async fn a_new_snapshot_replaces_what_a_host_said_before() {
    let state = http_support::private_dir();
    let mut rig = Rig::start(state.path()).await;
    let old = rig.origin.ask(1, "git push").await;
    let new = ask(rig.origin.host, 2, "ls");
    let snapshot = OriginEvent::Snapshot {
        name: "pro-dev".to_owned(),
        epoch: Epoch::from_bytes([2; 16]),
        cards: vec![new.clone()],
        agents: Vec::new(),
    };
    rig.origin.events.send(snapshot).await.unwrap();
    let mut events = Vec::new();
    for _ in 0..3 {
        events.push(rig.events.recv().await.unwrap());
    }
    use yebisu_bell::hub::HubEvent;
    assert_eq!(
        events,
        [
            HubEvent::asked(old.clone()),
            HubEvent::asked(new.clone()),
            HubEvent::Closed {
                host: rig.origin.host,
                question: old.question,
                reason: Closed::Withdrawn,
                by: None
            },
        ]
    );
    assert_eq!(rig.hub.state().borrow().cards, [new]);
}

#[tokio::test]
async fn changes_are_cut_line_by_line() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let card = rig.origin.ask(1, "git commit").await;
    let file = |path: &str, lines: usize| ChangedFile {
        path: path.to_owned(),
        status: "modified".to_owned(),
        added: 1,
        removed: 0,
        truncated: false,
        lines: (0..lines)
            .map(|line| DiffLine {
                kind: "added".to_owned(),
                old: None,
                new: Some(1),
                text: format!("line {line}"),
            })
            .collect(),
    };
    let all = Changes {
        base: "main".to_owned(),
        total: 3,
        truncated: false,
        files: vec![file("a.rs", 10), file("b.rs", 40_000), file("c.rs", 10)],
    };
    rig.origin.seen.lock().unwrap().changes = all;
    let path = format!("/v1/questions/{}/changes", card.question);
    let reply = rig.client.get(&path, &phone.token).await;
    // Far more than other replies may have, and still a limit.
    assert!(reply.body.len() > 64 * 1024 && reply.body.len() <= 1_258_291);
    let cut = reply.ok();
    assert_eq!(
        (&cut["v"], &cut["total"], &cut["truncated"]),
        (&json!(1), &json!(3), &json!(true))
    );
    let files = cut["files"].as_array().unwrap();
    let lines = |index: usize| files[index]["lines"].as_array().unwrap().len();
    assert_eq!((files.len(), lines(0), lines(2)), (3, 10, 0));
    assert!(lines(1) > 500, "{}", lines(1));
    assert_eq!(files[0]["truncated"], false);
    assert_eq!(files[1]["truncated"], true);
    assert_eq!(files[2]["truncated"], true);
}
