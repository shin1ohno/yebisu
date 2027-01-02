//! What a stranger or a satellite that was taken over can do to the hub and to
//! the other hosts. The hub and one satellite are the real program; the
//! attacker is written by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use http_support::device::{key, public};
use link_support::{
    Asking, Fleet, link_new,
    raw::{Raw, knock, open},
};
use p256::ecdsa::SigningKey;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use yebisu_bell_core::{
    card::Card,
    framed::{Framed, sha256},
    id::{HostId, QuestionId},
    trust::sign,
};

fn host_of(key: &SigningKey) -> HostId {
    HostId::from_bytes(sha256(&public(key).point()))
}

/// The proof of the host with this key, over the nonce of `hello`.
fn proof(key: &SigningKey, hello: &Value) -> Value {
    let nonce = hello["nonce"].as_str().unwrap();
    let nonce = URL_SAFE_NO_PAD.decode(nonce).unwrap();
    let hub: HostId = serde_json::from_value(hello["hub"].clone()).unwrap();
    let host = host_of(key);
    let signed = Framed::new("yebisu-bell-link-v1")
        .bytes(hub.as_bytes())
        .bytes(host.as_bytes())
        .bytes(&nonce)
        .finish();
    json!({
        "v": 1,
        "host": host,
        "identity": public(key),
        "signature": sign(key, &signed),
        "name": "forged",
    })
}

struct Attacker {
    fleet: Fleet,
    fingerprint: [u8; 32],
    /// The code of `link new`, not used yet.
    token: [u8; 32],
    _linking: program_support::Running,
}

type Refused = Result<(), String>;

impl Attacker {
    async fn new() -> Self {
        let fleet = Fleet::new(&["mini"]).await;
        let (linking, code) = link_new(&fleet.hub);
        let (token, fingerprint) = open(&code);
        Self {
            fleet,
            fingerprint,
            token,
            _linking: linking,
        }
    }

    async fn knock(&self) -> (Raw<impl AsyncRead + AsyncWrite + Unpin>, Value) {
        knock(self.fleet.address, self.fingerprint).await
    }

    async fn tries(&self, forge: impl Fn(&Value) -> Value) -> Refused {
        let (mut raw, hello) = self.knock().await;
        raw.say(&forge(&hello)).await.unwrap();
        let verdict = raw.hear().await.unwrap()["say"].clone();
        if verdict.get("welcome").is_some() {
            return Ok(());
        }
        assert!(raw.hung_up().await);
        Err(verdict["refused"].as_str().unwrap().to_owned())
    }

    /// Comes in as a linked host with this key.
    async fn link(&self, key: &SigningKey) -> Raw<impl AsyncRead + AsyncWrite + Unpin> {
        let (mut raw, hello) = self.knock().await;
        raw.say(&proof(key, &hello)).await.unwrap();
        let welcome = raw.hear().await.unwrap();
        assert!(welcome["say"].get("welcome").is_some(), "{welcome}");
        raw
    }
}

fn snapshot(cards: &Value) -> Value {
    json!({ "event": { "n": 1, "event": { "snapshot": {
        "name": "forged", "epoch": "11".repeat(16), "cards": cards, "agents": [],
    } } } })
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_comes_in_as_somebody_else() {
    let attacker = Attacker::new().await;
    let (mine, others) = (key(9, 9), attacker.fleet.satellites[0].id());
    let refused = |word: &str| Err(word.to_owned());
    // The name of a linked host, with a key and a signature of one's own.
    let named = |hello: &Value| {
        let mut proof = proof(&mine, hello);
        proof["host"] = json!(others);
        proof
    };
    assert_eq!(attacker.tries(named).await, refused("bad_proof"));
    // A signature for another connection, which the hub's nonce prevents.
    let (_raw, earlier) = attacker.knock().await;
    let replayed = |_: &Value| proof(&mine, &earlier);
    assert_eq!(attacker.tries(replayed).await, refused("bad_proof"));
    // Honest, but unknown; with a token that is none; with another version.
    assert_eq!(
        attacker.tries(|hello| proof(&mine, hello)).await,
        refused("not_linked")
    );
    let guessing = |hello: &Value| {
        let mut proof = proof(&mine, hello);
        proof["join"] = json!(URL_SAFE_NO_PAD.encode([0; 32]));
        proof
    };
    assert_eq!(attacker.tries(guessing).await, refused("no_such_code"));
    let newer = |hello: &Value| {
        let mut proof = proof(&mine, hello);
        proof["v"] = json!(2);
        proof
    };
    assert_eq!(attacker.tries(newer).await, refused("other_version"));

    // What no greeting is, or a long one, costs the hub nothing.
    for odd in [
        json!({}),
        json!({ "v": 1, "name": "x".repeat(8_000) }),
        json!("hello"),
    ] {
        let (mut raw, _) = attacker.knock().await;
        raw.say(&odd).await.unwrap();
        assert!(raw.hung_up().await);
    }
    // The wrong guesses have not used the code up, and it works once.
    let join = |hello: &Value| {
        let mut proof = proof(&mine, hello);
        proof["join"] = json!(URL_SAFE_NO_PAD.encode(attacker.token));
        proof
    };
    assert_eq!(attacker.tries(join).await, Ok(()));
    assert_eq!(attacker.tries(join).await, refused("no_such_code"));
    // All the while the real satellite stayed linked.
    let up = |event: &String| event == "link_down";
    assert!(!attacker.fleet.hub.host.events().iter().any(up));
}

/// A linked host speaks for itself only, and by the rules.
#[tokio::test(flavor = "multi_thread")]
async fn a_linked_host_cannot_speak_for_another() {
    let attacker = Attacker::new().await;
    let mine = key(9, 9);
    let join = |hello: &Value| {
        let mut proof = proof(&mine, hello);
        proof["join"] = json!(URL_SAFE_NO_PAD.encode(attacker.token));
        proof
    };
    assert_eq!(attacker.tries(join).await, Ok(()));
    let fleet = &attacker.fleet;
    let mut asking = Asking::new(&fleet.satellites[0].host.state(), "echo one");
    let card = fleet.card("echo one").await;

    // The card of another host; the same question under its own name.
    let mut stolen = card.clone();
    stolen.host = host_of(&mine);
    stolen.digest = stolen.compute_digest();
    for cards in [json!([card]), json!([stolen])] {
        let mut raw = attacker.link(&mine).await;
        raw.say(&snapshot(&cards)).await.unwrap();
        assert!(raw.hung_up().await);
    }
    // An event before the snapshot, a hole in the numbers, a wrong reply.
    let closed = |n: u64| {
        json!({ "event": { "n": n, "event": { "closed": {
            "question": card.question, "reason": "answered", "by": null,
        } } } })
    };
    for messages in [
        vec![closed(1)],
        vec![snapshot(&json!([])), closed(3)],
        vec![snapshot(&json!([])), json!({ "lines": [] })],
        vec![snapshot(&json!([])), json!({ "event": 1 })],
    ] {
        let mut raw = attacker.link(&mine).await;
        for message in &messages {
            raw.say(message).await.unwrap();
        }
        assert!(raw.hung_up().await, "{messages:?}");
    }
    // By the rules, about a question that is not its own: nothing happens.
    let mut raw = attacker.link(&mine).await;
    raw.say(&snapshot(&json!([]))).await.unwrap();
    raw.say(&closed(2)).await.unwrap();
    let line =
        |seq: u64, event: Value| json!({ "seq": seq, "at_ms": 1_000, "ago_ms": 0, "event": event });
    let forged = QuestionId::from_bytes([4; 16]);
    let wait = |host: HostId, question: QuestionId| {
        json!({ "event": "wait", "question": question, "host": host, "agent": "claude",
                "source": "claude_hook", "kind": "approval", "answerable": true,
                "seen_ms": 900, "expires_ms": 61_000 })
    };
    let ended = json!({ "event": "resolved", "question": card.question, "by": "device", "reason": "answered" });
    let lines = json!({ "lines": [
        line(1, ended),
        line(2, wait(card.host, forged)),
        line(3, wait(host_of(&mine), card.question)),
        line(4, json!({ "event": "stop" })),
    ] });
    raw.say(&lines).await.unwrap();
    let took = |message: &Value| message["say"]["took"].as_u64();
    assert_eq!(raw.hear_of(took).await.unwrap(), 4);
    assert!(fleet.hub.lines("wait", forged).is_empty());
    assert!(fleet.hub.lines("resolved", card.question).is_empty());
    let waits = fleet.hub.lines("wait", card.question);
    assert_eq!((waits.len(), &waits[0]["host"]), (1, &json!(card.host)));
    // Its own line is written on the hub's clock, and only once.
    let own = json!({ "lines": [line(5, wait(host_of(&mine), forged))] });
    for _ in 0..2 {
        raw.say(&own).await.unwrap();
        raw.hear_of(took).await.unwrap();
    }
    let waits = fleet.hub.lines("wait", forged);
    assert_eq!(waits.len(), 1);
    let ms = |name: &str| waits[0][name].as_u64().unwrap();
    assert!(
        ms("at_ms").abs_diff(ms("seen_ms") + 100) < 50,
        "{}",
        waits[0]
    );
    assert_eq!(ms("expires_ms") - ms("seen_ms"), 60_100);

    assert!(asking.waits());
    assert_eq!(fleet.card("echo one").await, card, "it is still there");
}

impl Attacker {
    /// Joins with a key of its own and connects.
    async fn joined(&self, key: &SigningKey) -> Raw<impl AsyncRead + AsyncWrite + Unpin> {
        let join = |hello: &Value| {
            let mut proof = proof(key, hello);
            proof["join"] = json!(URL_SAFE_NO_PAD.encode(self.token));
            proof
        };
        assert_eq!(self.tries(join).await, Ok(()));
        self.link(key).await
    }
}

/// A card of the host with this key, made from a real one.
fn made_up(card: &Card, key: &SigningKey, number: u8, host_name: &str) -> Card {
    let mut card = card.clone();
    card.question = QuestionId::from_bytes([number; 16]);
    card.host = host_of(key);
    card.host_name = host_name.to_owned();
    card.digest = card.compute_digest();
    card
}

/// Every open app asks again and again which devices a host does not accept yet.
/// The hub answers from what it knows: no host hears of it.
#[tokio::test(flavor = "multi_thread")]
async fn asking_who_waits_goes_over_no_link() {
    let attacker = Attacker::new().await;
    let mine = key(9, 9);
    let join = |hello: &Value| {
        let mut proof = proof(&mine, hello);
        proof["join"] = json!(URL_SAFE_NO_PAD.encode(attacker.token));
        proof
    };
    assert_eq!(attacker.tries(join).await, Ok(()));
    let mut raw = attacker.link(&mine).await;
    raw.say(&snapshot(&json!([]))).await.unwrap();
    let tablet = link_support::paired(&attacker.fleet.hub, 2).await;
    let refuses = json!({ "refuses": [tablet.device] });
    raw.say(&refuses).await.unwrap();
    let phone = &attacker.fleet.phone;
    let waiting = || async {
        let reply = phone.client.get("/v1/endorsements", &phone.token).await;
        reply.ok()["devices"].as_array().unwrap().clone()
    };
    let began = Instant::now();
    while waiting().await.is_empty() {
        assert!(began.elapsed() < Duration::from_secs(5));
    }
    let quiet = Duration::from_millis(700);
    while tokio::time::timeout(quiet, raw.hear()).await.is_ok() {}
    raw.say(&json!("alive")).await.unwrap();
    for _ in 0..200 {
        assert_eq!(waiting().await[0]["device"], json!(tablet.device));
    }
    while let Ok(heard) = tokio::time::timeout(quiet, raw.hear()).await {
        assert_eq!(heard.unwrap()["say"], "alive");
    }
}

/// The owner knows whose question it is by the host's name.
#[tokio::test(flavor = "multi_thread")]
async fn a_linked_host_cannot_take_the_name_of_another() {
    let attacker = Attacker::new().await;
    let mine = key(9, 9);
    for name in ["hub", "Mini", "MINI ", ""] {
        let join = |hello: &Value| {
            let mut proof = proof(&mine, hello);
            proof["join"] = json!(URL_SAFE_NO_PAD.encode(attacker.token));
            proof["name"] = json!(name);
            proof
        };
        let refused = Err("name_taken".to_owned());
        assert_eq!(attacker.tries(join).await, refused, "{name:?}");
    }
    let mut raw = attacker.joined(&mine).await;
    let fleet = &attacker.fleet;
    let _asking = Asking::new(&fleet.hub.host.state(), "echo real");
    let real = fleet.card("echo real").await;
    let cards = [
        made_up(&real, &mine, 5, "hub"),
        made_up(&real, &mine, 6, "forged"),
    ];
    let mut say = snapshot(&json!(cards));
    say["event"]["event"]["snapshot"]["name"] = json!("hub");
    raw.say(&say).await.unwrap();
    let state = fleet
        .until("the host with the made-up question", |state| {
            state["cards"].as_array().unwrap().len() == 2
        })
        .await;
    let hosts = state["hosts"].as_array().unwrap().iter();
    let names: Vec<&str> = hosts.map(|host| host["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["hub", "mini", "forged"]);
    let shown = state["cards"].as_array().unwrap().iter();
    let mut shown: Vec<&str> = shown
        .map(|card| card["host_name"].as_str().unwrap())
        .collect();
    shown.sort_unstable();
    assert_eq!(shown, ["forged", "hub"]);
    // Nor can it take one when it comes back.
    drop(raw);
    let (mut raw, hello) = attacker.knock().await;
    let mut again = proof(&mine, &hello);
    again["name"] = json!("mini");
    raw.say(&again).await.unwrap();
    raw.hear().await.unwrap();
    raw.say(&say).await.unwrap();
    let links = fleet.hub.host.json("links").0;
    let links = links.as_array().unwrap().iter();
    let mut names: Vec<&str> = links.map(|link| link["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["forged", "mini"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_host_cannot_hide_the_questions_of_others() {
    let attacker = Attacker::new().await;
    let mine = key(9, 9);
    let mut raw = attacker.joined(&mine).await;
    let fleet = &attacker.fleet;
    let _there = Asking::new(&fleet.satellites[0].host.state(), "echo there");
    let _here = Asking::new(&fleet.hub.host.state(), "echo here");
    let honest = [
        fleet.card("echo there").await,
        fleet.card("echo here").await,
    ];
    let cards = (0..200_u8).map(|number| {
        let mut card = made_up(&honest[0], &mine, number, "forged");
        card.body = "x".repeat(900);
        // As if asked long before all others, or after them.
        card.asked_ms = if number < 100 { 1 } else { 4_000_000_000_000 };
        card.expires_ms = 4_000_000_000_001;
        card.digest = card.compute_digest();
        card
    });
    let cards: Vec<Card> = cards.collect();
    raw.say(&snapshot(&json!(cards))).await.unwrap();
    let state = fleet.until("the crowd", |state| state["cut"] == true).await;
    let shown = state["cards"].as_array().unwrap();
    assert!(shown.len() > 20);
    for card in &honest {
        let question = json!(card.question);
        assert!(shown.iter().any(|shown| shown["question"] == question));
    }
}

/// Every line costs the hub's disk, and with a full one nobody can ask.
#[tokio::test(flavor = "multi_thread")]
async fn a_linked_host_cannot_fill_the_disk() {
    let attacker = Attacker::new().await;
    let mine = key(9, 9);
    let mut raw = attacker.joined(&mine).await;
    raw.say(&snapshot(&json!([]))).await.unwrap();
    let mut seq = 0_u64;
    let lines = |seq: &mut u64| {
        let lines: Vec<Value> = (0..64)
            .map(|_| {
                *seq += 1;
                let mut id = [7_u8; 16];
                id[..8].copy_from_slice(&seq.to_be_bytes());
                let word = "w".repeat(64);
                json!({ "seq": seq, "at_ms": 1_000, "ago_ms": 0, "event": {
                    "event": "wait", "question": QuestionId::from_bytes(id), "host": host_of(&mine),
                    "agent": word, "source": word, "kind": word, "answerable": true,
                    "seen_ms": 900, "expires_ms": 61_000,
                } })
            })
            .collect();
        json!({ "lines": lines })
    };
    loop {
        let _ = raw.say(&lines(&mut seq)).await;
        let took = |message: &Value| message["say"]["took"].as_u64().filter(|took| *took >= seq);
        if raw.hear_of(took).await.is_err() {
            break;
        }
        assert!(seq < 10_000, "there is no end to it");
    }
    let hub = &attacker.fleet.hub.host;
    let record = hub.state().join("record");
    let files = std::fs::read_dir(record).unwrap();
    let size: u64 = files
        .map(|file| file.unwrap().metadata().unwrap().len())
        .sum();
    assert!(size < 4_000_000, "{size} bytes");
    // It stays out for a while, and the owner can see why.
    let (mut again, hello) = attacker.knock().await;
    again.say(&proof(&mine, &hello)).await.unwrap();
    while again.hear().await.is_ok() {}
    let links = hub.json("links").0;
    let mut links = links.as_array().unwrap().iter();
    let forged = links.find(|link| link["name"] == "forged").unwrap();
    assert_eq!(
        (&forged["out"], &forged["connected"]),
        (&json!(true), &json!(false))
    );
    let shown = hub.run("links");
    assert!(String::from_utf8_lossy(&shown.stdout).contains("KEPT OUT"));
    // The others go on as before.
    let _asking = Asking::new(&attacker.fleet.satellites[0].host.state(), "echo there");
    attacker.fleet.card("echo there").await;
}
