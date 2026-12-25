//! Looking into a terminal, and typing only while a person is there.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Origin, Phone, Reply, Rig, device::request, eventually, origin::agent};
use serde_json::{Value, json};
use std::time::Duration;
use yebisu_bell::origin::{Input, OriginEvent};
use yebisu_bell_core::{fleet::Agent, id::HostId};

const INPUT: &str = "/v1/agents/a1/input";

async fn type_into(rig: &Rig, phone: &Phone, body: Value) -> Reply {
    rig.client.post_as(INPUT, &phone.token, &body).await
}

#[tokio::test]
async fn a_screen_needs_a_session_and_typing_needs_presence() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let screen = rig
        .client
        .get("/v1/agents/a1/screen?since=2&wait=0", &phone.token)
        .await
        .ok();
    assert_eq!(
        (&screen["rev"], &screen["columns"]),
        (&json!(3), &json!(80))
    );
    let refused = rig
        .client
        .send("GET", "/v1/agents/a1/screen", None, b"")
        .await;
    assert_eq!(refused.status, 401);

    let refused = type_into(&rig, &phone, json!({ "keys": ["enter"] })).await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (403, "needs_presence")
    );
    // The everyday key works on a locked phone, so it proves no presence.
    let weak = phone.proof(&phone.everyday, &[b"elevate"]).await;
    let refused = rig.client.post_as("/v1/elevate", &phone.token, &weak).await;
    assert_eq!(refused.status, 401);
    let refused = type_into(&rig, &phone, json!({ "keys": ["enter"] })).await;
    assert_eq!(refused.status, 403);

    let elevated = phone.elevate().await.ok();
    let lasts = elevated["until_ms"].as_u64().unwrap() - elevated["now_ms"].as_u64().unwrap();
    assert!((299_000..=300_000).contains(&lasts), "{lasts}");
    type_into(&rig, &phone, json!({ "keys": ["ctrl+c", "enter"] }))
        .await
        .ok();
    type_into(&rig, &phone, json!({ "text": "はい、続けて\n" }))
        .await
        .ok();
    let typed = rig.origin.seen.lock().unwrap().typed.clone();
    assert_eq!(
        typed,
        [
            (
                "a1".to_owned(),
                Input::Keys(vec!["ctrl+c".to_owned(), "enter".to_owned()])
            ),
            ("a1".to_owned(), Input::Text("はい、続けて\n".to_owned())),
        ]
    );
    rig.clock.advance(Duration::from_secs(5 * 60));
    let refused = type_into(&rig, &phone, json!({ "keys": ["enter"] })).await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (403, "needs_presence")
    );
}

/// Presence belongs to the session that proved it, not to the device.
#[tokio::test]
async fn another_session_or_device_gains_nothing_from_an_elevation() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let mut phone = rig.signed_in(1).await;
    let other = rig.signed_in(2).await;
    let proof = phone.proof(&phone.presence, &[b"elevate"]).await;
    let refused = rig
        .client
        .post_as("/v1/elevate", &other.token, &proof)
        .await;
    assert_eq!(refused.status, 401);
    phone.elevate().await.ok();
    phone.sign_in().await;
    let refused = type_into(&rig, &phone, json!({ "keys": ["enter"] })).await;
    assert_eq!(refused.status, 403);
}

/// The reply was lost and the app sends the keys again: they are typed once.
#[tokio::test]
async fn a_repeated_request_types_nothing() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    phone.elevate().await.ok();
    let body = json!({ "keys": ["enter"], "request": request(1) });
    type_into(&rig, &phone, body.clone()).await.ok();
    let again = type_into(&rig, &phone, body).await;
    assert_eq!((again.status, again.error().as_str()), (409, "repeated"));
    assert_eq!(rig.origin.seen.lock().unwrap().typed.len(), 1);
}

#[tokio::test]
async fn control_characters_and_odd_bodies_are_not_typed() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    phone.elevate().await.ok();
    for body in [
        json!({ "text": "ls\u{1b}[201~rm -rf /\n" }),
        json!({ "text": "a\rb" }),
        json!({ "text": "" }),
        json!({ "text": "a".repeat(4_097) }),
        json!({ "text": "あ".repeat(1_366) }),
        json!({ "text": "a\u{202e}b" }),
        json!({ "keys": [] }),
        json!({ "keys": ["\u{3}"] }),
        json!({ "keys": ["a".repeat(33)] }),
        json!({ "keys": vec!["a"; 65] }),
        json!({ "keys": ["a"], "text": "a" }),
        json!({}),
    ] {
        let reply = type_into(&rig, &phone, body).await;
        assert_eq!((reply.status, reply.error().as_str()), (400, "malformed"));
    }
    assert!(rig.origin.seen.lock().unwrap().typed.is_empty());
}

/// Agent identifiers are unique on their host only. Keys must never go to the
/// other host's agent of the same name.
#[tokio::test]
async fn an_agent_name_on_two_hosts_must_say_which() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    phone.elevate().await.ok();
    let host = HostId::from_bytes([8; 32]);
    let other = Origin::attach(&rig.hub, host, "studio", rig.devices.roster()).await;
    eventually("both are there", || {
        rig.hub.state().borrow().hosts.len() == 2
    })
    .await;
    let refused = type_into(&rig, &phone, json!({ "keys": ["enter"] })).await;
    assert_eq!((refused.status, refused.error().as_str()), (409, "refused"));
    let path = format!("{INPUT}?host={host}");
    rig.client
        .post_as(&path, &phone.token, &json!({ "keys": ["enter"] }))
        .await
        .ok();
    assert!(rig.origin.seen.lock().unwrap().typed.is_empty());
    assert_eq!(other.seen.lock().unwrap().typed.len(), 1);
}

#[tokio::test]
async fn agents_without_a_terminal_or_a_host_cannot_be_opened() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let closed = Agent {
        terminal: false,
        ..agent("a2")
    };
    let agents = OriginEvent::Agents(vec![closed, agent("gone"), agent("日本/a?b")]);
    rig.origin.events.send(agents).await.unwrap();
    eventually("they are there", || {
        rig.hub.state().borrow().hosts[0].agents.len() == 3
    })
    .await;
    for (path, status, word) in [
        ("a2", 409, "unsupported"),
        ("gone", 404, "not_found"),
        ("a1", 404, "not_found"),
        ("%E6%97%A5%E6%9C%AC%2Fa%3Fb", 200, ""),
    ] {
        let path = format!("/v1/agents/{path}/screen");
        let reply = rig.client.get(&path, &phone.token).await;
        assert_eq!(reply.status, status, "{path}");
        if status != 200 {
            assert_eq!(reply.error(), word);
        }
    }
}
