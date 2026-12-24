//! Answers over the network: one request each, at most once, and never to
//! another question than the one that was signed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Origin, Phone, Rig, device::request, eventually};
use serde_json::json;
use std::{sync::atomic::Ordering, time::Duration};
use yebisu_bell_core::{
    answer::PartAnswer,
    desk::{Closed, Outcome},
    id::{HostId, QuestionId},
    record::Event,
    trust::Level,
};

const SATELLITE: HostId = HostId::from_bytes([8; 32]);

async fn linked(rig: &Rig) -> Origin {
    Origin::attach(&rig.hub, SATELLITE, "studio", rig.devices.roster()).await
}

#[tokio::test]
async fn an_answer_is_one_request_without_a_session() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    let reply = phone.answer(&answer).await;
    assert!(reply["now_ms"].as_u64().unwrap() > 0);
    let mut reply = reply;
    reply["now_ms"] = json!(0);
    assert_eq!(
        reply,
        json!({
            "v": 1, "request": request(1), "question": card.question,
            "result": "applied", "detail": null, "now_ms": 0,
        })
    );
    let committed = rig.origin.seen.lock().unwrap().committed.clone();
    assert_eq!(committed.len(), 1);
    assert_eq!(committed[0].answers, answer.answers);
    assert!(matches!(
        rig.record.lines()[1..],
        [Event::AnswerReceived { question, .. }] if question == card.question
    ));
}

/// The reply was lost and the phone sends the same press again, several times
/// at once and over other connections.
#[tokio::test]
async fn a_repeated_press_gets_the_first_result_and_acts_once() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    let replies = tokio::join!(
        phone.answer(&answer),
        phone.answer(&answer),
        phone.answer(&answer)
    );
    for reply in [replies.0, replies.1, replies.2, phone.answer(&answer).await] {
        assert_eq!(reply["result"], "applied");
    }
    assert_eq!(rig.origin.seen.lock().unwrap().committed.len(), 1);
}

#[tokio::test]
async fn the_second_device_learns_that_it_was_too_late() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let (phone, tablet) = (rig.phone(1).await, rig.phone(2).await);
    let card = rig.origin.ask(1, "git push").await;
    let first = phone.press(&card, "c1", Level::Unlocked, 1);
    let second = tablet.press(&card, "c2", Level::Locked, 2);
    let replies = tokio::join!(phone.answer(&first), tablet.answer(&second));
    let mut results = [&replies.0["result"], &replies.1["result"]].map(|r| r.as_str().unwrap());
    results.sort_unstable();
    assert_eq!(results, ["applied", "closed"]);
    assert_eq!(rig.origin.seen.lock().unwrap().committed.len(), 1);

    let ended = rig.origin.ask(2, "ls").await;
    rig.origin.close(&ended, Closed::AnsweredAtTerminal).await;
    let late = phone
        .answer(&phone.press(&ended, "c1", Level::Unlocked, 3))
        .await;
    assert_eq!(
        (&late["result"], &late["detail"]),
        (&json!("closed"), &json!("answered_at_terminal"))
    );
}

/// Whoever carries the envelope can neither change it nor use it elsewhere.
#[tokio::test]
async fn a_changed_or_borrowed_envelope_is_refused() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let (first, second) = (
        rig.origin.ask(1, "git push").await,
        rig.origin.ask(2, "rm -rf target").await,
    );
    let deny = phone.press(&first, "c2", Level::Locked, 1);
    let mut allow = deny.clone();
    allow.answers = vec![PartAnswer {
        choices: vec!["c1".to_owned()],
        text: None,
    }];
    let mut elsewhere = deny.clone();
    elsewhere.question = second.question;
    elsewhere.digest = second.digest;
    let mut stronger = deny.clone();
    stronger.level = Level::Unlocked;
    let mut again = deny.clone();
    again.request = request(9);
    let mut words = deny.clone();
    words.answers.clear();
    words.reply = Some("yes".to_owned());
    for forged in [allow, elsewhere, stronger, again, words] {
        assert_eq!(phone.answer(&forged).await["result"], "unauthorized");
    }
    assert_eq!(
        rig.record.lines().len(),
        1,
        "strangers cannot fill the record"
    );
    // Correctly signed, but for what an earlier card said.
    let mut stale = phone.press(&second, "c1", Level::Unlocked, 2);
    stale.digest = first.digest;
    assert_eq!(
        phone.answer(&phone.signed(stale)).await["result"],
        "changed"
    );
    assert!(rig.origin.seen.lock().unwrap().committed.is_empty());
    // Nothing of this has used the question up.
    assert_eq!(phone.answer(&deny).await["result"], "applied");
}

#[tokio::test]
async fn trust_is_what_the_key_proves() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let weak = phone.press(&card, "c1", Level::Locked, 1);
    assert_eq!(phone.answer(&weak).await["result"], "needs_more_trust");
    // The everyday key claims presence.
    let mut claimed = phone.press(&card, "c1", Level::Presence, 2);
    claimed.signature = yebisu_bell_core::trust::sign(&phone.everyday, &claimed.signed_bytes());
    assert_eq!(phone.answer(&claimed).await["result"], "unauthorized");
    let strong = phone.press(&card, "c1", Level::Presence, 3);
    assert_eq!(phone.answer(&strong).await["result"], "applied");
}

#[tokio::test]
async fn a_revoked_or_unknown_device_cannot_answer() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let stranger = Phone::new(5, rig.client.clone());
    let card = rig.origin.ask(1, "git push").await;
    let forged = stranger.press(&card, "c1", Level::Unlocked, 1);
    assert_eq!(stranger.answer(&forged).await["result"], "unauthorized");
    // Signed while the phone was still paired, sent after it was revoked.
    let answer = phone.press(&card, "c1", Level::Unlocked, 2);
    rig.server.revoke(&phone.device).await.unwrap();
    assert_eq!(phone.answer(&answer).await["result"], "unauthorized");
    assert!(rig.origin.seen.lock().unwrap().committed.is_empty());
    let received = |line: &Event| matches!(line, Event::AnswerReceived { .. });
    assert!(!rig.record.lines().iter().any(received));
}

#[tokio::test]
async fn an_answer_goes_to_the_host_it_names_or_nowhere() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let other = HostId::from_bytes([8; 32]);
    let satellite = Origin::attach(&rig.hub, other, "studio", rig.devices.roster()).await;
    let card = satellite.ask(3, "git push").await;
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    assert_eq!(phone.answer(&answer).await["result"], "applied");
    assert!(rig.origin.seen.lock().unwrap().committed.is_empty());

    // The link breaks: its question stays visible, and an answer is refused now.
    let waiting = satellite.ask(4, "ls").await;
    eventually("the question is shown", || {
        rig.hub.question(&waiting.question).is_ok()
    })
    .await;
    drop(satellite);
    eventually("the link is down", || {
        !rig.hub.state().borrow().hosts[1].reachable
    })
    .await;
    let seen = phone.state().await;
    assert_eq!(seen["cards"][0]["question"], json!(waiting.question));
    let refused = phone.press(&waiting, "c1", Level::Unlocked, 2);
    assert_eq!(phone.answer(&refused).await["result"], "host_unreachable");
    let unknown = http_support::origin::ask(HostId::from_bytes([9; 32]), 5, "ls");
    let nowhere = phone.press(&unknown, "c1", Level::Unlocked, 3);
    assert_eq!(phone.answer(&nowhere).await["result"], "host_unreachable");
    let lines = rig.record.lines();
    let refused = |line: &&Event| matches!(line, Event::AnswerDecided { outcome, .. } if *outcome == Outcome::HostUnreachable);
    assert_eq!(lines.iter().filter(refused).count(), 2);
    assert!(lines.contains(&Event::LinkUp { host: other }));
    assert!(lines.contains(&Event::LinkDown { host: other }));
}

#[tokio::test]
async fn envelopes_that_break_the_contract_decide_nothing() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let good = phone.press(&card, "c1", Level::Unlocked, 1);
    let mut version = good.clone();
    version.v = 2;
    let mut both = good.clone();
    both.reply = Some("yes".to_owned());
    let mut control = good.clone();
    control.answers.clear();
    control.reply = Some("yes\u{1b}[A".to_owned());
    let mut long = good.clone();
    long.answers.clear();
    long.reply = Some("y".repeat(2_001));
    let mut surface = good.clone();
    surface.surface = "Phone 1".to_owned();
    for broken in [version, both, control, long, surface] {
        let reply = phone.answer(&phone.signed(broken)).await;
        assert_eq!(reply["result"], "malformed");
    }
    let mut value = serde_json::to_value(&good).unwrap();
    value["question"] = json!("../../etc/passwd");
    let reply = rig.client.post("/v1/answer", &value).await;
    assert_eq!((reply.status, reply.error().as_str()), (400, "malformed"));
    assert_eq!(phone.answer(&good).await["result"], "applied");
}

/// Somebody without a key keeps sending. He is slowed down; the owner, even
/// from the same address, is not.
#[tokio::test]
async fn strangers_are_slowed_down_but_never_the_owner() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::with(state.path(), yebisu_bell::http::Limits::default()).await;
    rig.clock.stop();
    let phone = rig.phone(1).await;
    let stranger = Phone::new(5, rig.client.clone());
    let card = rig.origin.ask(1, "git push").await;
    let forged = serde_json::to_value(stranger.press(&card, "c1", Level::Unlocked, 1)).unwrap();
    let mut limited = 0;
    for _ in 0..40 {
        let reply = rig.client.post("/v1/answer", &forged).await;
        if reply.status == 429 {
            assert_eq!(reply.error(), "slow_down");
            limited += 1;
        } else {
            assert_eq!(reply.ok()["result"], "unauthorized");
        }
    }
    assert_eq!(limited, 10);
    let answer = phone.press(&card, "c1", Level::Unlocked, 2);
    assert_eq!(phone.answer(&answer).await["result"], "applied");
}

/// The phone sent everything and lost its network. The press still counts, and
/// asking again tells how it ended.
#[tokio::test]
async fn an_answer_goes_through_after_the_phone_hung_up() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    rig.origin.seen.lock().unwrap().hand_over = Duration::from_millis(200);
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    let body = serde_json::to_vec(&answer).unwrap();
    let mut connection = rig.client.connect().await.unwrap();
    let head = format!(
        "POST /v1/answer HTTP/1.1\r\nHost: hub\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    connection
        .write(&[head.as_bytes(), &body].concat())
        .await
        .unwrap();
    eventually("the hub has it", || {
        matches!(
            rig.record.lines().last(),
            Some(Event::AnswerReceived { .. })
        )
    })
    .await;
    drop(connection);
    let seen = rig.origin.seen.clone();
    eventually("the agent got it", || {
        seen.lock().unwrap().committed.len() == 1
    })
    .await;
    assert_eq!(phone.answer(&answer).await["result"], "applied");
    assert_eq!(seen.lock().unwrap().committed.len(), 1);
}

/// The hub writes the line of a press before it leaves for another host.
#[tokio::test]
async fn an_answer_that_cannot_be_recorded_is_not_passed_on() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let satellite = linked(&rig).await;
    let card = satellite.ask(1, "git push").await;
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    let body = serde_json::to_value(&answer).unwrap();
    rig.record.full.store(true, Ordering::SeqCst);
    let reply = rig.client.post("/v1/answer", &body).await;
    assert_eq!((reply.status, reply.error().as_str()), (503, "busy"));
    assert!(satellite.seen.lock().unwrap().committed.is_empty());
    rig.record.full.store(false, Ordering::SeqCst);
    assert_eq!(phone.answer(&answer).await["result"], "applied");
}

#[tokio::test]
async fn evidence_is_complete_and_only_for_open_questions() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let path = format!("/v1/questions/{}", card.question);
    assert_eq!(rig.client.send("GET", &path, None, b"").await.status, 401);
    let reply = rig.client.get(&path, &phone.token).await.ok();
    assert_eq!(reply["evidence"], http_support::origin::EVIDENCE);
    assert_eq!(reply["card"], serde_json::to_value(&card).unwrap());
    rig.origin.close(&card, Closed::Expired).await;
    let gone = QuestionId::from_bytes([1; 16]);
    eventually("it is closed", || rig.hub.question(&gone).is_err()).await;
    for path in [path.as_str(), "/v1/questions/nonsense"] {
        let reply = rig.client.get(path, &phone.token).await;
        assert_eq!((reply.status, reply.error().as_str()), (404, "not_found"));
    }
}

/// Somebody has a copy of an envelope and sends it again and again. It fills
/// the record of neither host. The satellite's own line tells when it had the
/// answer; the hub's tells when it left.
#[tokio::test]
async fn copies_for_a_linked_host_are_one_line_in_each_record() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let satellite = linked(&rig).await;
    let card = satellite.ask(1, "git push").await;
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    for _ in 0..50 {
        assert_eq!(phone.answer(&press).await["result"], "applied");
    }
    let received = |line: &&Event| matches!(line, Event::AnswerReceived { .. });
    for record in [&rig.record, &satellite.record] {
        assert_eq!(record.lines().iter().filter(received).count(), 1);
    }
    let told = |line: &&Event| {
        matches!(
            line,
            Event::AnswerDecided {
                outcome: Outcome::Applied,
                ..
            }
        )
    };
    assert_eq!(rig.record.lines().iter().filter(told).count(), 1);
}
