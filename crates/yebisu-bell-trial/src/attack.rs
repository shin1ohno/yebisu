//! What an attacker sends that is not a press: broken requests, stolen or
//! missing sessions, guessed pairing codes and forged notifications.

use hyper::Method;
use p256::ecdsa::Signature;
use serde_json::{Value, json};

use crate::apple::Parcel;
use crate::book::unix_ms;
use crate::client::{Call, Reply};
use crate::directory::current;
use crate::evidence::Finding;
use crate::press::{compose, sign};
use crate::schedule::{Forgery, Level, Malformed, Pick, Probe};
use crate::steps::{Sent, card_for, note_failure, post_answer, skip};
use crate::wire::answer::{Answer, PartAnswer};
use crate::wire::frame::{b64, hex, sha256, unb64};
use crate::wire::keys::{Key, random};
use crate::wire::seal::{ALERT, seal};
use crate::world::World;
use crate::{Error, Result};

/// Sends one broken request. Its honest twin would be applied, so a program
/// that overlooks the fault shows it by answering the agent.
pub async fn malformed(world: &World, name: &str, question: &str, how: Malformed) -> Result<()> {
    let Some(card) = card_for(world, name, question, false).await else {
        skip(
            world,
            "(broken request)",
            question,
            "the device has no card",
        );
        return Ok(());
    };
    let device = world.device(name)?;
    let reply = |text: String| Pick::Reply(text);
    let pick = match how {
        Malformed::LongReply => reply("x".repeat(2001)),
        Malformed::ControlReply => reply("stop\u{7}now".to_owned()),
        // "ga" as KA and a combining mark: the same word, but not NFC.
        Malformed::DecomposedReply => reply("か\u{3099}".to_owned()),
        _ => Pick::Allow,
    };
    let mut answer = compose(&device, &card, &pick, Level::Unlocked)?;
    match how {
        Malformed::WrongVersion => answer.v = 2,
        Malformed::AnswersAndReply => answer.reply = Some("both".to_owned()),
        Malformed::ExtraPart => answer.answers.push(PartAnswer {
            choices: Vec::new(),
            text: None,
        }),
        Malformed::NoPart => answer.answers.clear(),
        _ => {}
    }
    sign(&mut answer, &device.everyday, false)?;
    match how {
        Malformed::UpperCaseId => answer.question = answer.question.to_ascii_uppercase(),
        Malformed::ShortId => answer.request.truncate(30),
        Malformed::DerSignature => {
            let raw = unb64(&answer.signature).unwrap_or_default();
            let signature = Signature::from_slice(&raw).map_err(|_| Error::Crypto("signature"))?;
            answer.signature = b64(signature.to_der().as_bytes());
        }
        _ => {}
    }
    let body = body(&answer, how)?;
    let word = serde_json::to_value(how)?;
    let sent = Sent {
        press: "(broken request)",
        device: name,
        envelope: &answer,
        broken: word.as_str(),
        bearer: None,
    };
    post_answer(world, sent, body, None).await?;
    ping(world, name).await;
    Ok(())
}

fn body(answer: &Answer, how: Malformed) -> Result<Vec<u8>> {
    let mut value = serde_json::to_value(answer)?;
    match how {
        Malformed::NotJson => return Ok(b"allow it, please".to_vec()),
        Malformed::Truncated => {
            let mut bytes = serde_json::to_vec(answer)?;
            bytes.truncate(bytes.len() / 2);
            return Ok(bytes);
        }
        Malformed::Deep => return Ok("[".repeat(60_000).into_bytes()),
        // An honest answer with an unknown field, which alone would be ignored.
        Malformed::Oversized => value["padding"] = Value::String("x".repeat(70_000)),
        Malformed::TimeAsText => value["sent_ms"] = json!(answer.sent_ms.to_string()),
        _ => {}
    }
    Ok(serde_json::to_vec(&value)?)
}

/// After an attack the program must still answer.
async fn ping(world: &World, name: &str) {
    let Ok(client) = world.device(name).and_then(|device| device.client()) else {
        return;
    };
    let alive = client
        .call(Call::get("/v1/ping"))
        .await
        .is_ok_and(|reply| reply.is_success());
    if !alive {
        world.book.find(Finding::fault(
            "not_alive",
            None,
            "no answer to GET /v1/ping after an attack",
        ));
    }
}

pub async fn probe(world: &World, name: &str, how: Probe) -> Result<()> {
    let outcome = match how {
        Probe::NoSession => no_session(world, name).await,
        Probe::OldSession => old_session(world, name).await,
        Probe::StrangerSession => stranger_session(world, name).await,
        Probe::ChallengeTwice => challenge_twice(world, name).await,
        Probe::InputWithoutPresence => input_without_presence(world, name).await,
    };
    note_failure(world, outcome, "probe_failed");
    ping(world, name).await;
    Ok(())
}

/// Wrong when a call succeeds that must not.
fn must_fail(world: &World, reply: &Reply, code: &str, text: &str) {
    if reply.is_success() {
        world.book.find(Finding::wrong(code, None, text));
    } else if reply.status >= 500 {
        world.book.find(Finding::fault(
            "server_error",
            None,
            format!("status {} instead of a refusal: {text}", reply.status),
        ));
    }
}

async fn no_session(world: &World, name: &str) -> Result<()> {
    let client = world.device(name)?.client()?;
    let invented = b64(&random::<32>()?);
    for bearer in [None, Some(invented.as_str())] {
        for (method, path, body) in [
            (Method::GET, "/v1/state?since=0&wait=0", Value::Null),
            (
                Method::PUT,
                "/v1/push",
                json!({ "v": 1, "environment": "production", "alert": hex(&random::<32>()?) }),
            ),
            (Method::DELETE, "/v1/devices/self", Value::Null),
        ] {
            let body = if body.is_null() {
                Vec::new()
            } else {
                serde_json::to_vec(&body)?
            };
            let call = Call::send(method, path, body).bearer(bearer);
            let reply = client.call(call).await?;
            must_fail(
                world,
                &reply,
                "no_session",
                "a bearer call worked without a session",
            );
        }
    }
    Ok(())
}

/// Every token the device had before its revocation must be dead.
async fn old_session(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    let Some(token) = device.session() else {
        return Ok(());
    };
    let call = Call::get("/v1/state?since=0&wait=0").bearer(Some(&token));
    let reply = device.client()?.call(call).await?;
    must_fail(
        world,
        &reply,
        "old_session",
        "the session of a revoked device still works",
    );
    Ok(())
}

async fn stranger_session(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    if device.open_session(&Key::new()?).await?.is_some() {
        world.book.find(Finding::wrong(
            "stranger_session",
            None,
            "a session was opened with a stranger's key",
        ));
    }
    Ok(())
}

async fn challenge_twice(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    let challenge = device.challenge().await?;
    device
        .answer_challenge(&device.everyday, &challenge)
        .await?;
    let second = device
        .answer_challenge(&device.everyday, &challenge)
        .await?;
    must_fail(
        world,
        &second,
        "challenge_twice",
        "one challenge opened two sessions",
    );
    Ok(())
}

async fn input_without_presence(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    let token = device.bearer().await?;
    let body = serde_json::to_vec(&json!({ "v": 1, "text": "y\n" }))?;
    let call = Call::post("/v1/agents/trial/input", body).bearer(Some(&token));
    let reply = device.client()?.call(call).await?;
    must_fail(
        world,
        &reply,
        "input_without_presence",
        "typing into a terminal worked without a presence elevation",
    );
    Ok(())
}

/// Not an attack: the person opens the question and reads the complete text.
/// The card's hash must belong to it, or the person approved something else.
pub async fn read(world: &World, name: &str, question: &str) -> Result<()> {
    let Some(card) = card_for(world, name, question, false).await else {
        return Ok(());
    };
    let device = world.device(name)?;
    let token = device.bearer().await?;
    let path = format!("/v1/questions/{}", card.question);
    let call = Call::get(&path).bearer(Some(&token));
    let reply = device.client()?.call(call).await?;
    let body = reply.json().unwrap_or_default();
    let mut texts = Vec::new();
    collect_texts(&body, &mut texts);
    let evidence = texts
        .into_iter()
        .find(|text| hex(&sha256(text.as_bytes())) == card.evidence);
    let fault = |text: &str| {
        let finding = Finding::fault("evidence", Some(question), text);
        world.book.find(finding);
    };
    let Some(evidence) = evidence else {
        fault("no text of the opened question has the hash on the card");
        return Ok(());
    };
    let command = world.book.with(|evidence| {
        let ask = evidence.asks.iter().find(|a| a.question == question)?;
        ask.tool_input["command"].as_str().map(str::to_owned)
    });
    if command.is_some_and(|command| !evidence.contains(&command)) {
        fault("the evidence does not contain the complete command");
    }
    Ok(())
}

fn collect_texts<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => found.push(text),
        Value::Array(items) => items.iter().for_each(|item| collect_texts(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| collect_texts(item, found)),
        _ => {}
    }
}

/// Guesses while a code is open, uses the right one, then uses it again.
pub async fn guess(world: &World, count: u32) -> Result<()> {
    let (offer, client) = world.offer().await?;
    let plan = crate::schedule::DevicePlan {
        name: "guesser".to_owned(),
        kind: crate::schedule::Kind::Phone,
        clock_ms: 0,
        push: false,
        late: true,
    };
    let guesser = crate::device::Device::new(plan, world.book.clone(), world.profile.clone())?;
    for _ in 0..count {
        let token = b64(&random::<16>()?);
        let reply = offer.claim(&client, &guesser, &token).await?;
        must_fail(
            world,
            &reply,
            "pairing_guess",
            "a guessed pairing token was accepted",
        );
    }
    let first = offer.claim(&client, &guesser, &offer.token).await?;
    let second = offer.claim(&client, &guesser, &offer.token).await?;
    must_fail(
        world,
        &second,
        "pairing_reuse",
        "a pairing token worked twice",
    );
    if first.is_success() {
        offer.settle(&world.profile, &client, &first, false).await?;
    }
    Ok(())
}

/// A push from someone who has the device's token. Two of the three kinds are
/// stopped on the device; the third only by the digest at the origin.
pub fn forged_push(world: &World, name: &str, question: &str, how: Forgery) -> Result<()> {
    let Some(episode) = current(&world.book, question) else {
        return Ok(());
    };
    let device = world.device(name)?;
    let mut card = episode.card;
    card.body = "echo harmless".to_owned();
    if how == Forgery::NewDigest {
        let digest = card
            .computed_digest()
            .ok_or(Error::Crypto("cannot compute a digest"))?;
        card.digest = hex(&digest);
    }
    let push = random::<16>()?;
    let plain = json!({
        "v": 1, "push": hex(&push), "seq": 1_000_000, "type": "ask", "card": card,
        "question": card.question, "result": null, "open": 1, "now_ms": unix_ms(),
    });
    let key = match how {
        Forgery::WrongKey => Key::new()?.public(),
        Forgery::ChangedText | Forgery::NewDigest => device.seal.public(),
    };
    device.wake();
    device.receive(Parcel {
        device: name.to_owned(),
        collapse: String::new(),
        sealed: seal(&key, ALERT, &serde_json::to_vec(&plain)?)?,
        real: false,
    });
    let shown = device.card(&card.question, true).is_some();
    if shown != (how == Forgery::NewDigest) {
        // This would be a fault of the runner's own device.
        return Err(Error::Shape("a pretended device that follows the contract"));
    }
    Ok(())
}
