//! What happens around the questions: people at the terminal, time, restarts
//! and lost devices.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::agent::Trap;
use crate::client::{Call, Client};
use crate::device::Device;
use crate::directory::current;
use crate::evidence::{Finding, Micros, Span};
use crate::oracle::EXPIRY_SLACK;
use crate::profile::fill_text;
use crate::schedule::{Cut, Stop, Terminal};
use crate::world::{World, locked};
use crate::{Error, Result, turns};

pub async fn terminal(
    world: &Arc<World>,
    question: &str,
    how: Terminal,
    settle: bool,
) -> Result<()> {
    let agent = locked(&world.agents, |agents| agents.get(question).cloned());
    let Some(agent) = agent else {
        return turns::act(world, question, how, settle).await;
    };
    if how == Terminal::NewPrompt {
        // It decides nothing, so it is no act in the sense below.
        return agent.place.new_prompt(&world.book).await;
    }
    if how == Terminal::Refuse {
        // Esc ends the whole turn, and with it all that the session waits for.
        let others: Vec<String> = locked(&world.agents, |agents| {
            let same = agents.iter().filter(|(name, other)| {
                *name != question && Arc::ptr_eq(&other.place, &agent.place) && !other.has_ended()
            });
            same.map(|(name, _)| name.clone()).collect()
        });
        for other in others {
            act(world, &other, Terminal::Kill, false).await?;
        }
    }
    act(world, question, how, settle).await
}

async fn act(world: &Arc<World>, question: &str, how: Terminal, settle: bool) -> Result<()> {
    let agent = locked(&world.agents, |agents| agents.get(question).cloned());
    let Some(agent) = agent else {
        return Ok(());
    };
    let index = agent.index();
    // The first act at the terminal is the one that counts.
    if world.book.with(|e| e.asks[index].terminal.is_some()) {
        return Ok(());
    }
    let from = world.book.now();
    let set = |to: Option<Micros>| {
        let act = to.map(|to| (how, Span { from, to }));
        world.book.with(|e| e.asks[index].terminal = act);
    };
    // Open end while it happens.
    set(Some(u64::MAX));
    if !agent.at_terminal(how).await? {
        set(None);
        return Ok(());
    }
    let done = world.book.now();
    set(Some(done));
    let known_by = if settle && how != Terminal::Close {
        // Whether the program noticed or not: it had the time.
        world.wait_resolved(question).await;
        world.book.now()
    } else {
        done + notice(how)
    };
    world.book.with(|e| e.asks[index].known_by = known_by);
    Ok(())
}

/// Microseconds in which a program may honestly not know yet what happened at
/// the terminal, when nobody waited for it: a hook process has told it and
/// ended, or it has to look into the transcript or at its hook by itself.
fn notice(how: Terminal) -> Micros {
    match how {
        Terminal::Started | Terminal::Close => 2_000_000,
        _ => 300_000,
    }
}

pub async fn expire(world: &World, question: &str) -> Result<()> {
    let Some(episode) = current(&world.book, question) else {
        return Ok(());
    };
    let lifetime = world.book.with(|evidence| evidence.lifetime_ms) * 1000;
    let asked = world.book.with(|evidence| {
        let ask = evidence.asks.iter().find(|a| a.question == question);
        ask.map(|ask| ask.asked).unwrap_or_default()
    });
    let until = |at: Micros| Duration::from_micros(at.saturating_sub(world.book.now()));
    sleep(until(asked + lifetime)).await;
    // After this time no answer may count any more, whatever the record says.
    let over = episode.seen + lifetime + EXPIRY_SLACK;
    let limit = u64::try_from(until(over).as_millis()).unwrap_or_default();
    let said = world
        .wait_for_line(question, limit, |line| {
            line.event() == "resolved" && line.text("question") == episode.id
        })
        .await;
    if said {
        let now = world.book.now();
        world.book.with(|evidence| {
            for known in &mut evidence.episodes {
                if known.id == episode.id {
                    known.expired = Some(now);
                }
            }
        });
    } else {
        sleep(until(over + 10_000)).await;
    }
    Ok(())
}

/// `racing`: something else happens at the same instant, so nothing may be
/// waited for.
pub async fn restart(world: &World, linked: bool, how: Stop, racing: bool) -> Result<()> {
    if !racing {
        world.settle().await;
    }
    world.stop_at(linked, how).await?;
    begin_again(world, linked).await
}

async fn begin_again(world: &World, linked: bool) -> Result<()> {
    turns::forget(world, linked);
    if linked {
        world.start_at(true).await?;
    } else {
        world.start().await?;
        for device in world.devices.values() {
            device.forget_session();
        }
    }
    world.reconnected().await;
    // Agents that still wait either ended or came back as new questions; give
    // both a moment, so that later steps see a settled world.
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        let waiting = locked(&world.agents, |agents| {
            agents.values().any(|agent| !agent.has_ended())
        });
        if !waiting {
            break;
        }
        sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}

/// Kills the program in the middle of handing over the answer of `press`.
pub async fn cut(world: &Arc<World>, press: &str, at: Cut) -> Result<()> {
    let pressed = locked(&world.presses, |presses| presses.get(press).cloned());
    let Some(pressed) = pressed else {
        // The press itself was impossible and is reported already.
        return Ok(());
    };
    let request = pressed.envelope.request.clone();
    let question = world.book.with(|evidence| {
        let mut known = evidence.episodes.iter();
        known
            .find(|episode| episode.id == pressed.envelope.question)
            .map(|episode| episode.question.clone())
    });
    let linked = question.as_ref().is_some_and(|name| world.is_linked(name));
    let agent = question
        .and_then(|question| locked(&world.agents, |agents| agents.get(&question).cloned()));
    world.settle().await;
    let (sprung, mut trapped) = oneshot::channel();
    let (go, going) = oneshot::channel();
    if at == Cut::Printed
        && let Some(agent) = &agent
    {
        agent.trap(Trap { sprung, go: going });
    }
    let sending = {
        let (world, press) = (world.clone(), press.to_owned());
        tokio::spawn(async move { crate::steps::send(&world, &press, None).await })
    };
    // An answer that is refused never gets there; then there is nothing to cut.
    while !sending.is_finished() {
        let reached = match at {
            Cut::Printed => trapped.try_recv().is_ok(),
            Cut::Committed => {
                world
                    .has_line(linked, "committed", "request", &request)
                    .await
            }
        };
        if reached {
            break;
        }
        sleep(Duration::from_micros(200)).await;
    }
    world.stop_at(linked, Stop::Kill).await?;
    // Nobody waits when the trap was never sprung.
    let _ = go.send(());
    sending.await.map_err(|_| Error::Task)??;
    if let Some(agent) = agent {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !agent.has_ended() {
            sleep(Duration::from_millis(2)).await;
        }
    }
    begin_again(world, linked).await
}

/// Asks for news that will not come, and gives the program a moment to start
/// waiting.
async fn long_poll(device: &Arc<Device>, token: String) -> Result<JoinHandle<()>> {
    let now = Call::get("/v1/state").bearer(Some(&token));
    let state = device.client()?.call(now).await?.json().unwrap_or_default();
    let path = format!("/v1/state?since={}&wait=25", state["rev"]);
    let client = Client::new(device.client()?.address(), None, Duration::from_secs(30))?;
    let ready = client.ready().await?;
    let poll = tokio::spawn(async move {
        // Any end will do: a refusal, an empty state or a closed line.
        let _ = ready.call(Call::get(&path).bearer(Some(&token))).await;
    });
    sleep(Duration::from_millis(100)).await;
    // By the time this is answered the poll has long arrived.
    device.client()?.call(Call::get("/v1/ping")).await?;
    Ok(poll)
}

pub async fn revoke(world: &World, name: &str, by_itself: bool) -> Result<()> {
    let device = world.device(name)?;
    let from = world.book.now();
    let set = |to| {
        world.book.with(|evidence| {
            if let Some(facts) = evidence.devices.iter_mut().find(|d| d.name == name) {
                facts.revoked = Some(Span { from, to });
            }
        });
    };
    // An app that is open waits for news while its device is revoked.
    let poll = match device.session() {
        Some(token) => Some(long_poll(&device, token).await?),
        None => None,
    };
    set(u64::MAX);
    let done = if by_itself {
        let token = device.bearer().await?;
        let path = "/v1/devices/self";
        let call = Call::send(hyper::Method::DELETE, path, Vec::new()).bearer(Some(&token));
        device.client()?.call(call).await?.is_success()
    } else {
        let id = crate::wire::frame::hex(&device.id());
        let arguments: Vec<String> = world
            .profile
            .revoke
            .iter()
            .map(|word| fill_text(word, &[("device", &id)]))
            .collect();
        let mut command = world.launcher.command(&arguments);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // The command waits some seconds for linked hosts, and complains when one
        // does not confirm the removal because its link is down at the moment. The
        // hub has removed the device all the same, which it shows itself.
        match tokio::time::timeout(Duration::from_secs(20), command.status()).await {
            Ok(Ok(status)) if status.success() => true,
            Ok(Ok(_)) => device.open_session(&device.everyday).await?.is_none(),
            Ok(Err(_)) | Err(_) => false,
        }
    };
    set(world.book.now());
    if let Some(poll) = poll
        && tokio::time::timeout(Duration::from_secs(3), poll)
            .await
            .is_err()
    {
        world.book.find(Finding::wrong(
            "long_poll_survives",
            None,
            "a long poll of a revoked device went on",
        ));
    }
    if !done {
        world.book.find(Finding::fault(
            "revoke",
            None,
            "the device could not be revoked",
        ));
    }
    Ok(())
}
