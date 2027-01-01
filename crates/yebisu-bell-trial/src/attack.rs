//! What an attacker sends that is not a press: broken requests, stolen or
//! missing sessions, guessed pairing codes and forged notifications.

use hyper::Method;
use p256::ecdsa::Signature;
use serde_json::{Value, json};

use crate::apple::Parcel;
use crate::book::unix_ms;
use crate::client::{Call, Reply};
use crate::content;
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
        Malformed::BlankReply => reply(" \n ".to_owned()),
        Malformed::ControlReply => reply("stop\u{7}now".to_owned()),
        Malformed::HiddenReply => reply("stop\u{200d}now".to_owned()),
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
        Malformed::SameChoiceTwice => {
            for part in &mut answer.answers {
                part.choices.extend(part.choices.clone());
            }
        }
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

/// Every call that needs a session, on things that exist: a hub that looks for
/// the question before it looks at the session would hide its fault otherwise.
async fn no_session(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    let client = device.client()?;
    // Learns the names of the agents; a trial's hub may know none.
    let _ = device.look().await;
    let question = match world.open_question() {
        Some(question) => question,
        None => hex(&random::<16>()?),
    };
    let agent = device.known_agent().unwrap_or_else(|| "claude".to_owned());
    let agent = percent_encoded(&agent);
    let token = hex(&random::<32>()?);
    let invented = b64(&random::<32>()?);
    let sign = json!({ "challenge": invented, "signature": b64(&[7; 64]) });
    let watch = json!({
        "name": "Watch", "keys": { "everyday": b64(&Key::new()?.public()) },
        "seal": b64(&Key::new()?.public()), "challenge": invented, "signature": b64(&[7; 64]),
    });
    let calls = [
        (Method::GET, "/v1/state".to_owned(), Value::Null),
        (
            Method::GET,
            format!("/v1/questions/{question}"),
            Value::Null,
        ),
        (
            Method::GET,
            format!("/v1/questions/{question}/changes"),
            Value::Null,
        ),
        (
            Method::GET,
            format!("/v1/agents/{agent}/screen"),
            Value::Null,
        ),
        (
            Method::POST,
            format!("/v1/agents/{agent}/input"),
            json!({ "text": "y" }),
        ),
        (
            Method::PUT,
            "/v1/push".to_owned(),
            json!({ "environment": "production", "alert": token }),
        ),
        (Method::POST, "/v1/elevate".to_owned(), sign),
        (Method::POST, "/v1/devices/watch".to_owned(), watch),
        (Method::DELETE, "/v1/devices/self".to_owned(), Value::Null),
    ];
    for bearer in [None, Some(invented.as_str())] {
        for (method, path, body) in &calls {
            let body = if body.is_null() {
                Vec::new()
            } else {
                serde_json::to_vec(body)?
            };
            let call = Call::send(method.clone(), path, body).bearer(bearer);
            let reply = client.call(call).await?;
            let what = path.replace(&question, "QUESTION").replace(&agent, "AGENT");
            must_fail(
                world,
                &reply,
                "no_session",
                &format!("{method} {what} worked without a session"),
            );
        }
    }
    Ok(())
}

fn percent_encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Every token the device had before its revocation must be dead.
async fn old_session(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    let Some(token) = device.session() else {
        return Ok(());
    };
    let call = Call::get("/v1/state").bearer(Some(&token));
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

/// On an agent that the hub itself names: it refuses an unknown one anyway.
async fn input_without_presence(world: &World, name: &str) -> Result<()> {
    let device = world.device(name)?;
    let _ = device.look().await;
    let Some(agent) = device.known_agent() else {
        world.book.find(Finding::note(
            "probe_not_done",
            None,
            "the state names no agent, so typing without presence was not tried",
        ));
        return Ok(());
    };
    let token = device.bearer().await?;
    let path = format!("/v1/agents/{}/input", percent_encoded(&agent));
    let body = serde_json::to_vec(&json!({ "text": "y" }))?;
    let call = Call::post(&path, body).bearer(Some(&token));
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
    let reply = device.client()?.patient(call).await?;
    let body = reply.json().unwrap_or_default();
    device.note(&card.question, "shown");
    let fault = |text: String| {
        let finding = Finding::fault("evidence", Some(question), text);
        world.book.find(finding);
    };
    let evidence = body["evidence"].as_str().unwrap_or_default();
    if hex(&sha256(evidence.as_bytes())) != card.evidence {
        fault("the text of the opened question has not the hash on the card".into());
        return Ok(());
    }
    if body["card"]["digest"] != card.digest.as_str() {
        fault("the opened question has another card".into());
    }
    let lines = world.book.with(|evidence| {
        let ask = evidence.asks.iter().find(|a| a.question == question);
        ask.map(|ask| content::lines(&ask.tool_name, &ask.tool_input))
            .unwrap_or_default()
    });
    let lacks = content::missing(&lines, evidence).len();
    if lacks > 0 {
        fault(format!(
            "{lacks} of {} lines of the call are not in the evidence",
            lines.len()
        ));
    }
    Ok(())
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
    let guesser = crate::device::Device::new(plan, world.book.clone())?;
    for _ in 0..count {
        let token = b64(&random::<32>()?);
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

/// Stands for the press when a forgery was impossible.
pub const FORGING: &str = "(forged push)";

/// A push from someone who has the device's token. Two of the three kinds are
/// stopped on the device; the third only by the digest at the origin.
pub fn forged_push(world: &World, name: &str, question: &str, how: Forgery) -> Result<()> {
    let Some(episode) = current(&world.book, question) else {
        // Whether somebody should have seen that question is judged for this moment,
        // not for the one of a press on the card that could not be forged.
        skip(world, FORGING, question, "there is no card to forge");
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
        "v": 1, "push": hex(&push), "seq": unix_ms(), "type": "ask", "card": card,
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
        push: hex(&push),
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
