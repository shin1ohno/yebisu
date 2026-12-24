//! What happens around the questions: people at the terminal, time, restarts
//! and lost devices.

use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::Result;
use crate::client::{Call, Client};
use crate::device::Device;
use crate::directory::current;
use crate::evidence::{Finding, Micros, Span};
use crate::oracle::EXPIRY_SLACK;
use crate::profile::fill_text;
use crate::schedule::{Stop, Terminal};
use crate::world::{World, locked};

pub async fn terminal(
    world: &Arc<World>,
    question: &str,
    how: Terminal,
    settle: bool,
) -> Result<()> {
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
    let set = |to| {
        let span = Span { from, to };
        world
            .book
            .with(|e| e.asks[index].terminal = Some((how, span)));
    };
    // Open end while it happens.
    set(u64::MAX);
    agent.at_terminal(how).await?;
    if settle && how != Terminal::Close {
        world.wait_resolved(question).await;
        set(world.book.now());
    } else {
        // Nobody waits for the program; until then either order is possible.
        set(world.book.now() + world.profile.settle_ms * 1000);
    }
    Ok(())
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
        .wait_for_line(limit, |line| {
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

pub async fn restart(world: &World, how: Stop) -> Result<()> {
    world.stop(how).await?;
    world.start().await?;
    for device in world.devices.values() {
        device.forget_session();
    }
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

/// Asks for news that will not come, and gives the program a moment to start
/// waiting.
async fn long_poll(device: &Arc<Device>, token: String) -> Result<JoinHandle<()>> {
    let now = Call::get("/v1/state?since=0&wait=0").bearer(Some(&token));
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
        let status = tokio::time::timeout(Duration::from_secs(10), command.status()).await;
        matches!(status, Ok(Ok(status)) if status.success())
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
